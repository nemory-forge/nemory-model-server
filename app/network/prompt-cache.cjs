'use strict';
const fs = require('node:fs');
const path = require('node:path');
const {createHash, randomUUID} = require('node:crypto');
const {parseProfiles, readProfiles} = require('./model-memory.cjs');

const MiB = 1024 ** 2;
const defaultProfileLimit = 1024;
const defaultTotalLimit = 5120;
const namespace = '.nms-prompt-cache';
const marker = 'nms-owner';
const snapshotName = /^nms-[a-f0-9]{64}-[a-f0-9]{64}\.bin$/;
const partialName = /^nms-[a-f0-9-]{36}\.part$/;
const hash = value => createHash('sha256').update(value).digest('hex');
const normalizeId = id => id.toLowerCase();
const validLimit = limit => Number.isSafeInteger(limit) && limit > 0 && limit <= Math.floor(Number.MAX_SAFE_INTEGER / MiB);
const enabled = profile => profile?.get('# nms-save-prompt-cache') === 'true';
const profileLimit = profile => {
  const configured = Number(profile?.get('# nms-prompt-cache-limit-mib'));
  return validLimit(configured) ? configured : defaultProfileLimit;
};

function stat(file) {
  try { return fs.lstatSync(file); }
  catch (error) { if (error.code === 'ENOENT') return null; throw error; }
}

function cacheDirectory(model, id) {
  const name = normalizeId(id);
  const folder = /^[a-z0-9][a-z0-9_.-]{0,95}$/.test(name) && !name.endsWith('.') &&
    !/^(?:con|prn|aux|nul|com[0-9]|lpt[0-9])(?:\.|$)/.test(name) ? name : 'profile-' + hash(name);
  return path.join(path.dirname(model), namespace, folder);
}

const cacheSessionHeader = 'X-NMS-Cache-Session';

function cacheSession(req) {
  const id = req.headers[cacheSessionHeader.toLowerCase()] ?? req.headers['x-conversation-id'];
  if (typeof id !== 'string' || !/^[A-Za-z0-9_-]{16,128}$/.test(id)) return null;
  return hash(JSON.stringify([req.headers.authorization ?? '', id]));
}

