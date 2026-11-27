'use strict';
const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const { spawn, execFile } = require('node:child_process');
const { promisify } = require('node:util');
const { setTimeout: delay } = require('node:timers/promises');
const { checkBudget, profilesWithBudgets, estimateHost } = require('./model-memory.cjs');
const { preparePreset, validateConfig } = require('./model-startup.cjs');

const configName = 'gpu-runtime.json';

function readConfig(root) {
  const file = path.join(root, 'config', configName);
  if (!fs.existsSync(file)) return { workers: [] };
  const { workers } = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (!Array.isArray(workers) || workers.length > 2) throw Error('Ungültige GPU-Konfiguration.');
  const used = new Set();
  for (const { backend, device } of workers) {
    const pattern = backend === 'cuda' ? /^CUDA[0-9]{1,3}$/ : backend === 'vulkan' ? /^Vulkan[0-9]{1,3}$/ : null;
    if (!pattern?.test(device) || used.has(device)) throw Error('Ungültige oder doppelte GPU-Auswahl.');
    used.add(device);
  }
  return { workers };
}

function workerDirectory(root, backend) {
  return path.join(root, backend === 'vulkan' ? 'bin-vulkan' : 'bin');
}

function readJson(file, fallback) {
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); }
  catch (e) { if (e.code === 'ENOENT') return fallback; throw e; }
}

