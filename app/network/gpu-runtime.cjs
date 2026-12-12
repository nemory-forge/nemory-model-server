'use strict';
const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const { spawn, execFile } = require('node:child_process');
const { promisify } = require('node:util');
const { setTimeout: delay } = require('node:timers/promises');
const tuning = require('./runtime-profile.cjs');
const { preparePreset, validateConfig } = require('./model-startup.cjs');

const configName = 'gpu-runtime.json';

function readConfig(root) {
  const file = path.join(root, 'config', configName);
  if (!fs.existsSync(file)) return { workers: [] };
  const { workers:configured, mode, sharedWorkers } = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (!validDevices(configured)) throw Error('Ungültige oder doppelte GPU-Auswahl.');
  const workers=configured.map((worker,index)=>({...worker,slot:worker.slot??index+1}));
  const resolvedMode=mode ?? (workers.length>1?'separate':'single');
  if (!['single','separate','shared'].includes(resolvedMode) || (resolvedMode!=='single' && workers.length<2)) {
    throw Error('Ungültiger GPU-Betriebsmodus.');
  }
  if (resolvedMode==='shared' && (!validDevices(sharedWorkers) || sharedWorkers.length!==workers.length ||
    sharedWorkers.some((w,index)=>w.backend!==sharedWorkers[0].backend || w.slot!==workers[index].slot))) {
    throw Error('Für den gemeinsamen Modus fehlt eine passende Laufzeit für alle GPU-Geräte.');
  }
  return { workers, mode:resolvedMode, sharedWorkers };
}

function validDevices(workers) {
  if (!Array.isArray(workers) || workers.length>5) return false;
  const names=new Set(), slots=new Set();
  for (const [index, worker] of workers.entries()) {
    const {backend,device,slot=index+1}=worker??{};
    const pattern = backend === 'cuda' ? /^CUDA[0-9]{1,3}$/ : backend === 'vulkan' ? /^Vulkan[0-9]{1,3}$/ : null;
    if (!pattern?.test(device) || names.has(device) || !Number.isSafeInteger(slot) || slot<1 || slot>0xffffffff || slots.has(slot)) return false;
    names.add(device);
    slots.add(slot);
  }
  return true;
}

function workerPlan(settings) {
  const mode=settings.mode ?? (settings.workers.length>1?'separate':'single');
  const configured=settings.workers.map((worker,index)=>({...worker,slot:worker.slot??index+1}));
  if (mode==='shared') {
    const devices=settings.sharedWorkers;
    return [{...devices[0],mode,devices}];
  }
  return (mode==='separate'?configured:configured.slice(0,1)).map(worker=>({...worker,mode,devices:[worker]}));
}

function workerDirectory(root, backend) {
  return path.join(root, backend === 'vulkan' ? 'bin-vulkan' : 'bin');
}

function readJson(file, fallback) {
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); }
  catch (e) { if (e.code === 'ENOENT') return fallback; throw e; }
}

