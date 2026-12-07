'use strict';
const fs = require('node:fs');
const path = require('node:path');
const {randomUUID, createHash, timingSafeEqual} = require('node:crypto');
const {parseProfiles} = require('./model-memory.cjs');
const contextSettings = require('./context-settings.json');

const contextPath = '/nms/profiles/context';
const contextErrors = {
  context_invalid: [400,'Wähle Standard oder eine gültige Kontextgröße in Token.'],
  context_profile_unavailable: [409,'Das Profil kann nicht eindeutig für die Kontextänderung verwendet werden.'],
  context_changed: [409,'Die gespeicherte Kontextgröße wurde zwischenzeitlich geändert.'],
  context_above_model_limit: [400,'Die Kontextgröße überschreitet die bestätigte Modellgrenze.'],
  context_load_failed: [503,'Das Modell konnte mit der gewählten Kontextgröße nicht geladen werden.'],
  context_restore_failed: [503,'Die vorherige Modellkonfiguration konnte nicht vollständig wiederhergestellt werden.'],
};

class ContextError extends Error {
  constructor(code, details) {
    super(contextErrors[code][1]);
    this.code = code;
    this.status = contextErrors[code][0];
    this.details = details;
  }
}

function validContext(value) {
  return Number.isSafeInteger(value) && (value === 0 || (value >= contextSettings.minimum && value <= contextSettings.maximum));
}

function managementPermission(root, headers, keys, scope = 'profile-management') {
  const match = /^Bearer (\S+)$/.exec(typeof headers.authorization === 'string' ? headers.authorization : '');
  if (!match || !keys.length) return false;
  const supplied = Buffer.from(match[1]);
  if (!keys.some(value => {
    const key = Buffer.from(value);
    return key.length === supplied.length && timingSafeEqual(key,supplied);
  })) return false;
  try {
    const file = path.join(root,'security',scope === 'advanced-profile-management' ? 'advanced-profile-management-keys.json' : 'profile-management-keys.json');
    if (fs.statSync(file).size > 65536) return false;
    const records = JSON.parse(fs.readFileSync(file,'utf8'));
    return Array.isArray(records) && records.includes(createHash('sha256').update(supplied).digest('hex'));
  } catch { return false; }
}

function configValue(text,id) {
  const value = parseProfiles(text).get(id.toLowerCase())?.get('ctx-size');
  if (!/^\d+$/.test(value ?? '') || !validContext(Number(value))) throw new ContextError('context_profile_unavailable');
  return Number(value);
}

// Replace one setting in one profile, preserving comments, other profiles and line endings.
function editContext(text,id,value) {
  if (!validContext(value)) throw new ContextError('context_invalid');
  let matches = 0, changed = 0, inProfile = false;
  const result = text.split(/(?<=\n)/).map(line=>{
    const clean = line.trim();
    const header = /^\[([^\]]+)\]$/.exec(clean);
    if (header) {
      inProfile = header[1].toLowerCase() === id.toLowerCase();
      if (inProfile) matches++;
    }
    const setting = inProfile && /^(\s*ctx-size\s*=\s*)\d+([ \t]*(?:[#;][^\r\n]*)?\r?\n?)$/i.exec(line);
    if (!setting) return line;
    changed++;
    return setting[1]+value+setting[2];
  });
  if (matches !== 1 || changed !== 1) throw new ContextError('context_profile_unavailable');
  return result.join('');
}

function replacePreset(file, text, {backup, expected} = {}) {
  const candidate = file + '.nms-new-' + randomUUID();
  const fd = fs.openSync(candidate,'wx');
  try {
    try { fs.writeFileSync(fd,text,'utf8'); fs.fsyncSync(fd); }
    finally { fs.closeSync(fd); }
    if (expected !== undefined && fs.readFileSync(file,'utf8') !== expected) throw new ContextError('context_changed');
    if (backup) fs.writeFileSync(file+'.nms-backup-context-'+randomUUID(),expected,{flag:'wx',flush:true});
    fs.renameSync(candidate,file);
  } finally {
    try { fs.unlinkSync(candidate); } catch (error) { if (error.code !== 'ENOENT') throw error; }
  }
}

function createContextConfiguration(root, reader) {
  const saved = path.join(root,'config','models.ini');
  return {
    prepare(worker,id,value,expected,persistent,previousTemporary,restoring=false) {
      if (!validContext(value) || (expected !== undefined && !validContext(expected))) throw new ContextError('context_invalid');
      const originalSaved = fs.readFileSync(saved,'utf8');
      const originalWorker = fs.readFileSync(worker.presetPath,'utf8');
      const current = configValue(originalSaved,id);
      const effective = configValue(originalWorker,id);
      if (expected !== undefined && expected !== current) throw new ContextError('context_changed',{contextTokens:current});
      const limit = reader(worker,id);
      if (!restoring && value !== 0 && limit !== undefined && value > limit) {
        throw new ContextError('context_above_model_limit',{contextTokens:value,modelContextTokens:limit});
      }
      const base = previousTemporary && previousTemporary.id !== id
        ? editContext(originalWorker,previousTemporary.id,previousTemporary.saved) : originalWorker;
      const updatedWorker = value === effective ? base : editContext(base,id,value);
      const updatedSaved = persistent && value !== current ? editContext(originalSaved,id,value) : originalSaved;
      const profile = parseProfiles(updatedWorker).get(id.toLowerCase());
      return {
        current,effective,profile,
        previousContext:previousId=>configValue(originalWorker,previousId),
        workerChanged:originalWorker!==updatedWorker,
        save() {
          if (originalSaved !== updatedSaved) replacePreset(saved,updatedSaved,{backup:true,expected:originalSaved});
          else if (fs.readFileSync(saved,'utf8') !== originalSaved) throw new ContextError('context_changed');
        },
        stage() {
          if (originalWorker !== updatedWorker) replacePreset(worker.presetPath,updatedWorker,{expected:originalWorker});
        },
        restore() {
          if (originalWorker !== updatedWorker) replacePreset(worker.presetPath,originalWorker,{expected:updatedWorker});
        },
      };
    },
  };
}

module.exports = {contextPath, contextSettings, ContextError, managementPermission, createContextConfiguration, validContext, replacePreset};
