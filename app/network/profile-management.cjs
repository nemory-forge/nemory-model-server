'use strict';

const fs = require('node:fs');
const path = require('node:path');
const {createHash} = require('node:crypto');
const {parseProfiles} = require('./model-memory.cjs');
const {replacePreset, validContext, contextSettings, ContextError} = require('./profile-context.cjs');
const runtimeFields = require('./runtime-profile-settings.json');

const managePath = '/nms/profiles/manage';
const duplicatePath = '/nms/profiles/duplicate';
const preflightPath = '/nms/models/preflight';
const loadStatusPath = '/nms/models/load-status';
const cachePath = '/nms/cache';

class ProfileError extends Error {
  constructor(status, code, message, details) {
    super(message);
    Object.assign(this,{status,code,details});
  }
}

const invalid = field => new ProfileError(400,'profile_setting_invalid','Die Profileinstellung ist ungültig.',{field});
const unavailable = () => new ProfileError(409,'profile_unavailable','Das Profil ist nicht eindeutig konfiguriert.');
const record = value => value !== null && typeof value === 'object' && !Array.isArray(value);
const schema = {
  displayName: {key:'# nms-display-name',type:'string',minLength:1,maxLength:96},
  description: {key:'# nms-description',type:'string',maxLength:512},
  contextTokens: {key:'ctx-size',type:'integer',minimum:contextSettings.minimum,maximum:contextSettings.maximum,special:[0],loadOverride:true},
  maxOutputTokens: {key:'n-predict',aliases:['predict'],type:'integer',minimum:0,maximum:2147483647,special:[-1]},
  temperature: {key:'temp',aliases:['temperature'],type:'number',minimum:0,maximum:5},
  topP: {key:'top-p',type:'number',minimum:0,maximum:1},
  topK: {key:'top-k',type:'integer',minimum:-1,maximum:2147483647},
  minP: {key:'min-p',type:'number',minimum:0,maximum:1},
  repeatPenalty: {key:'repeat-penalty',type:'number',minimum:0.01,maximum:5},
  seed: {key:'seed',type:'integer',minimum:-1,maximum:2147483647},
  reasoning: {key:'reasoning',type:'string',values:['auto']},
  reasoningDefault: {key:'# nms-reasoning-default',type:'enum',values:[]},
  gpuSlot: {key:'# nms-gpu-slot',type:'integer',loadOverride:true},
  gpuLayers: {key:'n-gpu-layers',aliases:['gpu-layers'],type:'integer',minimum:0,maximum:999,special:['auto','all'],loadOverride:true},
  vramReserveMiB: {key:'fit-target',type:'integer',minimum:0,maximum:1048576,loadOverride:true},
  ramBudgetMiB: {key:'# nms-ram-budget-mib',type:'integer',minimum:128,maximum:1048576,loadOverride:true},
  loadMode: {key:'load-mode',type:'string',values:['auto','none','mmap','mlock','mmap+mlock','dio'],loadOverride:true},
  flashAttention: {key:'flash-attn',type:'string',values:['auto','on','off'],loadOverride:true},
  kvCacheTypeK: {key:'cache-type-k',type:'string',values:['f32','f16','bf16','f8_e4m3','q8_0','q4_0','q4_1','iq4_nl','q5_0','q5_1'],loadOverride:true},
  kvCacheTypeV: {key:'cache-type-v',type:'string',values:['f32','f16','bf16','f8_e4m3','q8_0','q4_0','q4_1','iq4_nl','q5_0','q5_1'],loadOverride:true},
  promptCacheRamMiB: {key:'cache-ram',type:'integer',minimum:-1,maximum:2147483647},
  promptCacheToDisk: {key:'# nms-save-prompt-cache',type:'boolean'},
  promptCacheDiskMiB: {key:'# nms-prompt-cache-limit-mib',type:'integer',minimum:1,maximum:4294967295},
  ...Object.fromEntries(Object.entries(runtimeFields).filter(([,spec])=>!spec.local)),
};

function fieldSchema(workerSlots, modelLimit, reasoningOptions = []) {
  const slots=Array.isArray(workerSlots)?workerSlots:Array.from({length:workerSlots},(_,i)=>i+1);
  return Object.fromEntries(Object.entries(schema).map(([field,{key,aliases,...limits}])=>[
    field,{
      ...limits,nullable:field!=='contextTokens',
      ...(field==='gpuSlot' && {values:slots}),
      ...(field==='contextTokens' && {maximum:Math.min(modelLimit ?? limits.maximum,limits.maximum)}),
      ...(field==='reasoningDefault' && {values:reasoningOptions}),
    },
  ]));
}

function validField(value, spec, field) {
  if (value === null) return spec.nullable;
  if (spec.special?.includes(value)) return true;
  if (spec.values) return spec.values.includes(value);
  if (field==='contextTokens' && !validContext(value)) return false;
  if (spec.type==='integer' || spec.type==='number') {
    return (spec.type==='integer' ? Number.isSafeInteger(value) : Number.isFinite(value))
      && value >= spec.minimum && value <= spec.maximum;
  }
  if (spec.type==='boolean') return typeof value==='boolean';
  return typeof value==='string' && !/[\u0000-\u001f\u007f]/.test(value)
    && value.trim().length >= (spec.minLength ?? 0) && value.length <= spec.maxLength;
}

