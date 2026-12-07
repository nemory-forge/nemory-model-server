'use strict';
const fs = require('node:fs');
const path = require('node:path');
const {execFile} = require('node:child_process');
const {promisify} = require('node:util');

const fields = typeof runtimeSettingsSchema !== 'undefined' ? runtimeSettingsSchema : require('./runtime-profile-settings.json');
const MiB = 1024 ** 2;
const fitKeys = ['ctx-size','n-gpu-layers','fit-target','fit-ctx','parallel','cache-type-k','cache-type-v',
  'flash-attn','load-mode','device','tensor-split','split-mode','main-gpu',
  ...Object.values(fields).map(field=>field.key).filter(key=>!key.startsWith('spec-'))];

const helpCache = new Map();
async function runtimeHelp(bin, executable = 'llama-server.exe') {
  const file = path.join(bin, executable);
  const stat = fs.statSync(file);
  const identity = stat.size + ':' + stat.mtimeMs;
  if (helpCache.get(file)?.identity === identity) return helpCache.get(file).result;
  const result = promisify(execFile)(file, ['--help'], {cwd:bin,windowsHide:true,timeout:10000,maxBuffer:2 * MiB})
    .then(({stdout,stderr})=>new Set((stdout+'\n'+stderr).split(/\r?\n/)
      .filter(line=>line.startsWith('-'))
      .flatMap(line=>[...line.matchAll(/--([\w-]+)(?=[\s,={]|$)/g)].map(match=>match[1]))));
  helpCache.set(file,{identity,result});
  try { return await result; }
  catch (error) { if (helpCache.get(file)?.result === result) helpCache.delete(file); throw error; }
}

function decode(profile, field) {
  const raw = profile.get(field.key);
  if (raw === undefined) return null;
  if (field.type === 'boolean') return raw === 'true' ? true : raw === 'false' ? false : null;
  if (field.type === 'integer' || field.type === 'number') {
    const value = Number(raw);
    return raw && Number.isFinite(value) && value>=field.minimum && value<=field.maximum ? value : null;
  }
  return field.values?.includes(raw) ? raw : null;
}

function settingsForApi(profile, supported, loaded) {
  const supportedFields = [];
  const configured = {};
  for (const [field, spec] of Object.entries(fields)) {
    if (spec.local) continue;
    if (supported?.has(spec.key)) supportedFields.push(field);
    const value = decode(profile, spec);
    if (value !== null) configured[field] = value;
  }
  const cacheTypes = ['f32','f16','bf16','f8_e4m3','q8_0','q4_0','q4_1','iq4_nl','q5_0','q5_1'];
  for (const [field,key,values] of [
    ['gpuLayers','n-gpu-layers',['auto','all']],
    ['loadMode','load-mode',['auto','none','mmap','mlock','mmap+mlock','dio']],
    ['flashAttention','flash-attn',['auto','on','off']],
    ['kvCacheTypeK','cache-type-k',cacheTypes],
    ['kvCacheTypeV','cache-type-v',cacheTypes],
  ]) {
    if (supported?.has(key)) supportedFields.push(field);
    const value = profile.get(key);
    if (values.includes(value) || (field==='gpuLayers' && /^\d{1,3}$/.test(value ?? ''))) configured[field] = value;
  }
  const files = {extraShard:profile.has('shard'), draftModel:profile.has('spec-draft-model')};
  // These are profile values, not measurements returned by the worker.
  return {supportedFields, configured, files, ...(loaded && {loaded:true})};
}

function auxiliaryFiles(root, profile) {
  return ['mmproj','shard','spec-draft-model'].flatMap(key=>{
    const value = profile.get(key);
    return value ? value.split(key==='shard' ? ',' : '\0').map(file=>[key,path.resolve(root,file.trim())]) : [];
  });
}

function checkFiles(root, profile) {
  if (/(?:^|[-_])no[-_]ple(?:[-_.]|$)/i.test(path.basename(profile.get('model') ?? '')) && !profile.get('shard')) {
    return {code:'model_extra_shard_required',message:'Dieses Modell benötigt eine externe PLE-GGUF-Datei.'};
  }
  if (profile.get('spec-type') === 'draft-simple' && !profile.get('spec-draft-model')) {
    return {code:'model_draft_required',message:'Wähle ein GGUF-Entwurfsmodell für spekulatives Decoding.'};
  }
  for (const [field,file] of auxiliaryFiles(root, profile)) {
    let present;
    try { present = fs.statSync(file, {throwIfNoEntry:false})?.isFile(); } catch { present = false; }
    if (!present) {
      return {code:'model_auxiliary_file_missing',message:'Eine Zusatzdatei zum Modell fehlt.',details:{field}};
    }
  }
  return null;
}

function checkRuntime(profile, supported) {
  if (!supported) return null;
  for (const [field,{key}] of Object.entries(fields)) {
    if (profile.has(key) && !supported.has(key)) return {
      code:'profile_runtime_option_unsupported',message:'Die ausgewählte Laufzeit unterstützt eine Profileinstellung nicht.',details:{field}
    };
  }
  return null;
}

function needsMemoryAdmission(root, profile) {
  return Object.values(fields).some(({key})=>profile.has(key)) ||
    fs.existsSync(path.join(root,'config','memory-policy.json'));
}

module.exports = {fields,fitKeys,runtimeHelp,settingsForApi,auxiliaryFiles,checkFiles,checkRuntime,needsMemoryAdmission};