function splitPresets(text, count) {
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
    const assignment = /^#\s*nms-gpu-slot\s*=\s*([12])\s*$/i.exec(trimmed);
    if (assignment) {
      if (!current || current.slot !== null) throw Error('Ungültige GPU-Zuordnung im Modellprofil.');
      current.slot = Number(assignment[1]);
      continue;
    }
    if (/^#\s*nms-gpu-slot\s*=/i.test(trimmed)) throw Error('Ungültige GPU-Zuordnung im Modellprofil.');
    // A worker owns one device. Per-preset overrides would defeat that assignment.
    if (/^(?:device|split-mode|tensor-split|main-gpu|mmproj-device)\s*=/i.test(trimmed)) continue;
    (current ? current.lines : common).push(line);
  }
  const parts = Array.from({ length: count }, () => [...common]);
  for (const entry of sections) {
    const slot = count === 1 ? 1 : entry.slot ?? 1;
    parts[slot - 1].push('', ...entry.lines);
    assignments.set(entry.id.toLowerCase(), slot);
  }
  return { parts: parts.map(lines => lines.join('\n') + '\n'), assignments };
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

function deviceName(text, id, backend) {
  const entry = text.split(/\r?\n/).map(line => line.trim()).find(line => line.startsWith(id + ':'));
  const name = entry?.slice(id.length + 1).trim().replace(/\s*\(\d+ MiB, \d+ MiB free\)$/, '');
  return name && (backend !== 'vulkan' || /amd|radeon/i.test(name)) ? name : null;
}

function deviceListed(text, id, backend) {
  return deviceName(text, id, backend) !== null;
}

async function prepareWorkers(root, settings) {
  const config = path.join(root, 'config');
  const text = fs.readFileSync(path.join(config, 'models.ini'), 'utf8');
  const { parts } = splitPresets(text, settings.workers.length);
  const dual = settings.workers.length === 2;
  const lifecycle = readJson(path.join(config, 'model-lifecycle.json'), dual ? {loadLastModel:true,idleMinutes:0} : null);
  const last = readJson(path.join(config, 'last-model.json'), null);
  if (lifecycle) validateConfig(lifecycle);
  // Compute startup selection once over all profiles to retain the existing single last-model setting.
  const defaultModel = lifecycle ? preparePreset(text, lifecycle, last?.model ?? null).selected : null;
  return Promise.all(settings.workers.map(async (worker, index) => {
    const bin = workerDirectory(root, worker.backend);
    const exe = path.join(bin, 'llama-server.exe');
    const result = await promisify(execFile)(exe, ['--list-devices'], { cwd: bin, windowsHide: true, timeout: 15000 });
    const listed = result.stdout + '\n' + result.stderr;
    const name = deviceName(listed, worker.device, worker.backend);
    if (!name) throw Error('llama.cpp erkennt das gewählte GPU-Gerät nicht: ' + worker.device);
    let preset = parts[index];
    let startupProfile;
    if (lifecycle) {
      const available = splitPresets(preset, 1).assignments;
      const previous = readJson(path.join(config,'last-model-gpu-'+(index+1)+'.json'),null)?.model;
      const selection = typeof previous==='string' && available.has(previous.toLowerCase()) ? previous : defaultModel;
      const hasSelected = lifecycle.loadLastModel && selection && available.has(selection.toLowerCase());
      let start = !!hasSelected;
      if (start && dual) {
        startupProfile = selection;
        start = false;
      }
      if (start) {
        const profile = profilesWithBudgets(preset).get(selection.toLowerCase());
        try { await checkBudget(root, profile, (r,p) => estimateHost(r,p,{bin,device:worker.device})); }
        catch (error) { console.error('Startprofil übersprungen: ' + error.message); start = false; }
      }
      preset = preparePreset(preset, { ...lifecycle, loadLastModel: start }, start ? selection : null).text;
    }
    const slot = index + 1;
    const presetPath = path.join(config, 'models-gpu-' + slot + '.ini');
    fs.writeFileSync(presetPath, preset, 'utf8');
    const version=await promisify(execFile)(exe, ['--version'], { cwd:bin, windowsHide:true, timeout:10000 });
    const build=/\bbuild\s+(\d+)/i.exec(version.stdout+'\n'+version.stderr)?.[1];
    if (!build) throw Error('GPU-Laufzeitversion nicht lesbar: ' + worker.device);
    return { ...worker, name, bin, exe, slot, presetPath, startupProfile, build:'b'+build, idleSeconds: (lifecycle?.idleMinutes ?? 0) * 60 };
  }));
}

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

async function startWorkers(root, network, settings, headers, requireKey) {
  const workers = await prepareWorkers(root, settings);
  const occupied = new Set([network.internalPort, network.httpPort, network.httpsPort]);
  try {
    for (const worker of workers) {
      do { worker.port = await allocatePort(); } while (occupied.has(worker.port));
      occupied.add(worker.port);
      const slotName = 'router-gpu-' + worker.slot;
      const stdout = fs.openSync(path.join(root, 'logs', slotName + '-out.log'), 'a');
      try {
        const stderr = fs.openSync(path.join(root, 'logs', slotName + '-error.log'), 'a');
        try {
          const args = ['--host','127.0.0.1','--port',String(worker.port),'--models-preset',worker.presetPath,
            '--models-max','1','--verbosity','4','--path',path.join(root,'public'),
            '--device',worker.device,'--split-mode','none'];
          if (worker.idleSeconds) args.push('--metrics','--sleep-idle-seconds',String(worker.idleSeconds));
          if (requireKey) args.push('--api-key-file',path.join(root,'security','api-key.txt'));
          worker.child = spawn(worker.exe, args, {
            cwd:root, windowsHide:true, stdio:['ignore',stdout,stderr],
            env:{ ...process.env, LLAMA_CACHE:path.join(root,'cache') },
          });
          worker.child.once('error', error => { worker.failure = error; });
        } finally { fs.closeSync(stderr); }
      } finally { fs.closeSync(stdout); }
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

async function reloadWorkers(root, workers, headers, updateRoutes) {
  const text = fs.readFileSync(path.join(root,'config','models.ini'),'utf8');
  const {parts} = splitPresets(text,workers.length);
  const files = workers.map(worker=>worker.presetPath);
  const previous = files.map(file=>fs.readFileSync(file));
  const reload = worker => jsonRequest(worker.port,'/models?reload=1',headers());
  const reloadAll = async () => {
    const results = await Promise.allSettled(workers.map(reload));
    const failure = results.find(result=>result.status==='rejected');
    if (failure) throw failure.reason;
    return results.map(result=>result.value);
  };
  try {
    files.forEach((file,i)=>{
      const preset = workers.length === 2 ? preparePreset(parts[i],{loadLastModel:false,idleMinutes:0},null).text : parts[i];
      fs.writeFileSync(file,preset,'utf8');
    });
    updateRoutes(await reloadAll());
  } catch(error) {
    files.forEach((file,i)=>fs.writeFileSync(file,previous[i]));
    updateRoutes(await reloadAll());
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


module.exports = {readConfig, workerDirectory, splitPresets, deviceListed, jsonRequest, startWorkers, stopWorkers, reloadWorkers, watchStop};
