
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const {execFile} = require('node:child_process');
const {promisify} = require('node:util');
const tuning = typeof runtimeTuning !== 'undefined' ? runtimeTuning : require('./runtime-profile.cjs');

const budgetKey = '# nms-ram-budget-mib';
const profileComments = new Set([budgetKey, '# nms-save-prompt-cache', '# nms-prompt-cache-limit-mib', '# nms-reasoning-default', '# nms-gpu-slot', '# nms-gpu-split']);
const MiB = 1024 * 1024;
const sharedRamFloorMiB = 1536;
const sharedLoadOverheadMiB = 256;

function ramReserveMiB(root) {
  if (!root) return sharedRamFloorMiB;
  try {
    const reserve = JSON.parse(fs.readFileSync(path.join(root,'config','memory-policy.json'),'utf8')).ramReserveMiB;
    if (Number.isSafeInteger(reserve) && reserve >= sharedRamFloorMiB && reserve <= 1048576) return reserve;
    throw new Error('Invalid memory policy');
  } catch (error) {
    if (error.code !== 'ENOENT') throw new MemoryAdmissionError('memory_policy_invalid', 'Die Speicherreserve konnte nicht gelesen werden.');
  }
  return sharedRamFloorMiB;
}

class MemoryAdmissionError extends Error {
  constructor(code, message, details) {
    super(message);
    this.code = code;
    this.details = details;
  }
}

function ramDetails(requiredMiB, freeMiB, reserveMiB) {
  const availableMiB = Math.max(0, freeMiB - reserveMiB);
  return {requiredMiB, freeMiB, reserveMiB, availableMiB, shortageMiB:Math.max(0, requiredMiB - availableMiB)};
}

