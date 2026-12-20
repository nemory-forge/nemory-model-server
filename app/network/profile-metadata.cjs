'use strict';
const fs = require('node:fs');
const path = require('node:path');
const {createHash} = require('node:crypto');
const {parseProfiles} = require('./model-memory.cjs');
const {replacePreset} = require('./profile-context.cjs');
const {contextSettings} = require('./profile-context.cjs');

// general.file_type uses llama_ftype, not the element-wise ggml_type enum.
const fileTypes = new Map([
  [0,'F32'], [1,'F16'], [2,'Q4_0'], [3,'Q4_1'], [7,'Q8_0'],
  [8,'Q5_0'], [9,'Q5_1'], [10,'Q2_K'], [11,'Q3_K_S'], [12,'Q3_K_M'],
  [13,'Q3_K_L'], [14,'Q4_K_S'], [15,'Q4_K_M'], [16,'Q5_K_S'], [17,'Q5_K_M'],
  [18,'Q6_K'], [19,'IQ2_XXS'], [20,'IQ2_XS'], [21,'Q2_K_S'], [22,'IQ3_XS'],
  [23,'IQ3_XXS'], [24,'IQ1_S'], [25,'IQ4_NL'], [26,'IQ3_S'], [27,'IQ3_M'],
  [28,'IQ2_S'], [29,'IQ2_M'], [30,'IQ4_XS'], [31,'IQ1_M'], [32,'BF16'],
  [36,'TQ1_0'], [37,'TQ2_0'], [38,'MXFP4'], [39,'NVFP4'], [40,'Q1_0'],
]);
const modalityValues = new Set(['text','image','audio','video']);
const reasoningValues = new Set(['none','off','on','minimal','low','medium','high','xhigh','auto']);

function fileIdentity(stat) {
  return [stat.size,stat.mtimeMs,stat.ctimeMs,stat.ino];
}

function cachedRead(cache, file, read) {
  try {
    const stat = fs.statSync(file);
    if (!stat.isFile()) return;
    const token = fileIdentity(stat).join(':');
    const previous = cache.get(file);
    if (previous?.token === token) return previous.value;
    const value = read(file,stat);
    cache.set(file,{token,value});
    return value;
  } catch {
    cache.delete(file);
    return undefined;
  }
}

function readSmallJson(file,stat) {
  if (stat.size > 1024*1024) return;
  return JSON.parse(fs.readFileSync(file,'utf8').replace(/^\uFEFF/,''));
}

function modelHeader(file,stat) {
  const descriptor = fs.openSync(file,'r');
  const end = Math.min(stat.size,32*1024*1024);
  const buffer = Buffer.alloc(64*1024);
  const result = {};
  const contexts = new Map();
  let offset = 0, pageStart = -1, pageEnd = -1;
  const skip = size => {
    if (!Number.isSafeInteger(size) || size < 0 || offset+size > end) throw new RangeError();
    const previous = offset;
    offset += size;
    return previous;
  };
  const read = size => {
    const start = skip(size);
    if (start < pageStart || start+size > pageEnd) {
      pageStart = start;
      pageEnd = start+fs.readSync(descriptor,buffer,0,Math.min(buffer.length,end-start),start);
    }
    if (start+size > pageEnd) throw new RangeError();
    return buffer.subarray(start-pageStart,start-pageStart+size);
  };
  const u32 = () => read(4).readUInt32LE();
  const len = () => Number(read(8).readBigUInt64LE());
  const widths = [1,1,2,2,4,4,4,1,0,0,8,8,8];
  try {
    if (read(4).toString('ascii') !== 'GGUF' || ![2,3].includes(u32())) return;
    skip(8); // Tensor count.
    const count = len();
    if (count > 100000) return;
    for (let i=0; i<count; i++) {
      const keyLength = len();
      if (keyLength > 4096) break;
      const key = read(keyLength).toString('utf8');
      const kind = u32();
      if (kind === 8) {
        const size = len();
        if (['general.name','general.architecture','general.size_label'].includes(key) && size <= 512) {
          const value = label(read(size).toString('utf8'));
          if (key === 'general.name') result.name = value;
          if (key === 'general.architecture' && /^[a-z0-9_-]+$/i.test(value ?? '')) result.architecture = value;
          if (key === 'general.size_label') result.parameterLabel = value;
        } else skip(size);
      } else if (kind === 9) {
        const item = u32(), items = len();
        if (items > 1000000) break;
        if (item === 8) {
          for (let n=0; n<items; n++) skip(len());
        } else if (widths[item]) skip(items*widths[item]);
        else break;
      } else if (kind === 4 && key === 'general.file_type') {
        result.quantization = fileTypes.get(u32());
      } else if ((kind === 4 || kind === 10) && (key.endsWith('.context_length') || key === 'general.parameter_count')) {
        const value = kind === 4 ? u32() : len();
        if (Number.isSafeInteger(value) && value > 0) {
          if (key === 'general.parameter_count') result.parameterCount = value;
          else contexts.set(key,value);
        }
      } else if (widths[kind]) skip(widths[kind]);
      else break;
      // Other useful GGUF fields can follow the tokenizer metadata.
    }
  } catch (error) {
    // Metadata beyond the traversal limit is unknown. Keep complete fields.
    if (!(error instanceof RangeError)) throw error;
  } finally { fs.closeSync(descriptor); }
  result.modelContextTokens = contexts.get(result.architecture+'.context_length');
  return result;
}