function splitPresets(text, selection, sharedDevices=[]) {
  const slots=typeof selection==='number'?Array.from({length:selection},(_,i)=>i+1):selection;
  const common = [];
  const sections = [];
  let current = null;
  const ids = new Set();
  const assignments = new Map();
  const lines = text.replace(/^\uFEFF/, '').split(/\r?\n/);
  for (const line of lines) {
    const trimmed = line.trim();
    const header = /^\[([^\]]+)\]$/.exec(trimmed);
    if (header) {
      const id = header[1];
      if (id === '*') { current = null; common.push(line); continue; }
      if (!id || id.length > 160 || ids.has(id.toLowerCase())) throw Error('Profil-ID ist ungültig oder doppelt.');
      ids.add(id.toLowerCase());
      current = { id, lines: [line], slot: null };
      sections.push(current);
      continue;
    }
    const assignment = /^#\s*nms-gpu-slot\s*=\s*(\d{1,10})\s*$/i.exec(trimmed);
    if (assignment) {
      if (!current || current.slot !== null || Number(assignment[1])<1 || Number(assignment[1])>0xffffffff) throw Error('Ungültige GPU-Zuordnung im Modellprofil.');
      current.slot = Number(assignment[1]);
      current.lines.push(line);
      continue;
    }
    if (/^#\s*nms-gpu-slot\s*=/i.test(trimmed)) throw Error('Ungültige GPU-Zuordnung im Modellprofil.');
    // The worker owns its assigned devices. Only the validated profile weights may override the split.
    if (/^(?:device|split-mode|tensor-split|main-gpu|mmproj-device)\s*=/i.test(trimmed)) continue;
    if (/^(?:spec-draft-device|device-draft)\s*=/i.test(trimmed)) continue;
    (current ? current.lines : common).push(line);
  }
  const parts = slots.map(()=>[...common]);
  for (const entry of sections) {
    const slot = slots.length === 1 || !slots.includes(entry.slot) ? slots[0] : entry.slot;
    const part=parts[slots.indexOf(slot)];
    const isStrata = entry.lines.some(line => /^\s*#\s*nms-strata\s*=/.test(line));
    const profileLines = isStrata ? entry.lines.filter(line => !/^\s*load-on-startup\s*=/i.test(line)) : entry.lines;
    part.push('', ...profileLines);
    if (isStrata) part.push('load-on-startup = false');
    const weights=splitWeights(entry.lines,sharedDevices);
    if (weights) part.push('tensor-split = '+weights);
    if (entry.lines.some(line=>/^\s*(?:spec-draft-model|model-draft)\s*=/.test(line))) {
      // The admission check estimates the separate draft model on the CPU.
      part.push('spec-draft-device = none', 'spec-draft-ngl = 0');
    }
    assignments.set(entry.id.toLowerCase(), slot);
  }
  return { parts: parts.map(lines => lines.join('\n') + '\n'), assignments };
}

function splitWeights(lines,devices) {
  if (devices.length<2) return null;
  const line=lines.find(line=>/^\s*#\s*nms-gpu-split\s*=/.test(line));
  if (!line) return null;
  try {
    const weights=JSON.parse(line.slice(line.indexOf('=')+1));
    if (!weights || Object.keys(weights).length!==devices.length ||
      devices.some(({slot})=>!Number.isInteger(weights[slot]) || weights[slot]<1 || weights[slot]>1000)) return null;
    return devices.map(({slot})=>weights[slot]).join(',');
  } catch { return null; }
}

async function allocatePort() {
  const socket = http.createServer();
  await new Promise((resolve, reject) => {
    socket.once('error', reject);
    socket.listen(0, '127.0.0.1', resolve);
  });
  const port = socket.address().port;
  await new Promise(resolve => socket.close(resolve));
  return port;
}

function deviceName(text, id) {
  const entry = text.split(/\r?\n/).map(line => line.trim()).find(line => line.startsWith(id + ':'));
  const name = entry?.slice(id.length + 1).trim().replace(/\s*\(\d+ MiB, \d+ MiB free\)$/, '');
  return name && !/llvmpipe|lavapipe|swiftshader|software|basic render/i.test(name) ? name : null;
}

function deviceListed(text, id) {
  return deviceName(text, id) !== null;
}

async function prepareWorkers(root, settings, promptCache) {
  const config = path.join(root, 'config');
  const text = fs.readFileSync(path.join(config, 'models.ini'), 'utf8');
  const plan=workerPlan(settings);
  const slots=plan.map(w=>w.slot);
  const { parts } = splitPresets(text, slots, plan[0]?.devices);
  const lifecycle = readJson(path.join(config, 'model-lifecycle.json'), plan.length>1 ? {loadLastModel:true,idleMinutes:0} : null);
  const last = readJson(path.join(config, 'last-model.json'), null);
  if (lifecycle) validateConfig(lifecycle);
  // Compute startup selection once over all profiles to retain the existing single last-model setting.
  const defaultModel = lifecycle ? preparePreset(text, lifecycle, last?.model ?? null).selected : null;
  const probes=new Map();
  const prepared=await Promise.all(plan.map(async (worker, index) => {
    const bin = workerDirectory(root, worker.backend);
    const exe = path.join(bin, 'llama-server.exe');
    if (!probes.has(bin)) probes.set(bin,promisify(execFile)(exe, ['--list-devices'], { cwd: bin, windowsHide: true, timeout: 15000 }));
    const result = await probes.get(bin);
    const listed = result.stdout + '\n' + result.stderr;
    const devices=worker.devices.map(device=>{
      const name=deviceName(listed,device.device);
      if (!name) throw Error('llama.cpp erkennt das gewählte GPU-Gerät nicht: ' + device.device);
      return {...device,name};
    });
    const runtimeOptions = await tuning.runtimeHelp(bin).catch(()=>undefined);
    if (worker.mode==='shared' && (!runtimeOptions?.has('split-mode') || !runtimeOptions.has('tensor-split'))) {
      throw Error('Die Laufzeit unterstützt die gemeinsame GPU-Aufteilung nicht.');
    }
    let preset = parts[index];
    let startupProfile;
    if (lifecycle) {
      const available = splitPresets(preset, 1).assignments;
      const history=worker.mode==='shared'?'last-model-shared.json':'last-model-gpu-'+worker.slot+'.json';
      const previous = readJson(path.join(config,history),null)?.model;
      const selection = typeof previous==='string' && available.has(previous.toLowerCase()) ? previous : defaultModel;
      const hasSelected = lifecycle.loadLastModel && selection && available.has(selection.toLowerCase());
      if (hasSelected) startupProfile = selection;
      preset = preparePreset(preset, { ...lifecycle, loadLastModel:false }, null).text;
    }
    const slot = worker.slot;
    const presetPath = path.join(config, 'models-gpu-' + slot + '.ini');
    fs.writeFileSync(presetPath, promptCache ? promptCache.applyPreset(preset) : preset, 'utf8');
    const version=await promisify(execFile)(exe, ['--version'], { cwd:bin, windowsHide:true, timeout:10000 });
    const build=/\bbuild\s+(\d+)/i.exec(version.stdout+'\n'+version.stderr)?.[1];
    if (!build) throw Error('GPU-Laufzeitversion nicht lesbar: ' + worker.device);
    return { ...worker, name:devices[0].name, devices, bin, exe, slot, presetPath, startupProfile, runtimeOptions, build:'b'+build, idleSeconds: (lifecycle?.idleMinutes ?? 0) * 60 };
  }));
  for (const [index,worker] of prepared.entries()) {
    if (prepared.slice(0,index).some(other=>other.backend!==worker.backend && adapterName(other.name)===adapterName(worker.name))) {
      throw Error('Dieselbe Grafikkarte kann nur einmal ausgewählt werden.');
    }
  }
  return prepared;
}

const adapterName=name=>name.split(' (')[0].toLowerCase().replace(/[^a-z0-9]/g,'');

function jsonRequest(port, pathname, headers, body, timeout = 4000) {
  return new Promise((resolve, reject) => {
    const request = http.request({
      host:'127.0.0.1', port, path:pathname, method:body ? 'POST' : 'GET',
      headers:body ? {...headers, 'content-type':'application/json'} : headers, timeout,
    }, response => {
      const chunks = [];
      let size = 0;
      response.on('data', chunk => {
        size += chunk.length;
        if (size > 4*1024*1024) request.destroy(Error('Antwort zu groß.'));
        else chunks.push(chunk);
      });
      response.on('error', reject);
      response.on('end', () => {
        if (response.statusCode !== 200) return reject(Error('HTTP ' + response.statusCode));
        try { resolve(JSON.parse(Buffer.concat(chunks))); } catch (error) { reject(error); }
      });
    });
    request.on('error', reject);
    request.on('timeout', () => request.destroy(Error('Zeitüberschreitung.')));
    request.end(body ? JSON.stringify(body) : undefined);
  });
}

async function stopWorkers(workers, headers) {
  await Promise.all(workers.map(async worker => {
    const child = worker.child;
    if (!child?.pid || child.exitCode !== null || child.signalCode !== null) return;
    try {
      if (!worker.owned) throw Error('Abbruch vor Betriebsbereitschaft.');
      const models = await jsonRequest(worker.port, '/v1/models', headers());
      await Promise.all(models.data.filter(m => ['loaded','loading','sleeping'].includes(m.status?.value))
        .map(m => jsonRequest(worker.port, '/models/unload', headers(), {model:m.id}).catch(() => {})));
    } catch (_) {}
    if (child.exitCode !== null || child.signalCode !== null) return;
    if (process.platform === 'win32') {
      try { await promisify(execFile)('taskkill.exe', ['/PID', String(child.pid), '/T', '/F'], {windowsHide:true, timeout:5000}); }
      catch (_) { child.kill(); }
    } else child.kill();
  }));
}

async function startWorkers(root, network, settings, headers, requireKey, promptCache, logs) {
  const {createLogWriter, connectChildLogs} = require('./log-retention.cjs');
  logs ??= createLogWriter(root);
  const workers = await prepareWorkers(root, settings, promptCache);
  const occupied = new Set([network.internalPort, network.httpPort, network.httpsPort]);
  try {
    for (const worker of workers) {
      do { worker.port = await allocatePort(); } while (occupied.has(worker.port));
      occupied.add(worker.port);
      const slotName = 'router-gpu-' + worker.slot;
      const args = ['--host','127.0.0.1','--port',String(worker.port),'--models-preset',worker.presetPath,
        '--models-max','1','--verbosity','4','--path',path.join(root,'public'),
        '--device',worker.devices.map(device=>device.device).join(','),'--split-mode',worker.mode==='shared'?'layer':'none'];
      if (worker.idleSeconds) args.push('--metrics','--sleep-idle-seconds',String(worker.idleSeconds));
      if (requireKey) args.push('--api-key-file',path.join(root,'security','api-key.txt'));
      worker.child = spawn(worker.exe, args, {
        cwd:root, windowsHide:true, stdio:['ignore','pipe','pipe'],
        env:{ ...process.env, LLAMA_CACHE:path.join(root,'cache') },
      });
      worker.child.once('error', error => { worker.failure = error; });
      connectChildLogs(worker.child, logs, slotName);
    }
    await Promise.all(workers.map(async worker => {
      // A ready router must own a live child before we accept model requests.
      for (let attempt = 0; attempt < 20; attempt++) {
        if (worker.failure || worker.child.exitCode !== null)
          throw Error('GPU ' + worker.slot + ' konnte nicht gestartet werden. Siehe router-gpu-' + worker.slot + '-error.log.');
        if (!worker.owned) worker.owned = await ownsListener(worker);
        if (worker.owned) {
          try { await jsonRequest(worker.port, '/v1/models', headers()); return; } catch (_) {}
        }
        await delay(200);
      }
      throw Error('GPU ' + worker.slot + ' meldet keine Betriebsbereitschaft.');
    }));
    return workers;
  } catch (error) {
    await stopWorkers(workers, headers);
    throw error;
  }
}

async function ownsListener(worker) {
  if (process.platform !== 'win32') throw Error('GPU-Modus ist für Windows vorgesehen.');
  const executable = path.join(process.env.SystemRoot, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
  const script = "if(Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -LocalPort $env:NMS_GPU_PORT -OwningProcess $env:NMS_GPU_PID -ErrorAction SilentlyContinue){exit 0}else{exit 1}";
  try {
    await promisify(execFile)(executable, ['-NoLogo','-NoProfile','-NonInteractive','-Command',script], {
      windowsHide:true, timeout:5000,
      env:{...process.env,NMS_GPU_PORT:String(worker.port),NMS_GPU_PID:String(worker.child.pid)}
    });
    return true;
  } catch (_) { return false; }
}

function mergeProfileSections(current, desired, ids) {
  const sections = text => text.split(/(?=^[ \t]*\[[^\]\r\n]+\][ \t]*\r?$)/m);
  const id = section => /^\s*\[([^\]\r\n]+)\]/.exec(section)?.[1].toLowerCase();
  const replacements = new Map(sections(desired).filter(section => ids.has(id(section))).map(section => [id(section),section]));
  const kept = sections(current).map(section => {
    const key = id(section);
    if (!ids.has(key)) return section;
    const value = replacements.get(key);
    replacements.delete(key);
    return value === undefined ? '' : value.trimEnd() + '\n';
  }).join('');
  return replacements.size ? kept.trimEnd() + '\n\n' + [...replacements.values()].join('\n') : kept;
}

async function reloadWorkers(root, workers, headers, updateRoutes, promptCache, options={}) {
  const text = options.text ?? fs.readFileSync(path.join(root,'config','models.ini'),'utf8');
  const slots=workers.map(worker=>worker.slot);
  const {parts} = splitPresets(text,slots,workers[0]?.devices);
  const selected = options.slots ? workers.filter(worker=>options.slots.includes(worker.slot)) : workers;
  const previous = selected.map(worker=>fs.readFileSync(worker.presetPath));
  const reloadAll = async () => {
    const results = await Promise.allSettled(workers.map(worker=>jsonRequest(worker.port,
      selected.includes(worker) ? '/models?reload=1' : '/v1/models',headers())));
    const failure = results.find(result=>result.status==='rejected');
    if (failure) throw failure.reason;
    return results.map(result=>result.value);
  };
  try {
    selected.forEach((worker,index)=>{
      const part=parts[slots.indexOf(worker.slot)];
      const preset=workers.length>1 || options.slots ? preparePreset(part,{loadLastModel:false,idleMinutes:0},null).text : part;
      const prepared = promptCache ? promptCache.applyPreset(preset) : preset;
      const next = options.profiles ? mergeProfileSections(previous[index].toString('utf8'),prepared,options.profiles) : prepared;
      fs.writeFileSync(worker.presetPath,next,'utf8');
    });
    updateRoutes(await reloadAll(),options.slots);
  } catch(error) {
    selected.forEach((worker,i)=>fs.writeFileSync(worker.presetPath,previous[i]));
    updateRoutes(await reloadAll(),options.slots);
    throw error;
  }
}

function stopFile(root, pid) {
  return path.join(root, 'config', 'gpu-stop-' + pid);
}

function watchStop(root, stop) {
  const file = stopFile(root, process.pid);
  const watcher = setInterval(() => {
    if (!fs.existsSync(file)) return;
    clearInterval(watcher);
    try { fs.unlinkSync(file); } catch (_) {}
    void stop();
  }, 250);
  watcher.unref();
  return () => clearInterval(watcher);
}


module.exports = {readConfig, workerDirectory, workerPlan, splitPresets, deviceListed, jsonRequest, ownsListener, startWorkers, stopWorkers, reloadWorkers, watchStop};