function createPromptCache(root, {fetchJson, headers = () => ({}), warn = () => {}} = {}) {
  const config = path.join(root, 'config');
  const file = path.join(config, 'prompt-cache.json');
  const owner = hash(fs.realpathSync(root).toLowerCase());
  function settings() {
    if (!stat(file)) return {limitMiB:defaultTotalLimit, locations:[]};
    const data = JSON.parse(fs.readFileSync(file,'utf8'));
    if (!validLimit(data.limitMiB) || !Array.isArray(data.locations) ||
        data.locations.some(location => typeof location.id !== 'string' || !path.isAbsolute(location.model))) {
      throw Error('Cache-Einstellungen sind ungültig.');
    }
    return data;
  }

  function writeSettings(data) {
    const temporary = file + '-' + randomUUID();
    try {
      fs.writeFileSync(temporary, JSON.stringify(data), {flag:'wx'});
      fs.renameSync(temporary, file);
    } finally {
      if (stat(temporary)) fs.unlinkSync(temporary);
    }
  }

  function location(id, profile) {
    const model = profile.get('model');
    if (!model) return null;
    return {id, model:fs.realpathSync(path.resolve(root, model))};
  }

  // Only create and manage entries inside directories owned by this server.
  function directory(item, create = false) {
    const target = cacheDirectory(item.model, item.id);
    const modelParent = path.dirname(item.model);
    if (!stat(modelParent)?.isDirectory() || fs.realpathSync(modelParent) !== modelParent) return null;
    const parent = path.dirname(target);
    for (const dir of [parent, target]) {
      if (!stat(dir) && create) fs.mkdirSync(dir);
      if (!stat(dir)?.isDirectory()) return null;
    }
    const ownership = path.join(target, marker);
    if (!stat(ownership) && create && fs.readdirSync(target).length === 0) {
      fs.writeFileSync(ownership, owner, {flag:'wx'});
    }
    if (!stat(ownership)?.isFile() || fs.readFileSync(ownership,'utf8') !== owner) return null;
    return target;
  }

  function inventory(data, strict = false) {
    const files = [];
    const visited = new Set();
    for (const item of data.locations) {
      const target = directory(item);
      if (!target) {
        if (strict && !stat(path.dirname(item.model))) throw Error('Ein Cache-Laufwerk ist nicht erreichbar.');
        continue;
      }
      if (visited.has(target)) continue;
      visited.add(target);
      for (const filename of fs.readdirSync(target)) {
        if (!snapshotName.test(filename) && !partialName.test(filename)) continue;
        const filePath = path.join(target, filename);
        const info = stat(filePath);
        if (info?.isFile()) files.push({id:item.id, path:filePath, bytes:info.size, used:info.mtimeMs});
      }
    }
    return files;
  }

  const bytes = entries => entries.reduce((total, entry) => total + entry.bytes, 0);
  const byAge = (a, b) => a.used - b.used;
  function trim(entries, capacity, additional = 0) {
    let used = bytes(entries);
    for (const entry of entries.sort(byAge)) {
      if (used + additional <= capacity) break;
      fs.unlinkSync(entry.path);
      used -= entry.bytes;
    }
  }

  function admin({action, id, limitMiB, session}) {
    const data = settings();
    if (action === 'limit') {
      if (!validLimit(limitMiB)) throw Error('Das Cache-Gesamtlimit ist ungültig.');
      trim(inventory(data, true), limitMiB * MiB);
      data.limitMiB = limitMiB;
      writeSettings(data);
    } else if (action === 'clear') {
      const locations = id == null ? data.locations : data.locations.filter(entry => normalizeId(entry.id) === normalizeId(id));
      const items = inventory({...data,locations},true).filter(entry=>!session ||
        path.basename(entry.path).endsWith('-'+session+'.bin'));
      for (const item of items) fs.unlinkSync(item.path);
    }
    const entries = inventory(data);
    const profiles = readProfiles(path.join(config, 'models.ini'));
    return {limitMiB:data.limitMiB, totalBytes:bytes(entries), profileCount:new Set(entries.map(entry => entry.id)).size,
      profiles:[...profiles].map(([profileId, profile]) => {
        const model = profile.get('model');
        let modelPath = model && path.resolve(root,model);
        try { if (modelPath) modelPath=fs.realpathSync(modelPath); } catch {}
        return {id:profileId, bytes:bytes(entries.filter(entry => normalizeId(entry.id) === profileId)),
          path:modelPath ? cacheDirectory(modelPath,profileId) : null};
      })};
  }

  function remote({action,id,session}) {
    if (action==='clear') admin({action,id,session});
    const data=settings();
    const entries=inventory(data).filter(entry=>(!id || normalizeId(entry.id)===normalizeId(id)) &&
      (!session || path.basename(entry.path).endsWith('-'+session+'.bin')));
    const profiles=new Map();
    for (const entry of entries) profiles.set(entry.id,(profiles.get(entry.id) ?? 0)+entry.bytes);
    return {limitMiB:data.limitMiB,totalBytes:bytes(entries),storage:'ssd',
      profiles:[...profiles].map(([model,bytes])=>({model,bytes}))};
  }

  function applyPreset(preset) {
    let data;
    try { data = settings(); } catch { warn('Cache-Einstellungen konnten nicht gelesen werden.'); return preset; }
    const paths = new Map();
    for (const [id, profile] of parseProfiles(preset)) {
      if (!enabled(profile)) continue;
      try {
        const item = location(id, profile);
        if (!item || !directory(item,true)) continue;
        const target = directory(item);
        if (!data.locations.some(entry => cacheDirectory(entry.model,entry.id) === target)) {
          data.locations.push(item);
          writeSettings(data);
        }
        // An interrupted old save leaves only a managed temporary file.
        for (const entry of fs.readdirSync(target)) {
          const partial = path.join(target,entry);
          if (partialName.test(entry) && stat(partial)?.isFile()) fs.unlinkSync(partial);
        }
        const profileEntries = inventory(data).filter(entry => normalizeId(entry.id) === id);
        trim(profileEntries, profileLimit(profile) * MiB);
        paths.set(id,target.replaceAll('\\','/'));
      } catch { warn('Der Prompt-Cache-Ordner eines Profils ist nicht verfügbar.'); }
    }
    if (!paths.size) return preset;
    let target;
    return preset.split(/\r?\n/).flatMap(line => {
      const section = /^\[([^\]]+)\]$/.exec(line.trim());
      if (section) {
        target = paths.get(normalizeId(section[1]));
        return target ? [line,'slot-save-path = ' + target] : [line];
      }
      return target && /^\s*slot-save-path\s*=/i.test(line) ? [] : [line];
    }).join('\n');
  }

  function identity(worker, id, session) {
    const profile = readProfiles(worker.presetPath).get(normalizeId(id));
    if (!enabled(profile) || !session) return null;
    const item = location(id, profile);
    const target = item && directory(item);
    if (!target || profile.get('slot-save-path') !== target.replaceAll('\\','/')) return null;
    const shards = /^(.*)-00001-of-(\d{5})(\.gguf)$/i.exec(item.model);
    const count = shards ? Number(shards[2]) : 1;
    if (count < 1 || count > 256) return null;
    const modelFiles = shards ? Array.from({length:count},(_, index) =>
      shards[1] + '-' + String(index + 1).padStart(5,'0') + '-of-' + shards[2] + shards[3]) : [item.model];
    if (profile.has('mmproj')) modelFiles.push(path.resolve(root,profile.get('mmproj')));
    const stamps = modelFiles.map(filePath => {
      const info = fs.statSync(filePath);
      return [filePath,info.size,info.mtimeMs];
    });
    const profileIdentity = [...profile].filter(([key]) => !key.startsWith('#') &&
      !['slot-save-path','cache-ram','load-on-startup'].includes(key)).sort();
    const fingerprint = hash(JSON.stringify([stamps, profileIdentity, worker.device, worker.build]));
    return {target, filename:'nms-' + fingerprint + '-' + session + '.bin', limitMiB:profileLimit(profile)};
  }

  async function slotAction(worker, slot, id, action, filename) {
    return fetchJson(worker.port, '/slots/' + slot + '?action=' + action + '&autoload=false',
      headers(), {model:id, filename}, 15000);
  }

  async function save(worker, id, session, slot) {
    let partial;
    try {
      const cache = identity(worker,id,session);
      if (!cache) return;
      const data = settings();
      inventory(data,true); // An inaccessible model drive makes total usage unknown.
      const limit = Math.min(data.limitMiB,cache.limitMiB) * MiB;
      const disk = fs.statfsSync(cache.target,{bigint:true});
      // llama.cpp writes to a temporary file before returning its exact size.
      if (disk.bavail * disk.bsize < BigInt(limit + 1024 * MiB)) return;
      const temporary = 'nms-' + randomUUID() + '.part';
      partial = path.join(cache.target,temporary);
      const saved = await slotAction(worker,slot,id,'save',temporary);
      const info = stat(partial);
      if (!Number.isSafeInteger(saved.n_saved) || saved.n_saved <= 0 || !info?.isFile() || info.size <= 0 || info.size > limit) return;
      const destination = path.join(cache.target,cache.filename);
      if (stat(destination) && !stat(destination).isFile()) return;
      // Replace this session's old snapshot, then apply the two storage limits.
      const others = inventory(data,true).filter(entry => entry.path !== partial && entry.path !== destination);
      trim(others.filter(entry => normalizeId(entry.id) === normalizeId(id)),cache.limitMiB * MiB,info.size);
      trim(others.filter(entry => stat(entry.path)?.isFile()),data.limitMiB * MiB,info.size);
      fs.renameSync(partial,destination);
      return true;
    } catch { warn('Prompt-Cache konnte nicht gespeichert werden.'); }
    finally { if (partial) try { if (stat(partial)?.isFile()) fs.unlinkSync(partial); } catch {} }
  }

  async function restore(worker, id, session, slot) {
    try {
      const cache = identity(worker,id,session);
      if (!cache) return;
      const filePath = path.join(cache.target,cache.filename);
      const info = stat(filePath);
      if (!info?.isFile() || info.size > Math.min(cache.limitMiB,settings().limitMiB) * MiB) return;
      await slotAction(worker,slot,id,'restore',cache.filename);
      const now = new Date();
      fs.utimesSync(filePath,now,now);
    } catch { warn('Prompt-Cache konnte nicht wiederhergestellt werden.'); }
  }

  function configuredProfiles(worker) {
    const profiles = readProfiles(worker.presetPath);
    return new Set([...profiles].filter(([,profile]) =>
      enabled(profile) && profile.has('slot-save-path')).map(([id]) => id));
  }

  function enabledFor(worker, id) {
    const configured = configuredProfiles(worker);
    return id ? configured.has(normalizeId(id)) : configured.size > 0;
  }

  return {admin, remote, applyPreset, save, restore, enabledFor, configuredProfiles};
}

if (require.main === module) {
  try {
    const [root, raw] = process.argv.slice(2);
    process.stdout.write(JSON.stringify(createPromptCache(root).admin(JSON.parse(raw))));
  } catch {
    process.stderr.write('Prompt-Cache konnte nicht verwaltet werden.');
    process.exitCode = 1;
  }
}

module.exports = {createPromptCache, cacheSession, cacheSessionHeader};