function label(value) {
  if (typeof value !== 'string' || /[\\/\x00-\x1f\x7f]/.test(value)) return;
  const trimmed = value.trim();
  return trimmed && trimmed.length <= 120 ? trimmed : undefined;
}

const quantizationSuffix = /(?:[\s._-]+)((?:UD-)?(?:IQ[1-9]_[A-Z0-9_]+|Q[1-9]_(?:K_(?:XS|S|M|L|XL)|[01]|[A-Z0-9_]+)|MXFP4|NVFP4|BF16|F16|F32|TQ[12]_0))$/i;
const sourcePrecisionLabel = /^(?:BF16|F(?:P)?(?:16|32))[\s._-]+(?:src|source)$/i;

function modelDisplayFields(name, id, quantization, file) {
  const clean = value => value.replace(/\.gguf$/i,'').replace(/(?:[-–—_\s]+(?:ctx[-_\s]*)?\d+k)(?:[-_]\d+)?$/i,'');
  const filename = file && clean(path.basename(file).replace(/-\d{5}-of-\d{5}(?=\.gguf$)/i,''));
  const embeddedName = label(name);
  const title = clean((sourcePrecisionLabel.test(embeddedName ?? '') ? filename : embeddedName) || id);
  const suffix = quantizationSuffix.exec(title);
  const fileQuantization = filename && quantizationSuffix.exec(filename)?.[1];
  const format = fileQuantization?.toUpperCase() ?? label(quantization) ?? suffix?.[1]?.toUpperCase();
  const base = (suffix ? title.slice(0,suffix.index) : title).trim();
  return {displayName:base || title || id,...(format && {quantization:format})};
}

function modelStat(file) {
  try {
    const stat = fs.statSync(file);
    return stat.isFile() ? stat : undefined;
  } catch { return undefined; }
}

function modelFileIdentities(root,settings) {
  if (!settings?.get('model')) return;
  const files = [];
  for (const key of ['model','mmproj','chat-template-file']) {
    const value = settings.get(key);
    if (!value) continue;
    const file = path.resolve(root,value);
    const stat = modelStat(file);
    if (!stat) return;
    files.push([key,file,...fileIdentity(stat)]);
  }
  const main = path.resolve(root,settings.get('model'));
  const shard = /^(.*)-00001-of-(\d{5})\.gguf$/i.exec(main);
  if (shard) {
    const count = Number(shard[2]);
    if (count < 2 || count > 256) return;
    for (let i=2;i<=count;i++) {
      const file = shard[1]+'-'+String(i).padStart(5,'0')+'-of-'+shard[2]+path.extname(main);
      const stat = modelStat(file);
      if (!stat) return;
      files.push(['shard',file,...fileIdentity(stat)]);
    }
  }
  return files;
}

function legacyInputs(root,settings) {
  const files=modelFileIdentities(root,settings);
  if (!files) return;
  const config = [...settings].filter(([key])=>!['load-on-startup','slot-save-path',
    '# nms-save-prompt-cache','# nms-prompt-cache-limit-mib','# nms-reasoning-default'].includes(key)).sort(([a],[b])=>a.localeCompare(b,'en'));
  return [config,files];
}