function section(text, id) {
  const pattern = /^[ \t]*\[([^\]\r\n]+)\][ \t]*\r?$/gm;
  const headers = [...text.matchAll(pattern)];
  const found = headers.flatMap((header,i)=>header[1].toLowerCase()===id.toLowerCase()?[i]:[]);
  if (found.length!==1) throw unavailable();
  const header = headers[found[0]];
  return {start:header.index,end:headers[found[0]+1]?.index ?? text.length,header:header[0]};
}

const normalizeKey = key => key.trim().toLowerCase().replace(/^#\s*/, '# ');
const valuesIn = text => new Map(text.split(/\r?\n/).flatMap(line=>{
  const eq = line.indexOf('=');
  return eq<0 ? [] : [[normalizeKey(line.slice(0,eq)),line.slice(eq+1).trim()]];
}));

function decode(field,raw) {
  if (raw===undefined) return null;
  if (field==='reasoningDefault') {
    try {
      const value=JSON.parse(raw);
      return typeof value==='boolean' || (typeof value==='string' && /^[a-z_]{1,24}$/.test(value)) ? value : null;
    } catch { return null; }
  }
  if (field==='displayName' || field==='description') {
    try {
      const value=JSON.parse(raw);
      return validField(value,{...schema[field],nullable:false},field) ? value : null;
    } catch { return null; }
  }
  const value = raw.split(/[;#]/,1)[0].trim();
  if (schema[field].type==='boolean') return value==='true' ? true : value==='false' ? false : null;
  if (schema[field].type==='string' || schema[field].special?.includes(value)) return value;
  return value && Number.isFinite(Number(value)) ? Number(value) : null;
}

function effectiveSettings(text,id) {
  const location=section(text,id);
  const local=valuesIn(text.slice(location.start,location.end));
  const inherited=parseProfiles(text).get(id.toLowerCase());
  return Object.fromEntries(Object.entries(schema).map(([field,{key,aliases=[]}])=>[
    field,decode(field,[key,...aliases].map(name=>local.get(name)).find(value=>value!==undefined)
      ?? [key,...aliases].map(name=>inherited?.get(name)).find(value=>value!==undefined)),
  ]));
}

function editSection(text,id,updates) {
  const location=section(text,id);
  const original=text.slice(location.start,location.end);
  const newline=text.includes('\r\n')?'\r\n':'\n';
  const lines=original.split(/(?<=\n)/);
  for (const [field,value] of Object.entries(updates)) {
    const {key,aliases=[]}=schema[field];
    const indexes=lines.flatMap((line,index)=>{
      const eq=line.indexOf('=');
      return eq>=0 && [key,...aliases].includes(normalizeKey(line.slice(0,eq))) ? [index] : [];
    });
    if (indexes.length>1) throw unavailable();
    const [index]=indexes;
    const metadata=['displayName','description','reasoningDefault'].includes(field);
    const serialized=metadata ? JSON.stringify(typeof value==='string' ? value.trim() : value) : String(value);
    if (index!==undefined) {
      const old=lines[index];
      const comment=metadata ? '' : old.slice(old.indexOf('=')+1).match(/[;#][^\r\n]*/)?.[0];
      lines[index]=value===null ? '' : key+' = '+serialized+(comment ? ' '+comment : '')+(old.match(/\r?\n$/)?.[0] ?? '');
    } else if (value!==null) {
      if (!lines.at(-1).endsWith('\n')) lines.push(newline);
      lines.push(key+' = '+serialized+newline);
    }
  }
  return text.slice(0,location.start)+lines.join('')+text.slice(location.end);
}

function revision(text,id) {
  if (!id) return createHash('sha256').update(text).digest('hex');
  const current=section(text,id);
  return createHash('sha256').update(text.slice(current.start,current.end)).digest('hex');
}

function duplicate(text,id,newId) {
  if (typeof newId!=='string' || !/^[a-z0-9][a-z0-9._-]{2,95}$/i.test(newId) || newId.endsWith('.')) throw invalid('newModel');
  if (parseProfiles(text).has(newId.toLowerCase())) throw new ProfileError(409,'profile_exists','Diese Modell-ID ist bereits vergeben.');
  const current=section(text,id);
  const newline=text.includes('\r\n')?'\r\n':'\n';
  const copy=text.slice(current.start+current.header.length,current.end).split(/(?<=\n)/)
    .filter(line=>!/^\s*(?:alias|aliases|load-on-startup|slot-save-path)\s*=/i.test(line));
  // A copied profile must never become another startup model by inheritance.
  return text.trimEnd()+newline+newline+'['+newId+']'+copy.join('').trimEnd()+newline+'load-on-startup = false'+newline;
}

function createProfileManagement(root,workers,separate) {
  const slots=Array.isArray(workers)?workers:Array.from({length:workers},(_,i)=>i+1);
  const workerCount=slots.length;
  const useAssignments=separate??workerCount>1;
  const file=path.join(root,'config','models.ini');
  const read=()=>fs.readFileSync(file,'utf8');
  return {
    workerCount,fields:fieldSchema,
    read,
    describe(text,id,limit,reasoningOptions) {
      return {model:id,revision:revision(text,id),settings:effectiveSettings(text,id),fields:fieldSchema(useAssignments?slots:[],limit,reasoningOptions)};
    },
    reasoningDefault(text,id) {
      try {
        const loc=section(text,id);
        return decode('reasoningDefault',valuesIn(text.slice(loc.start,loc.end)).get(schema.reasoningDefault.key));
      } catch { return null; }
    },
    plan({model,settings,expectedRevision,newModel},limit,mode,reasoningOptions) {
      const original=read();
      const version=revision(original,model);
      if (expectedRevision!==undefined && expectedRevision!==version) {
        throw new ProfileError(409,'profile_changed','Die gespeicherten Profileinstellungen wurden inzwischen geändert.',{revision:version});
      }
      const fields=fieldSchema(useAssignments?slots:[],limit,reasoningOptions);
      if (mode==='preflight' && settings===undefined) settings={};
      const temporary=mode==='temporary' || mode==='preflight';
      if (newModel===undefined || settings!==undefined) {
        if (!record(settings) || (mode!=='preflight' && !Object.keys(settings).length)) throw invalid(temporary?'overrides':'settings');
        for (const [field,value] of Object.entries(settings)) {
          if (!Object.hasOwn(fields,field) || (temporary && !fields[field].loadOverride) || !validField(value,fields[field],field)) throw invalid(field);
        }
      }
      const id=newModel ?? model;
      const base=newModel!==undefined ? duplicate(original,model,newModel) : original;
      const originalSettings=effectiveSettings(original,model);
      let text=settings ? editSection(base,id,settings) : base;
      const updated=effectiveSettings(text,id);
      if ((Object.hasOwn(settings ?? {},'vramReserveMiB') || Object.hasOwn(settings ?? {},'gpuLayers')) &&
          updated.vramReserveMiB!==null && ![null,'auto'].includes(updated.gpuLayers)) throw invalid('vramReserveMiB');
      if (Object.hasOwn(settings ?? {},'gpuLayers') && updated.gpuLayers==='auto') {
        text=editFit(text,id);
      }
      if (['kvCacheTypeV','flashAttention'].some(field=>Object.hasOwn(settings ?? {},field)) &&
          updated.kvCacheTypeV && !['f32','f16','bf16'].includes(updated.kvCacheTypeV) &&
          updated.flashAttention==='off') throw invalid('kvCacheTypeV');
      if (updated.batchSize && updated.microBatchSize > updated.batchSize) throw invalid('microBatchSize');
      if (updated.lazyMode==='on' && ['none','mlock','dio'].includes(updated.loadMode)) throw invalid('lazyMode');
      if (updated.speculativeType==='draft-simple' && !parseProfiles(text).get(id.toLowerCase())?.has('spec-draft-model')) {
        throw invalid('speculativeType');
      }
      const backendChanged=newModel!==undefined || (text!==base && Object.hasOwn(settings ?? {},'gpuLayers') && updated.gpuLayers==='auto') || Object.keys(settings ?? {}).some(field=>
        !['displayName','description','reasoningDefault'].includes(field) && originalSettings[field]!==updated[field]);
      return {
        id,original,text,backendChanged,
        settings:updated,slot:useAssignments?(updated.gpuSlot??slots[0]):slots[0],
        save() {
          try {
            if (text!==original) replacePreset(file,text,{backup:true,expected:original});
          } catch (error) {
            if (error instanceof ContextError && error.code==='context_changed') {
              throw new ProfileError(409,'profile_changed','Die gespeicherten Profileinstellungen wurden inzwischen geändert.');
            }
            throw error;
          }
        },
      };
    },
  };
}

function editFit(text,id) {
  if (parseProfiles(text).get(id.toLowerCase())?.get('fit')!=='off') return text;
  const loc=section(text,id);
  const raw=text.slice(loc.start,loc.end);
  const local=/^([ \t]*fit[ \t]*=[ \t]*)off(?=[ \t#;\r\n]|$)/mi;
  if (local.test(raw)) return text.slice(0,loc.start)+raw.replace(local,'$1on')+text.slice(loc.end);
  const newline=text.includes('\r\n')?'\r\n':'\n';
  return text.slice(0,loc.start)+raw.trimEnd()+newline+'fit = on'+newline+text.slice(loc.end);
}

function labels(text,id) {
  try {
    const loc=section(text,id);
    const values=valuesIn(text.slice(loc.start,loc.end));
    const displayName=decode('displayName',values.get(schema.displayName.key));
    const description=decode('description',values.get(schema.description.key));
    return {...(displayName && {displayName}),...(description && {description})};
  } catch { return {}; }
}

module.exports={ProfileError,createProfileManagement,labels,record,managePath,duplicatePath,preflightPath,loadStatusPath,cachePath};
