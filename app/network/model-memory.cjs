
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const {execFile} = require('node:child_process');
const {promisify} = require('node:util');

const budgetKey = '# nms-ram-budget-mib';
const MiB = 1024 * 1024;
const sharedRamFloorMiB = 1536;
const sharedLoadOverheadMiB = 256;

class MemoryAdmissionError extends Error {
  constructor(code, message) { super(message); this.code = code; }
}

function parseProfiles(text) {
  const globals = new Map();
  const profiles = new Map();
  let section = globals;
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    const header = /^\[([^\]]+)\]$/.exec(line);
    if (header) {
      if (header[1] === '*') { section = globals; continue; }
      section = new Map();
      profiles.set(header[1].toLowerCase(), section);
      continue;
    }
    const separator = line.indexOf('=');
    if (separator < 0) continue;
    let key = line.slice(0, separator).trim().toLowerCase();
    if (key === 'gpu-layers') key = 'n-gpu-layers';
    if ((key.startsWith('#') || key.startsWith(';')) && key !== budgetKey) continue;
    const setting = line.slice(separator + 1);
    // Keep comment characters in local data paths.
    const value = (key === 'model' || key === 'mmproj' ? setting : setting.split(/[;#]/,1)[0]).trim();
    section.set(key, value);
  }
  return new Map([...profiles].map(([id, profile]) => [id, new Map([...globals, ...profile])]));
}

function profilesWithBudgets(text) {
  return new Map([...parseProfiles(text)].filter(([, profile]) => profile.has(budgetKey)));
}

function readProfiles(preset) {
  return parseProfiles(fs.readFileSync(preset, 'utf8'));
}

function readBudgets(preset) {
  try { return profilesWithBudgets(fs.readFileSync(preset, 'utf8')); }
  catch (error) { if (error.code === 'ENOENT') return new Map(); throw error; }
}

function parseHostEstimate(text) {
  let host;
  for (const line of text.split(/\r?\n/)) {
    const match = /\|\s*-\s+Host\s*\|\s*(\d+)\s*=/.exec(line);
    if (match) host = Number(match[1]);
  }
  if (!Number.isSafeInteger(host) || host <= 0 ||
      !text.includes('successfully fit params to free device memory')) {
    throw new MemoryAdmissionError('memory_estimate_unavailable', 'RAM-Bedarf konnte nicht verlässlich geschätzt werden. Bitte die llama.cpp-Laufzeit und das Profil prüfen.');
  }
  return host;
}

function parseDeviceEstimate(text, device) {
  if (!/^(?:CUDA|Vulkan)\d+$/.test(device)) return undefined;
  const row = new RegExp('\\|\\s*-\\s+' + device + '\\b[^|]*\\|\\s*-?\\d+\\s*=\\s*-?\\d+\\s*\\+\\s*\\(\\s*(\\d+)\\s*=');
  const latest = text.split(/\r?\n/).map(line => row.exec(line)).filter(Boolean).at(-1);
  const amount = Number(latest?.[1]);
  return Number.isSafeInteger(amount) && amount >= 0 ? amount : undefined;
}

function parseVulkanSharedEstimate(text, device) {
  const index = /^Vulkan(\d+)$/.exec(device)?.[1];
  if (index === undefined) return 0;
  const adapter = new RegExp('ggml_vulkan:\\s*' + Number(index) + '\\s*=.*?\\|\\s*uma:\\s*([01])\\b');
  // If a backend does not identify its memory type, count its device allocation
  // as system memory. A confirmed discrete Vulkan adapter has its own VRAM.
  if (adapter.exec(text)?.[1] === '0') return 0;
  const shared = parseDeviceEstimate(text, device);
  if (shared === undefined) {
    throw new MemoryAdmissionError('memory_estimate_unavailable', 'Der gemeinsame GPU-Arbeitsspeicher konnte nicht verlässlich geschätzt werden.');
  }
  return shared;
}

async function estimateHost(root, profile, {bin=path.join(root, 'bin'),device,shared=false}={}) {
  const model = profile.get('model');
  if (!model) throw new MemoryAdmissionError('memory_estimate_unavailable', 'Für die RAM-Schätzung fehlt der Pfad zur Modelldatei.');
  const executable = path.join(bin, 'llama-fit-params.exe');
  const flags = ['--model', path.resolve(root, model), '--fit', 'on', '--offline', '--verbose', '--log-colors', 'off'];
  for (const key of ['ctx-size', 'n-gpu-layers', 'fit-target', 'fit-ctx', 'batch-size', 'ubatch-size',
                     'parallel', 'cache-type-k', 'cache-type-v', 'flash-attn', 'load-mode',
                     'device', 'tensor-split', 'split-mode', 'main-gpu', 'n-cpu-moe']) {
    if (profile.has(key)) flags.push('--' + key, profile.get(key));
  }
  if (device) flags.push('--device', device, '--split-mode', 'none');
  for (const key of ['kv-offload', 'no-kv-offload', 'kv-unified']) {
    const value = profile.get(key)?.toLowerCase();
    if (value === 'true') flags.push('--' + key);
    if (value === 'false' && key !== 'no-kv-offload') flags.push('--no-' + key);
  }
  if (profile.get('fit') === 'off' && !profile.has('fit-target')) {
    flags.push('--fit-target', '0');
  }
  try {
    const result = await promisify(execFile)(executable, flags, {
      cwd: root, windowsHide: true, timeout: 20000, maxBuffer: 8 * MiB,
    });
    const report = result.stderr + '\n' + result.stdout;
    const projector = profile.get('mmproj');
    const host = parseHostEstimate(report) + (projector ? Math.ceil(fs.statSync(path.resolve(root, projector)).size / MiB) : 0);
    if (!shared) return host;
    const unified = parseVulkanSharedEstimate(report, device);
    const deviceEstimate = parseDeviceEstimate(report, device);
    if (deviceEstimate === undefined && profile.get('n-gpu-layers') !== '0') {
      throw new MemoryAdmissionError('memory_estimate_unavailable', 'Der GPU-Speicherbedarf konnte nicht verlässlich geschätzt werden.');
    }
    // Dedicated VRAM is not live host memory. Keep a temporary allowance
    // while reading and uploading the model and while WDDM may page buffers.
    const staging = Math.max(0, (deviceEstimate ?? 0) - unified);
    return {host:host+unified, load:host+unified+staging+sharedLoadOverheadMiB};
  } catch (error) {
    if (error instanceof MemoryAdmissionError) throw error;
    throw new MemoryAdmissionError('memory_estimate_unavailable', 'RAM-Bedarf konnte nicht geschätzt werden. Bitte llama-fit-params.exe und die Modelldatei prüfen.');
  }
}

async function checkBudget(root, profile, estimate = estimateHost, free = () => Math.floor(os.freemem() / MiB), shared = false) {
  if (!profile) {
    if (shared) throw new MemoryAdmissionError('memory_estimate_unavailable', 'Für die gemeinsame RAM-Prüfung fehlt das lokale Modellprofil.');
    return;
  }
  const rawBudget = profile.get(budgetKey);
  if (rawBudget === undefined && !shared) return;
  const budget = rawBudget === undefined ? Infinity : Number(rawBudget);
  if (rawBudget !== undefined && (!/^\d+$/.test(rawBudget) || !Number.isSafeInteger(budget) || budget < 128 || budget > 1048576)) {
    throw new MemoryAdmissionError('invalid_memory_budget', 'Das RAM-Budget im Profil ist ungültig.');
  }
  const prediction = await estimate(root, profile);
  const host = typeof prediction === 'number' ? prediction : prediction.host;
  const required = typeof prediction === 'number' ? prediction : prediction.load;
  const available = free();
  if (host > budget) {
    throw new MemoryAdmissionError('ram_budget_exceeded', 'RAM-Budget überschritten: geschätzt ' + host + ' MiB, Budget ' + budget + ' MiB.');
  }
  if (shared && required > Math.max(0, available - sharedRamFloorMiB)) {
    throw new MemoryAdmissionError('insufficient_shared_ram', 'Zu wenig gemeinsamer RAM: geschätzt ' + required +
      ' MiB, frei ' + available + ' MiB, Windows-Reserve ' + sharedRamFloorMiB + ' MiB.');
  }
  if (host > available) {
    throw new MemoryAdmissionError('insufficient_available_ram', 'Zu wenig freier RAM: geschätzt ' + host + ' MiB, aktuell frei ' + available + ' MiB.');
  }
  return shared ? required : host;
}

if (require.main === module) {
  const [preset, id] = process.argv.slice(2);
  Promise.resolve().then(() => checkBudget(path.dirname(path.dirname(preset)), readBudgets(preset).get(id.toLowerCase())))
    .catch(error => { process.stderr.write(error.message); process.exitCode = 1; });
}

module.exports = {profilesWithBudgets, readProfiles, readBudgets, parseHostEstimate, parseVulkanSharedEstimate, checkBudget, estimateHost, MemoryAdmissionError};