function legacyFingerprint(build,backend,inputs) {
  return createHash('sha256').update(JSON.stringify([build,backend,...inputs])).digest('hex');
}

function fingerprint(root,settings,build,backend) {
  if (typeof build !== 'string' || !['cuda','vulkan'].includes(backend)) return;
  const inputs=legacyInputs(root,settings);
  if (inputs) return legacyFingerprint(build,backend,inputs);
}

function reasoningFingerprint(root,settings) {
  const files=modelFileIdentities(root,settings);
  if (!files) return;
  const templateKeys=['jinja','chat-template','chat-template-file','chat-template-kwargs',
    'reasoning','reasoning-format','reasoning-budget','reasoning-budget-message'];
  const template=templateKeys.map(key=>[key,settings.get(key) ?? null]);
  return createHash('sha256').update(JSON.stringify(['nms-reasoning-v1',template,files])).digest('hex');
}

function integerSetting(settings, keys, minimum) {
  const value = keys.map(key=>settings?.get(key)).find(value=>value!==undefined);
  if (!/^(?:0|[1-9]\d*)$/.test(value ?? '')) return;
  const number = Number(value);
  return Number.isSafeInteger(number) && number >= minimum ? number : undefined;
}

function validatedReasoning(value) {
  if (value === false) return false;
  const stream = value?.streamField === 'choices[].delta.reasoning_content' ? {streamField:value.streamField} : {};
  if (value?.mode === 'fixed' && value.parameter === undefined && value.options === undefined && value.default === undefined) {
    return {mode:'fixed',...stream};
  }
  if (!Array.isArray(value?.options) || !value.options.length) return;
  const {parameter,options,default:standard} = value;
  const distinct = new Set(options);
  if (distinct.size !== options.length || !distinct.has(standard)) return;
  if (parameter === 'chat_template_kwargs.enable_thinking' && distinct.has(false) && distinct.has(true) && distinct.size === 2) {
    return {parameter,options:[false,true],default:standard,...stream};
  }
  if (parameter === 'reasoning_effort' && options.every(option=>reasoningValues.has(option))) {
    return {parameter,options,default:standard,...stream};
  }
}

const generationSettings = {
  temperature:['temp','temperature'], top_p:['top-p'], top_k:['top-k'], seed:['seed'], max_tokens:['n-predict','predict'],
  min_p:['min-p'], repeat_penalty:['repeat-penalty'],
};

function generationDefaults(settings) {
  const values = {};
  for (const [name,keys] of Object.entries(generationSettings)) {
    const raw = keys.map(key=>settings?.get(key)).find(value=>value!==undefined);
    if (/^-?\d+(?:\.\d+)?(?:e[+-]?\d+)?$/i.test(raw ?? '') && Number.isFinite(Number(raw))) values[name] = Number(raw);
  }
  return values;
}

function confirmedParameters(entry) {
  const result = {};
  for (const key of Object.keys(generationSettings)) {
    const row = entry?.[key];
    if (!row || typeof row !== 'object') continue;
    const values = {};
    for (const name of ['minimum','maximum','default']) {
      if (Number.isFinite(row[name])) values[name] = row[name];
    }
    const min = values.minimum ?? -Infinity, max = values.maximum ?? Infinity;
    if (min > max || (values.default !== undefined && (values.default < min || values.default > max))) continue;
    result[key] = values;
  }
  return result;
}

function confirmedFields(entry,reasoning) {
  const capabilities = {};
  for (const key of ['streaming','streamUsage','toolCalls','jsonMode','jsonSchema']) {
    if (typeof entry?.capabilities?.[key] === 'boolean') capabilities[key] = entry.capabilities[key];
  }
  if (reasoning !== undefined) capabilities.reasoning = reasoning;
  const requestParameters = confirmedParameters(entry?.capabilities?.requestParameters);
  if (Object.keys(requestParameters).length) capabilities.requestParameters = requestParameters;
  const modalities = {};
  for (const key of ['input','output']) {
    const items = entry?.modalities?.[key];
    if (Array.isArray(items) && items.length && items.every(item=>modalityValues.has(item))) {
      modalities[key] = [...new Set(items)];
    }
  }
  return {
    ...(label(entry?.displayName) && {displayName:label(entry.displayName)}),
    ...(['llm','embedding','reranker'].includes(entry?.type) && {type:entry.type}),
    ...(Object.keys(modalities).length && {modalities}),
    ...(Object.keys(capabilities).length && {capabilities}),
  };
}