function parseProfiles(text, {globalOnly=false}={}) {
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
    if ((key.startsWith('#') || key.startsWith(';')) && !profileComments.has(key)) continue;
    const setting = line.slice(separator + 1);
    // Keep comment characters inside paths and chat templates.
    if (key === 'ple') key = 'shard';
    const opaque = ['model','mmproj','shard','spec-draft-model','override-tensor','chat-template','chat-template-file','chat-template-kwargs'].includes(key);
    const value = (opaque ? setting : setting.split(/[;#]/,1)[0]).trim();
    section.set(key, value);
  }
  return globalOnly ? globals : new Map([...profiles].map(([id, profile]) => [id, new Map([...globals, ...profile])]));
}

function profilesWithBudgets(text) {
  return new Map([...parseProfiles(text)].filter(([, profile]) => profile.has(budgetKey)));
}

function readProfiles(preset, options) {
  return parseProfiles(fs.readFileSync(preset, 'utf8'),options);
}

function readBudgets(preset) {
  try { return profilesWithBudgets(fs.readFileSync(preset, 'utf8')); }
  catch (error) { if (error.code === 'ENOENT') return new Map(); throw error; }
}

function parseHostEstimate(text, fitted = true) {
  let host;
  for (const line of text.split(/\r?\n/)) {
    const match = /\|\s*-\s+Host\s*\|\s*(\d+)\s*=/.exec(line);
    if (match) host = Number(match[1]);
  }
  if (!Number.isSafeInteger(host) || host < 0 ||
      (fitted && (host === 0 || !text.includes('successfully fit params to free device memory')))) {
    throw new MemoryAdmissionError('memory_estimate_unavailable', 'RAM-Bedarf konnte nicht verlässlich geschätzt werden. Bitte die llama.cpp-Laufzeit und das Profil prüfen.');
  }
  return host;
}

function parseDeviceMemory(text, device) {
  if (!/^(?:CUDA|Vulkan)\d+$/.test(device)) return undefined;
  const row = new RegExp('\\|\\s*-\\s+' + device + '\\b[^|]*\\|\\s*(-?\\d+)\\s*=\\s*(-?\\d+)\\s*\\+\\s*\\(\\s*(\\d+)\\s*=');
  const latest = text.split(/\r?\n/).map(line => row.exec(line)).filter(Boolean).at(-1);
  if (!latest) return undefined;
  const [total, free, used] = latest.slice(1).map(Number);
  return [total, free, used].every(Number.isSafeInteger) ? {total, free:Math.max(0, free), used} : undefined;
}

const parseDeviceEstimate = (text, device) => parseDeviceMemory(text, device)?.used;

function usesSharedGpuMemory(text, device) {
  const index = /^Vulkan(\d+)$/.exec(device)?.[1];
  if (index === undefined) return false;
  const adapter = new RegExp('ggml_vulkan:\\s*' + Number(index) + '\\s*=.*?\\|\\s*uma:\\s*([01])\\b');
  // If a backend does not identify its memory type, count its device allocation
  // as system memory. A confirmed discrete Vulkan adapter has its own VRAM.
  return adapter.exec(text)?.[1] !== '0';
}

function parseVulkanSharedEstimate(text, device) {
  if (!usesSharedGpuMemory(text, device)) return 0;
  const shared = parseDeviceEstimate(text, device);
  if (shared === undefined) {
    throw new MemoryAdmissionError('memory_estimate_unavailable', 'Der gemeinsame GPU-Arbeitsspeicher konnte nicht verlässlich geschätzt werden.');
  }
  return shared;
}

async function fitReport(root, profile, {bin=path.join(root, 'bin'),device,fixed=false}={}) {
  const model = profile.get('model');
  if (!model) throw new MemoryAdmissionError('memory_estimate_unavailable', 'Für die RAM-Schätzung fehlt der Pfad zur Modelldatei.');
  const executable = path.join(bin, 'llama-fit-params.exe');
  const flags = ['--model', path.resolve(root, model), '--fit', fixed ? 'off' : 'on', '--offline', '--verbose', '--log-colors', 'off'];
  if (fixed) flags.push('--fit-print', 'on');
  for (const key of tuning.fitKeys) {
    if (device && ['device','split-mode','main-gpu'].includes(key)) continue;
    if (key === 'cpu-moe') {
      if (profile.get(key) === 'true') flags.push('--cpu-moe');
      continue;
    }
    if (profile.has(key)) {
      const value = profile.get(key);
      flags.push('--' + key, key === 'shard' ? value.split(',').map(file=>path.resolve(root,file.trim())).join(',') : value);
    }
  }
  if (device) flags.push('--device', device, '--split-mode', device.includes(',')?'layer':'none');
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
    let projectorMiB = 0, additionalHostMiB = 0;
    for (const [field,file] of tuning.auxiliaryFiles(root, profile)) {
      if (field === 'mmproj') projectorMiB += Math.ceil(fs.statSync(file).size / MiB);
      if (field === 'spec-draft-model' && ['draft-simple','draft-mtp'].includes(profile.get('spec-type'))) {
        const draft = new Map([['model',file],['n-gpu-layers','0'],['ctx-size',profile.get('ctx-size') ?? '0']]);
        const report = await fitReport(root,draft,{bin,device:'none',fixed:true});
        additionalHostMiB += parseHostEstimate(report.report,false);
      }
    }
    return {
      report:result.stderr + '\n' + result.stdout,
      projectorMiB, additionalHostMiB,
    };
  } catch (error) {
    if (error instanceof MemoryAdmissionError) throw error;
    throw new MemoryAdmissionError('memory_estimate_unavailable', 'RAM-Bedarf konnte nicht geschätzt werden. Bitte llama-fit-params.exe und die Modelldatei prüfen.');
  }
}

async function estimateHost(root, profile, {bin,device,shared=false}={}) {
  const fixed = profile.get('n-gpu-layers') !== undefined && profile.get('n-gpu-layers') !== 'auto' || profile.get('fit') === 'off';
  const {report,projectorMiB,additionalHostMiB} = await fitReport(root, profile, {bin,device,fixed});
  const host = parseHostEstimate(report,!fixed) + projectorMiB + additionalHostMiB;
  if (!shared) return host;
  if (device?.includes(',')) {
    const devices=readDeviceEstimates(report,device,profile,projectorMiB);
    const unified=devices.filter(item=>item.shared).reduce((sum,item)=>sum+item.used,0);
    const deviceMiB=devices.reduce((sum,item)=>sum+item.used,0);
    return {host:host+unified,load:host+deviceMiB+sharedLoadOverheadMiB,deviceMiB,devices};
  }
  const unified = parseVulkanSharedEstimate(report, device);
  const deviceEstimate = parseDeviceEstimate(report, device);
  if (deviceEstimate === undefined && profile.get('n-gpu-layers') !== '0') {
    throw new MemoryAdmissionError('memory_estimate_unavailable', 'Der GPU-Speicherbedarf konnte nicht verlässlich geschätzt werden.');
  }
  // Dedicated VRAM is not live host memory. Keep a temporary allowance
  // while reading and uploading the model and while WDDM may page buffers.
  const staging = Math.max(0, (deviceEstimate ?? 0) - unified);
  return {host:host+unified, load:host+unified+staging+sharedLoadOverheadMiB, deviceMiB:deviceEstimate};
}

function readDeviceEstimates(report, device, profile, projectorMiB=0) {
  const targets=(profile.get('fit-target')??'').split(',');
  return device.split(',').map((id,index)=>{
    const data=parseDeviceMemory(report,id);
    if (!data && profile.get('n-gpu-layers')!=='0') {
      throw new MemoryAdmissionError('memory_estimate_unavailable','Der Speicherbedarf konnte nicht für alle gewählten Grafikkarten geschätzt werden.',{device:id});
    }
    const shared=usesSharedGpuMemory(report,id);
    const used=Math.max(0,data?.used??0)+(index===0 && data?projectorMiB:0);
    const configured=targets[index] || targets[0];
    const reserve=configured && /^\d+$/.test(configured)?Number(configured)
      : profile.get('n-gpu-layers')==='auto' && profile.get('fit')!=='off'?1024:0;
    return {device:id,total:data?.total??0,free:data?.free??0,used,shared,reserve};
  });
}

async function estimatePresetPlacement(root, profile, {bin,device,fixed}) {
  const {report,projectorMiB,additionalHostMiB} = await fitReport(root, profile, {bin,device,fixed});
  const host = parseHostEstimate(report, !fixed) + additionalHostMiB;
  const gpu = parseDeviceMemory(report, device?.split(',')[0]);
  // Print mode allocates neither the weights nor the KV buffers.
  if (!/\bno_alloc\s*=\s*1\b/.test(report) || (!gpu && profile.get('n-gpu-layers') !== '0')) {
    throw new MemoryAdmissionError('memory_estimate_unavailable', 'Speicherbedarf konnte nicht verlässlich geschätzt werden.');
  }
  const split=device?.includes(',');
  const devices=split?readDeviceEstimates(report,device,profile,projectorMiB):undefined;
  const sharedGpu = !!gpu && !split && usesSharedGpuMemory(report, device);
  const gpuMiB = devices ? devices.filter(item=>!item.shared).reduce((sum,item)=>sum+item.used,0) : gpu ? gpu.used + projectorMiB : 0;
  const unified=devices ? devices.filter(item=>item.shared).reduce((sum,item)=>sum+item.used,0) : sharedGpu ? gpu?.used ?? 0 : 0;
  const ramMiB = host + projectorMiB + unified;
  const loadRamMiB = ramMiB + (sharedGpu ? 0 : gpuMiB) + sharedLoadOverheadMiB;
  const estimatedContext = [...report.matchAll(/\bn_ctx\s*=\s*(\d+)/g)].at(-1)?.[1];
  return {
    gpuMiB, ramMiB, loadRamMiB, sharedGpu, vramTotalMiB:gpu?.total, vramFreeMiB:gpu?.free, devices,
    modelContext:Number(/\bn_ctx_train\s*=\s*(\d+)/.exec(report)?.[1]) || null,
    estimatedContext:estimatedContext ? Number(estimatedContext) : null,
    q8:/K \(q8_0\):[^\r\n]*V \(q8_0\):/.test(report),
  };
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
  for (const gpu of prediction?.devices ?? []) {
    if (!gpu.shared && gpu.used > Math.max(0,gpu.free-gpu.reserve)) {
      throw new MemoryAdmissionError('insufficient_device_vram','Eine Grafikkarte hat für diese Modellaufteilung zu wenig freien VRAM.',
        {device:gpu.device,...ramDetails(gpu.used,gpu.free,gpu.reserve)});
    }
  }
  if (host > budget) {
    throw new MemoryAdmissionError('ram_budget_exceeded', 'RAM-Budget überschritten: geschätzt ' + host + ' MiB, Budget ' + budget + ' MiB.',
      {requiredMiB:host, budgetMiB:budget, shortageMiB:host - budget});
  }
  const reserve = shared ? ramReserveMiB(root) : 0;
  if (shared && required > Math.max(0, available - reserve)) {
    throw new MemoryAdmissionError('insufficient_shared_ram', 'Zu wenig gemeinsamer RAM: geschätzt ' + required +
      ' MiB, frei ' + available + ' MiB, Windows-Reserve ' + reserve + ' MiB.',
      ramDetails(required, available, reserve));
  }
  if (host > available) {
    throw new MemoryAdmissionError('insufficient_available_ram', 'Zu wenig freier RAM: geschätzt ' + host + ' MiB, aktuell frei ' + available + ' MiB.',
      ramDetails(host, available, 0));
  }
  return shared ? required : host;
}

if (require.main === module) {
  const [preset, id] = process.argv.slice(2);
  Promise.resolve().then(() => checkBudget(path.dirname(path.dirname(preset)), readBudgets(preset).get(id.toLowerCase())))
    .catch(error => { process.stderr.write(error.message); process.exitCode = 1; });
}

module.exports = {parseProfiles, profilesWithBudgets, readProfiles, readBudgets, parseHostEstimate, parseVulkanSharedEstimate,
  checkBudget, estimateHost, estimatePresetPlacement, readDeviceEstimates, MemoryAdmissionError, sharedRamFloorMiB, ramReserveMiB};