function createProfileMetadata(root) {
  const files = new Map();
  const presets = new Map();
  const assertions = path.join(root,'config','model-api-metadata.json');
  function profile(worker,id) {
    const profiles = worker.presetPath && cachedRead(presets,worker.presetPath,file=>parseProfiles(fs.readFileSync(file,'utf8')));
    const settings = profiles?.get(id.toLowerCase());
    const modelFile = settings?.get('model') && path.resolve(root,settings.get('model'));
    const stat = modelFile && modelStat(modelFile);
    const gguf = stat && cachedRead(files,modelFile,modelHeader);
    const modelKey = stat && Number.isSafeInteger(stat.ino) && stat.ino > 0 ? stat.dev+':'+stat.ino
      : modelFile && (process.platform === 'win32' ? modelFile.toLowerCase() : modelFile);
    return {settings,modelFile,stat,gguf,modelKey};
  }
  function describe(worker,model,savedContext) {
    const id = model.id.toLowerCase();
    const {settings,modelFile,stat,gguf} = profile(worker,id);
    const sidecar = stat && cachedRead(files,modelFile+'.nms-info.json',(file,st)=>({data:readSmallJson(file,st),mtime:st.mtimeMs}));
    const manifest = sidecar?.data?.manifest;
    const matchesSource = manifest?.size === stat?.size && typeof manifest?.file === 'string'
      && path.basename(manifest.file) === path.basename(modelFile) && sidecar.mtime >= stat.mtimeMs
      && /^[a-f0-9]{64}$/i.test(manifest.sha256) && /^[a-f0-9]{40}$/i.test(manifest.revision);
    const store = cachedRead(files,assertions,readSmallJson);
    const entry = store?.schemaVersion === 1 && Object.hasOwn(store.profiles ?? {},id) ? store.profiles[id] : undefined;
    const proofSettings = savedContext !== undefined && settings ? new Map(settings).set('ctx-size',String(savedContext)) : settings;
    const sameRuntime = /^[a-f0-9]{64}$/.test(entry?.fingerprint ?? '')
      && entry.fingerprint === fingerprint(root,proofSettings,worker.build,worker.backend);
    const hasPortableProof = Object.hasOwn(entry ?? {},'reasoningFingerprint');
    const sameTemplate = hasPortableProof
      ? /^[a-f0-9]{64}$/.test(entry.reasoningFingerprint) && entry.reasoningFingerprint === reasoningFingerprint(root,settings)
      : sameRuntime;
    const verified = sameTemplate ? validatedReasoning(entry.capabilities?.reasoning) : undefined;
    const confirmed = confirmedFields(sameRuntime ? entry : undefined,verified);
    const configured = savedContext ?? integerSetting(settings,['ctx-size'],0);
    const contextTokens = configured > 0 ? configured : undefined;
    const limit = Math.min(gguf?.modelContextTokens ?? contextSettings.maximum,contextSettings.maximum);
    const presets = contextSettings.presets.filter(size=>size <= limit);
    const defaults = generationDefaults(settings);
    const maxOutputTokens = integerSetting(settings,['n-predict','predict'],0);
    const limits = {
      ...(contextTokens !== undefined && {contextTokens}),
      ...(maxOutputTokens !== undefined && {maxOutputTokens}),
      ...(gguf?.modelContextTokens && {modelContextTokens:gguf.modelContextTokens}),
    };
    return {
      ...modelDisplayFields(gguf?.name ?? model.displayName,model.id,gguf?.quantization,modelFile),
      ...(matchesSource && {revision:manifest.revision}),
      ...(matchesSource && ['text-generation','conversational','image-text-to-text'].includes(sidecar.data.pipeline) && {type:'llm'}),
      ...(Object.keys(limits).length && {limits}),
      ...(gguf?.architecture && {modelArchitecture:gguf.architecture}),
      ...(gguf?.parameterLabel && {parameterLabel:gguf.parameterLabel}),
      ...((gguf?.parameterCount ?? Number(model.meta?.n_params)) > 0 && Number.isSafeInteger(gguf?.parameterCount ?? Number(model.meta?.n_params))
        && {parameterCount:gguf?.parameterCount ?? Number(model.meta?.n_params)}),
      ...(configured !== undefined && {contextOptions:{
        configuredTokens:configured,presets,custom:{minimumTokens:contextSettings.minimum,maximumTokens:limit},
      }}),
      ...(Object.keys(defaults).length && {generationDefaults:defaults}),
      ...confirmed,
      ...(verified!==undefined && {nmsReasoningSource:'runtime_probe'}),
    };
  }
  describe.modelKey = (worker,id) => profile(worker,id).modelKey;
  describe.modelLimit = (worker,id) => profile(worker,id).gguf?.modelContextTokens;
  describe.reasoningIdentity = (worker,id) => reasoningFingerprint(root,profile(worker,id).settings);
  return describe;
}

function migrateReasoningProof(root,settings,entry,build,backend) {
  if (validatedReasoning(entry?.capabilities?.reasoning) === undefined ||
      !/^[a-f0-9]{64}$/.test(entry?.fingerprint ?? '') ||
      entry.fingerprint !== fingerprint(root,settings,build,backend)) return;
  return {...entry,reasoningFingerprint:reasoningFingerprint(root,settings)};
}

function upgradeReasoningProofs(root,workers) {
  const file=path.join(root,'config','model-api-metadata.json');
  const stat=modelStat(file);
  if (!stat || stat.size>1024*1024) return 0;
  const original=fs.readFileSync(file,'utf8');
  const data=JSON.parse(original.replace(/^\uFEFF/,''));
  if (data.schemaVersion!==1 || !data.profiles || typeof data.profiles!=='object' || Array.isArray(data.profiles)) return 0;

  let migrated=0;
  for (const worker of workers) {
    if (!worker.presetPath || !['cuda','vulkan'].includes(worker.backend)) continue;
    const profiles=parseProfiles(fs.readFileSync(worker.presetPath,'utf8'));
    const runtime=/^b(\d{3,8})$/.exec(worker.build ?? '');
    const builds=[worker.build];
    if (runtime) {
      // Old records kept the digest but lost the source build. Try recent builds only
      // to recover an exact match; older records can supply their known build explicitly.
      const current=Number(runtime[1]);
      for (let offset=1;offset<=128 && offset<current;offset++) builds.push('b'+(current-offset));
    }
    for (const [id,entry] of Object.entries(data.profiles)) {
      if (!entry || Object.hasOwn(entry,'reasoningFingerprint') ||
          validatedReasoning(entry.capabilities?.reasoning)===undefined ||
          !/^[a-f0-9]{64}$/.test(entry.fingerprint ?? '')) continue;
      const settings=profiles.get(id);
      const inputs=legacyInputs(root,settings);
      if (!inputs || !builds.some(build=>typeof build==='string' &&
          ['cuda','vulkan'].some(backend=>legacyFingerprint(build,backend,inputs)===entry.fingerprint))) continue;
      entry.reasoningFingerprint=reasoningFingerprint(root,settings);
      migrated++;
    }
  }
  if (migrated) replacePreset(file,JSON.stringify(data,null,2)+'\n',{expected:original});
  return migrated;
}

if (require.main === module) {
  const [mode,preset,id,build,backend] = process.argv.slice(2);
  if (mode === '--local-catalogue' && preset) {
    try {
      const root=path.dirname(path.dirname(path.resolve(preset)));
      const describe=createProfileMetadata(root);
      const ids=parseProfiles(fs.readFileSync(preset,'utf8')).keys();
      console.log(JSON.stringify(Object.fromEntries(Array.from(ids,id=>{
        const {capabilities,nmsReasoningSource}=describe({presetPath:preset},{id});
        return [id,{...capabilities,reasoningSource:nmsReasoningSource}];
      }))));
    } catch { process.exitCode=2; }
  } else {
  if (mode !== '--fingerprint' || !preset || !id || !build || !backend) process.exit(2);
  try {
    const resolved = path.resolve(preset);
    const profile = parseProfiles(fs.readFileSync(resolved,'utf8')).get(id.toLowerCase());
    const value = fingerprint(path.dirname(path.dirname(resolved)),profile,build,backend);
    if (!value) process.exit(2);
    console.log(value);
  } catch { process.exit(2); }
  }
}

module.exports = {createProfileMetadata,fingerprint,modelDisplayFields,reasoningFingerprint,migrateReasoningProof,upgradeReasoningProofs};
