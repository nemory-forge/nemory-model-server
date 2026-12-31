'use strict';

const fs = require('node:fs');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');
const {createHash, randomBytes} = require('node:crypto');
const {spawn, execFile} = require('node:child_process');
const {once} = require('node:events');
const {setTimeout: delay} = require('node:timers/promises');
const {promisify} = require('node:util');
const serverFields = require("./strata-profile-settings.json");
const {readProfiles} = require('./model-memory.cjs');

const profileKey = '# nms-strata';
// The gateway owns access, process lifetime and device assignment.
const privateKeys = ['api_key','api_keys','api_key_limits','telemetry_read_key','mcp','mcp_config',
  'before_load','before_load_timeout_s','allowed_hosts','trusted_origins','cors_origins',
  'port','host','api_monitor','aliases','idle_unload_s','replicas','replica_groups','split_serve','gpu_roles','open_browser','log','slot_save_path','nmsBinding'];
const reservedOptions = new Set(['host','port','gpu','gpus','gpu-roles','parallel','api-key','mcp-config',
  'before-load','replicas','split-serve','max-context','max-ctx','vision','vision-device','script','serve']);
const reservedEnv = /^STRATA_(?:API_|TELEMETRY_|ALLOWED_|TRUSTED_|CORS_|MCP|HOME$|PROFILE_DIR$|INSTALL_DIR$|RUNTIME_DIR$|STATE_DIR$|SETTINGS_FILE$|DOCUMENTS_DIR$|COMPONENTS_DIR$|UPDATE_FEED$)/;
const fileOptions = new Set(['native','native-dense-gguf','pack','model','gguf','engram','ple-gguf','expert-profile','mtp','loop-adapter','mtp-draft-vocab','draft-model','tokenizer']);
const glimmerFiles = new Set(['mmproj','draft']);
const isGlimmer = source => source.arch === 'muse-glimmer';
const fileOption = (source, option) => fileOptions.has(option) || isGlimmer(source) && glimmerFiles.has(option);
const dflashRequired = 'DFlash2 benötigt eine passende Strata-Engine und ein vollständiges Draft-Paket im Modellordner.';
// The launcher adapts internal methods of this qualified Strata Control build.
const qualifiedTokenizeServers = new Map([
  ['0.1.89','982fce94f7ad1fef74da53541b83b0e5ffea039f73ddf2d25cf05f3373539535'],
  ['0.1.97','305586af81b647a666d23f3638978d5dcdf7e45c798b99361eaf78698e2e5a14'],
  ['0.1.98','09291b9860aec71eec9a098b7031401666ef66119b6ccfdbe44e93ad88411581'],
  // Qwen4 GGUF on Windows CUDA: exact preflight with tool replay, scoped
  // reasoning and the forced tool prefix on the signed Control release.
  ['0.1.99','c7d130c729186f76d8709c68cf5e89c3360d5f33cfa359f6fbc8933385b6822d'],
  ['0.1.100','49e7da4f2d937136b6bad6fcf5f16dd86fa91859462f492915ef4bdb5b52e9db'],
]);
const usesScopedReasoning=version=>qualifiedTokenizeServers.has(version) && version!=='0.1.89';

function inside(folder, file) {
  const relative = path.relative(folder, file);
  return !!relative && relative !== '..' && !relative.startsWith('..' + path.sep) && !path.isAbsolute(relative);
}

function localFile(folder, file) {
  const resolved = fs.realpathSync(file);
  if (!inside(fs.realpathSync(folder), resolved) || !fs.statSync(resolved).isFile()) {
    throw Error('Strata-Datei liegt außerhalb des zugehörigen NMS-Ordners.');
  }
  return resolved;
}

function readSmallJson(file) {
  if (fs.statSync(file).size > 1024 * 1024) throw Error('Strata-Konfiguration ist zu groß.');
  const value = JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
  if (!value || Array.isArray(value) || typeof value !== 'object') throw Error('Ungültige Strata-Konfiguration.');
  return value;
}

function engineArgs(args, overrides) {
  if (!Array.isArray(args) || args.some(arg => typeof arg !== 'string' || /[\r\n\0]/.test(arg))) {
    throw Error('Ungültige Strata-Engine-Argumente.');
  }
  // Existing structured arguments remain in their original order, including repeatable flags.
  for (const [key, value] of Object.entries(overrides)) {
    if (!/^[a-z][a-z0-9-]*$/.test(key) || reservedOptions.has(key) || fileOptions.has(key) || typeof value !== 'string'
      || /[\r\n\0]/.test(value) || value.startsWith('--')) throw Error('Ungültige Strata-Engine-Option: ' + key);
  }
  for (const arg of args) {
    if (arg.startsWith('--') && reservedOptions.has(arg.slice(2).split('=')[0])
      && !['max-context','max-ctx','vision','vision-device','parallel'].includes(arg.slice(2).split('=')[0])) {
      throw Error('Strata-Option wird durch NMS verwaltet: ' + arg.split('=')[0]);
    }
  }
  const replaced = new Set(Object.keys(overrides));
  const result = [];
  for (let index = 0; index < args.length; index++) {
    const arg = args[index];
    const key = arg.startsWith('--') ? arg.slice(2).split('=')[0] : '';
    if (replaced.has(key)) {
      if (!arg.includes('=') && args[index + 1] && !args[index + 1].startsWith('--')) index++;
    } else result.push(arg);
  }
  for (const [key, value] of Object.entries(overrides)) {
    result.push('--' + key);
    if (value) result.push(value);
  }
  return result;
}

function prepareConfig(source, settings, id, context, device, draftPack) {
  const {args = [], user_args = [], env = {}, ...cfg} = source;
  for (const key of privateKeys) delete cfg[key];
  if (cfg.backend !== 'cuda' || !/^CUDA\d+$/.test(device)) throw Error('Strata ist in dieser NMS-Version nur für eine CUDA-GPU eingerichtet.');
  const override = {...settings.options};
  const qwen4 = cfg.arch === 'qwen4exp_q4_lite';
  const glimmer = isGlimmer(cfg);
  if (glimmer && ['ctx','capacity','batch','mmproj','draft','vision-mode'].some(key => Object.hasOwn(override,key))) {
    throw Error('Kontext, Anfrageplätze und Zusatzdateien von Muse Glimmer werden über das NMS-Profil verwaltet.');
  }
  const nativeQwen4 = qwen4 && !args.some(arg => arg === '--native' || arg.startsWith('--native='));
  const ggufRamReserve = qwen4 && !nativeQwen4 ? override['ram-reserve-mib'] : undefined;
  if (ggufRamReserve !== undefined) delete override['ram-reserve-mib'];
  if (nativeQwen4) {
    if (override['vram-reserve-mib'] !== undefined) {
      override['vram-reserve']=override['vram-reserve-mib'];
      delete override['vram-reserve-mib'];
    }
    if (override.prefill !== undefined) {
      if (override.prefill !== 'auto') override.chunk=override.prefill;
      delete override.prefill;
    }
  }
  let modelArgs = engineArgs([...args, ...user_args], override);
  const controlled = (key, value, extra = {}) => {
    // Managed keys may be present in Control's generated configuration.
    const options = new Set([key]);
    if (key === 'vision') options.add('vision-device');
    const result = [];
    for (let index = 0; index < modelArgs.length; index++) {
      const arg = modelArgs[index];
      if (arg.startsWith('--') && options.has(arg.slice(2).split('=')[0])) {
        if (!arg.includes('=') && modelArgs[index + 1] && !modelArgs[index + 1].startsWith('--')) index++;
      } else result.push(arg);
    }
    if (value !== undefined) result.push('--' + key, String(value));
    for (const [name, setting] of Object.entries(extra)) result.push('--' + name, setting);
    modelArgs = result;
  };
  if (glimmer) {
    if (context > 0) {
      controlled('capacity');
      controlled('ctx', context);
    }
    if (settings.parallel) {
      controlled('batch');
      controlled('parallel', settings.parallel);
    }
  } else if (context > 0) {
    const key = modelArgs.some(arg => arg === '--max-ctx' || arg.startsWith('--max-ctx=')) ? 'max-ctx' : 'max-context';
    controlled(key, context);
  }
  if (glimmer && settings.vision) {
    if (settings.vision === 'off') {
      delete cfg.glimmer_mmproj;
      delete cfg.glimmer_vision_device;
      cfg.ui_vision_enabled = false;
      controlled('mmproj');
      controlled('vision-mode');
    } else {
      if (!cfg.glimmer_mmproj) throw Error('Für Muse Glimmer fehlt ein vorbereiteter Vision-Projektor.');
      cfg.ui_vision_enabled = true;
      if (settings.vision === 'cpu' || settings.vision === 'gpu') {
        cfg.glimmer_vision_device = settings.vision;
        controlled('vision-mode',settings.vision);
      }
    }
  } else if (settings.vision) {
    // Strata Control configures encoder assets in the prepared profile; NMS can disable them.
    if (settings.vision === 'off') {
      delete cfg.vision;
      delete cfg.vision_config;
      delete cfg.qwen4_vision;
      cfg.vision_enabled = false;
      controlled('vision');
    } else if (!cfg.vision && !cfg.vision_config && !cfg.qwen4_vision && !modelArgs.some(arg => arg === '--vision' || arg.startsWith('--vision='))) {
      throw Error('Bereite die gewählte Vision-Unterstützung zuerst in Strata Control vor.');
    } else if (settings.vision === 'cpu' || settings.vision === 'gpu') {
      if (qwen4 && !nativeQwen4 && cfg.vision?.mmproj && cfg.vision?.exe) {
        cfg.vision = {...cfg.vision, gpu:settings.vision === 'gpu'};
      } else if (nativeQwen4 && modelArgs.some(arg => arg === '--vision' || arg.startsWith('--vision='))) {
        controlled('vision-device',settings.vision);
      } else {
        throw Error('Das Vision-Gerät kann für dieses Strata-Profil nicht gewählt werden.');
      }
    }
  }
  const environment = {};
  for (const [key, value] of Object.entries({...env, ...settings.env})) {
    if (!/^STRATA_[A-Z0-9_]+$/.test(key) || reservedEnv.test(key)) continue;
    if (typeof value !== 'string' || /[\r\n\0]/.test(value)) throw Error('Ungültige Strata-Variable: ' + key);
    if (value) environment[key] = value;
    else delete environment[key];
  }
  const drafting = settings.server?.drafting;
  for (const [key, value] of Object.entries(settings.server ?? {})) {
    if (!Object.hasOwn(serverFields,key)) throw Error('Unbekannte Strata-Modelleinstellung: ' + key);
    if (key === 'drafting' || key === 'resource_profile' || key === 'automatic_context' || key === 'mtp' && drafting !== undefined) continue;
    if (key === 'mtp') {
      for (const [asset,mode] of [['qwen4_mtp','qwen4_mtp_mode'],['ling32_mtp','ling32_mtp_mode']]) {
        if (!cfg[asset]) continue;
        if (value) cfg[mode]='on';
        else {delete cfg[asset];delete cfg[mode];}
      }
      if (!value) {
        controlled('mtp');
        controlled('mtp-auto');
      }
    }
    if (key === 'loop') {
      if (value && !cfg.qwen4_loop && !modelArgs.some(arg => arg === '--loop-adapter' || arg.startsWith('--loop-adapter='))) {
        throw Error('Keine vorbereitete Loop-Zusatzdatei zugeordnet.');
      }
      if (!value) {
        delete cfg.qwen4_loop;
        delete cfg.loop_direct_t1;
        for (const option of ['loop-adapter','loop-passes','loop-coda','loop-direct-t1']) controlled(option);
      }
      continue;
    }
    if (key === 'effort') {
      if (cfg.arch !== 'qwen4exp_q4_lite') throw Error('Dieses Strata-Profil unterstützt die Auswahl der Reasoning-Stufe nicht.');
      cfg.effort = value;
      cfg.thinking = cfg.ui_thinking_written = value === 'off' ? 'off' : 'on';
      delete cfg.reasoning_effort;
      continue;
    }
    if (key.startsWith('sampling.')) {
      cfg.sampling = {...cfg.sampling, [key.slice('sampling.'.length)]:value};
    } else cfg[key] = value;
  }
  if (glimmer && drafting !== undefined) {
    if (!['auto','off','dflash2'].includes(drafting)) throw Error('Muse Glimmer unterstützt kein MTP.');
    if (drafting === 'dflash2' && !cfg.glimmer_draft) throw Error(dflashRequired);
    cfg.drafting = drafting;
    if (drafting === 'off') {
      delete cfg.glimmer_draft;
      controlled('draft');
    }
  } else if (drafting !== undefined) {
    if (!serverFields.drafting.values.includes(drafting)) throw Error('Ungültiger Strata-Modus zum Vorausraten.');
    cfg.drafting = drafting;
    delete cfg.mtp;
    delete cfg.dflash2;
    delete cfg.draft_model;
    delete cfg.draft_tap;
    for (const flag of ['draft','draft-model','draft-tap','draft-fallback','draft-conf','draft-mtp-spec','draft-cap']) controlled(flag);
    for (const [asset,mode] of [['qwen4_mtp','qwen4_mtp_mode'],['ling32_mtp','ling32_mtp_mode']]) {
      if (cfg[asset]) cfg[mode] = drafting === 'mtp' ? 'on' : 'auto';
    }
    if (drafting === 'off' || drafting === 'dflash2') {
      for (const flag of ['mtp','mtp-auto','mtp-q4','mtp-hnorm','mtp-window','mtp-draft-vocab','spec-min-p','batch-mtp']) controlled(flag);
    }
    if (drafting === 'off') cfg.mtp = false;
    if (drafting === 'dflash2') {
      if (!draftPack) throw Error(dflashRequired);
      if ((settings.parallel ?? 1) > 1 || settings.server?.loop === true) {
        throw Error('DFlash2 benötigt bei diesem Profil eine Anfrage gleichzeitig und ausgeschalteten Strata Loop.');
      }
      delete cfg.qwen4_loop;
      delete cfg.loop_direct_t1;
      delete cfg.qwen4_mtp;
      delete cfg.qwen4_mtp_mode;
      for (const flag of ['loop-adapter','loop-passes','loop-coda','loop-direct-t1']) controlled(flag);
      cfg.parallel = 1;
      // The native Windows build advertises DFlash2, but Control's older
      // vocabulary probe misses its flags. This upstream mode keeps the
      // verified pack and the explicit native engine arguments intact.
      cfg.drafting = 'manual';
      controlled('draft', 'dflash2');
      controlled('draft-model', draftPack.file);
      controlled('draft-fallback', 'none');
      controlled('draft-tap', draftPack.tap);
      controlled('mtp-draft-vocab', draftPack.vocab);
      controlled('spec', override.spec || draftPack.window);
      controlled('draft-conf', override['draft-conf'] || draftPack.confidence);
    }
  }
  if (ggufRamReserve !== undefined) {
    const mib = Number(ggufRamReserve);
    if (!Number.isFinite(mib) || mib < 0 || mib > 1048576) throw Error('Ungültige Strata-RAM-Reserve.');
    environment.STRATA_RAM_KEEP_GIB = String(mib / 1024);
  }
  delete cfg.layer_split;
  delete cfg.hip_ordinal;
  const gpu = Number(device.slice(4));
  return {...cfg, model_name:id, args:modelArgs, env:environment, gpu:[gpu],
    ...(settings.parallel && {parallel:settings.parallel}), open_browser:false};
}

function resourceArgs(args, profile, {ramMiB, vramMiB, vision, overrides}) {
  if (!profile) return args;
  const performance = profile === 'performance';
  const floor = Math.max(vramMiB > 16384 ? 1024 : 1536, vision ? 2048 : 0);
  const vramReserve = performance || vramMiB <= 16384 ? floor : Math.max(floor,Math.floor(vramMiB * 0.2));
  const replace = new Map();
  if (!overrides['ram-reserve-mib'] && !args.some(arg=>arg === '--ram-budget-mib' || arg.startsWith('--ram-budget-mib='))) {
    replace.set('ram-reserve-mib', performance ? 2048 : Math.round(ramMiB * 0.2));
  }
  if (!overrides['vram-reserve-mib'] && !overrides['vram-reserve']) replace.set('vram-reserve',vramReserve);
  return engineArgs(args,Object.fromEntries([...replace].map(([key,value])=>[key,String(value)])));
}

async function allocatePort() {
  const server = http.createServer();
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const port = server.address().port;
  await new Promise(resolve => server.close(resolve));
  return port;
}

function foreignComputeProcess(report, ownedPid) {
  const processes = /<processes>([\s\S]*?)<\/processes>|<processes\s*\/>/i.exec(report);
  if (!processes) throw Error('Die NVIDIA-Prozessliste konnte nicht geprüft werden.');
  const tag = (entry,name) => new RegExp('<'+name+'>([^<]*)</'+name+'>','i').exec(entry)?.[1]?.trim();
  for (const [,entry] of (processes[1] ?? '').matchAll(/<process_info>([\s\S]*?)<\/process_info>/gi)) {
    const pid = tag(entry,'pid');
    const type = tag(entry,'type');
    const name=path.win32.basename(tag(entry,'process_name') ?? '');
    if (!/^\d+$/.test(pid ?? '') || !['C','G','C+G','G+C'].includes(type)) {
      throw Error('Die NVIDIA-Prozessliste konnte nicht geprüft werden.');
    }
    if (pid === String(ownedPid) || type === 'G') continue;
    // WDDM reports the shell, WebView and overlays as C+G too.
    // Keep blocking pure compute and recognisable inference processes.
    if (type === 'C' || /^(?:strata(?:[-_.].*)?|llama(?:[-_.].*)?|ollama(?:[-_.].*)?|python(?:w|[\d.]*)\.exe|koboldcpp.*\.exe|lmstudio.*\.exe)$/i.test(name)) {
      return true;
    }
  }
  return false;
}

function runtimePaths(directory) {
  const active = path.join(directory, 'nms-strata-active.json');
  if (!fs.existsSync(active)) return {control:path.join(directory,'control'), components:path.join(directory,'components')};
  const record = readSmallJson(active);
  if (!/^version-[0-9]+-[a-f0-9]{16}$/.test(record.generation)) throw Error('Ungültiger Strata-Installationsstand.');
  const root = path.join(directory,'managed',record.generation);
  const components = path.join(root,'components');
  const component = {'strata-engine':path.join(components,'engine','managed',record.engineEntry),
    'strata-q4-lite':path.join(components,'shapes','q4_lite','engine','managed',record.qwen4Entry)};
  if (typeof record.glimmerEntry === 'string' && /^[a-zA-Z0-9_-]+\.exe$/.test(record.glimmerEntry)) {
    component['strata-glimmer'] = path.join(components,'shapes','glimmer','engine','managed',record.glimmerEntry);
  }
  return {control:path.join(root,'control'),controlVersion:record.controlVersion,components,component};
}

function createReasoningStore(directory) {
  const proofDirectory = path.join(directory,'reasoning');
  const proofPath = id => path.join(proofDirectory,createHash('sha256').update(id).digest('hex')+'.json');
  function identity(worker, config) {
    try {
      if (!config) return;
      const {control,controlVersion,component} = runtimePaths(directory);
      const configFile = localFile(path.join(directory,'profiles'),config.settings.runConfig);
      const source = readSmallJson(configFile);
      const model = fs.realpathSync(config.profile.get('model'));
      bindModel(directory,source,model);
      const entry = source.exe?.split('/');
      const componentExe = entry?.[0].startsWith('component:') && component?.[entry[0].slice(10)];
      const engine = componentExe && entry[1]
        ? path.join(path.dirname(componentExe),entry[1].endsWith('.exe') ? entry[1] : entry[1]+'.exe')
        : componentExe || source.exe;
      const args = [...(source.args ?? []),...(source.user_args ?? [])];
      const assets = args.flatMap((argument,index) => {
        if (!argument.startsWith('--')) return [];
        const [option,value] = argument.slice(2).split(/=(.*)/s,2);
        const file = value ?? args[index+1];
        return fileOption(source,option) && file && !file.startsWith('--') ? [file] : [];
      });
      const files = [model,engine,source.tokenizer,...assets,
        ...['server.py','frontend.py','responses.py','chat_template.jinja'].map(file=>path.join(control,'serve',file))];
      if (source.tokenizer && fs.statSync(source.tokenizer).isDirectory()) {
        for (const file of fs.readdirSync(source.tokenizer)) {
          if (/\.(json|jinja|model|tiktoken)$/i.test(file)) files.push(path.join(source.tokenizer,file));
        }
      }
      const stamps = [...new Set(files.filter(Boolean))].sort().map(file=>{
        const resolved=fs.realpathSync(file);
        const {size,mtimeMs,ctimeMs}=fs.statSync(resolved);
        return [resolved,size,mtimeMs,ctimeMs];
      });
      return createHash('sha256').update(JSON.stringify([
        usesScopedReasoning(controlVersion) ? 2 : 1,worker.device,worker.backend,controlVersion,config.settings,source,stamps,
      ])).digest('hex');
    } catch { return undefined; }
  }
  function read(id, fingerprint) {
    if (!fingerprint) return;
    try {
      const proof = readSmallJson(proofPath(id));
      const options = ['none','low','medium','high','xhigh'].filter(value=>proof.options?.includes(value));
      if (proof.fingerprint === fingerprint && Array.isArray(proof.options) &&
          options.length === proof.options.length && options.includes('none') && options.length > 1) {
        return {parameter:'reasoning_effort',options};
      }
    } catch { /* Missing or unreadable proof stays unknown. */ }
  }
  function write(id, fingerprint, options) {
    if (!fingerprint) return;
    const file = proofPath(id);
    const temporary = file+'.'+randomBytes(8).toString('hex')+'.tmp';
    try {
      fs.mkdirSync(proofDirectory,{recursive:true});
      fs.writeFileSync(temporary,JSON.stringify({fingerprint,options}),{flag:'wx'});
      fs.renameSync(temporary,file);
    } catch {
      try { fs.rmSync(temporary,{force:true}); } catch {}
    }
  }
  return {identity,read,write};
}

function bindModel(directory, source, modelPath) {
  const model = fs.realpathSync(modelPath);
  const args = [...(source.args ?? []), ...(source.user_args ?? [])];
  const paths = args.flatMap((argument,index) => {
    if (!argument.startsWith('--')) return [];
    const [option,value] = argument.slice(2).split(/=(.*)/s,2);
    return fileOption(source,option) ? [value ?? args[index+1]] : [];
  });
  const normalize = value => fs.realpathSync(value).toLowerCase();
  const binding = source.nmsBinding;
  if (!binding) {
    if (!paths.some(file => typeof file === 'string' && path.isAbsolute(file) && fs.existsSync(file) && normalize(file) === model.toLowerCase())) {
      throw Error('Die Strata-Konfiguration ist nicht an die ausgewählte Modelldatei gebunden. Bereite das Profil erneut vor.');
    }
    return;
  }
  const models = fs.realpathSync(binding.modelRoot);
  const prepared = fs.realpathSync(binding.preparedRoot);
  const own = fs.realpathSync(directory);
  if (normalize(binding.model) !== model.toLowerCase() || !inside(models,model)
      || !inside(fs.realpathSync(path.join(directory,'prepared')),prepared) || !Array.isArray(binding.files)) {
    throw Error('Die Strata-Konfiguration gehört nicht zu diesem Modellprofil.');
  }
  const same = binding.files.some(file => normalize(file.path) === model.toLowerCase());
  if (!same || binding.files.some(file => !inside(models,fs.realpathSync(file.path)) || fs.statSync(file.path).size !== file.size)) {
    throw Error('Die Modelldateien haben sich seit der Strata-Vorbereitung geändert.');
  }
  const namedDraft = typeof source.dflash2 === 'string' ? source.dflash2 : source.dflash2?.pack;
  for (const asset of [...paths, source.tokenizer, source.cwd, source.qwen4_mtp, source.qwen4_loop, source.ling32_mtp, source.draft_model, namedDraft,
    source.vision?.mmproj, source.vision_config?.mmproj, source.qwen4_vision,source.glimmer_mmproj,source.glimmer_draft,
    ...(source.lib_dirs ?? [])].filter(Boolean)) {
    const actual = fs.realpathSync(asset);
    if (![models,prepared,own].some(root => root === actual || inside(root,actual))) {
      throw Error('Eine Strata-Zusatzdatei liegt außerhalb des zugehörigen Modell- oder Serverordners.');
    }
  }
}

function findDraftPacks(source, control, directory) {
  if (source.nmsBinding?.customGguf) throw Error(dflashRequired);
  const recipe = serverFields.drafting.dflash2.families[source.nmsBinding?.family];
  if (!recipe?.engines.includes(source.exe) || !source.nmsBinding?.modelRoot) throw Error(dflashRequired);
  const models = fs.realpathSync(source.nmsBinding.modelRoot);
  const vocab = localFile(control,path.join(control,'data','draft_vocab.bin'));
  // Strata may import a single family from <data>/models/<family>, while its
  // verified draft packs are shared in <data>/dflash2.
  const parent = path.dirname(models);
  const roots = [models];
  if (path.basename(parent).toLowerCase() === 'models') roots.push(path.dirname(parent));
  const cache = path.join(directory,'drafting');
  if (fs.existsSync(cache) && inside(fs.realpathSync(directory),fs.realpathSync(cache))) roots.unshift(fs.realpathSync(cache));
  const candidates = [];
  for (const root of roots) {
    for (const pack of recipe.packs) {
      const candidate = path.join(root,'dflash2',pack.name);
      if (!fs.existsSync(candidate)) continue;
      try {
        const file = localFile(root,candidate);
        if (fs.statSync(file).size === pack.size) candidates.push({file,vocab,tap:recipe.tap,window:recipe.window,confidence:recipe.confidence,sha256:pack.sha256});
      } catch {
        // A missing or unreadable local pack must not mask a valid one.
      }
    }
  }
  if (!candidates.length) throw Error(dflashRequired);
  return candidates;
}

async function verifyLaunch({draftPacks, run}, canceled) {
  if (!draftPacks) return;
  for (const pack of draftPacks) {
    const hash = createHash('sha256');
    try {
      for await (const chunk of fs.createReadStream(pack.file)) {
        if (canceled()) break;
        hash.update(chunk);
      }
    } catch (error) {
      if (!['ENOENT','EACCES','EPERM'].includes(error?.code)) throw error;
      continue;
    }
    if (canceled()) throw Error('Strata-Start abgebrochen.');
    if (hash.digest('hex') === pack.sha256) {
      run.args[run.args.indexOf('--draft-model')+1]=pack.file;
      return;
    }
  }
  throw Error('Das DFlash2-Draft-Paket hat eine ungültige SHA-256-Prüfsumme.');
}

function createStrataRuntime(root, {request, ownsListener}) {
  const directory = path.join(root, 'strata');
  const reasoningStore = createReasoningStore(directory);
  let active;
  const configFor = profile => {
    const raw = profile?.get(profileKey);
    return raw ? {profile, settings:JSON.parse(raw)} : null;
  };
  const presets = worker => worker.presetPath ? readProfiles(worker.presetPath) : new Map();
  const settingsFor = (worker, id) => id ? configFor(presets(worker).get(id.toLowerCase())) : null;
  const lookup = (worker, id) => active?.worker === worker && (!id || active.id === id) ? active : null;
  const reasoningIdentity = (worker,id) => reasoningStore.identity(worker,settingsFor(worker,id));
  function reasoningFor(worker,id) {
    const instance = lookup(worker,id);
    const fingerprint = reasoningIdentity(worker,id);
    if (instance) {
      return fingerprint === instance.reasoningIdentity ? instance.reasoning ?? reasoningStore.read(id,fingerprint) : undefined;
    }
    return reasoningStore.read(id,fingerprint);
  }
  const list = (worker, models) => {
    const entries = presets(worker);
    const listed = new Set(models.data.map(model => model.id.toLowerCase()));
    const missing = [...entries].filter(([id, profile]) => !listed.has(id) && profile.has(profileKey))
      .map(([id, profile]) => ({id, status:{value:'unloaded',args:['--model',profile.get('model')]}}));
    return {
      ...models,
      data:[...models.data,...missing].map(model => {
        if (!entries.get(model.id.toLowerCase())?.has(profileKey)) return model;
        const instance = lookup(worker, model.id);
        return {...model, status:{...model.status,value:instance?.state ?? 'unloaded'}, nmsRuntime:'strata'};
      }),
    };
  };
  async function stop() {
    const instance = active;
    if (!instance) return;
    if (instance.child.exitCode === null && instance.child.signalCode === null && instance.child.pid) {
      instance.state = 'unloading';
      const exited = once(instance.child, 'exit').catch(() => {});
      try {
        await promisify(execFile)('taskkill.exe', ['/PID', String(instance.child.pid), '/T', '/F'],
          {windowsHide:true, timeout:8000});
      } catch {
        if (instance.child.exitCode === null && instance.child.signalCode === null) {
          throw Error('Der NMS-Strata-Prozess konnte nicht beendet werden.');
        }
      }
      await Promise.race([exited, delay(3000, undefined, {ref:false})]);
      if (instance.child.exitCode === null && instance.child.signalCode === null) throw Error('Der NMS-Strata-Prozess läuft noch.');
    }
    if (active === instance) active = undefined;
    fs.rmSync(instance.file,{force:true});
  }
  function prepare(worker, id, config) {
    if (worker.mode !== 'single' || worker.devices?.length !== 1 || worker.backend !== 'cuda' || worker.device !== 'CUDA0') {
      throw Error('Strata benötigt in dieser Version den Einzel-GPU-Modus mit NVIDIA CUDA.');
    }
    const {control,controlVersion,components,component} = runtimePaths(directory);
    const python = localFile(control, path.join(control, 'python', 'python.exe'));
    const server = localFile(control, path.join(control, 'serve', 'server.py'));
    const sourceFile = localFile(path.join(directory, 'profiles'), config.settings.runConfig);
    const source = readSmallJson(sourceFile);
    bindModel(directory,source,config.profile.get('model'));
    source.backend ??= 'cuda';
    const program = executable => {
      if (typeof executable !== 'string' || !executable.startsWith('component:')) return localFile(directory, executable);
      const [name, helper, remaining] = executable.slice('component:'.length).split('/');
      const engine = component?.[name];
      if (!engine || remaining !== undefined || (helper && !/^[a-zA-Z0-9_-]+(?:\.exe)?$/.test(helper))) {
        throw Error('Die benötigte Strata-Engine fehlt.');
      }
      return localFile(directory, helper ? path.join(path.dirname(engine),helper.endsWith('.exe')?helper:helper+'.exe') : engine);
    };
    const resolved = program(source.exe);
    if (source.exe.startsWith('component:')) {
      source.lib_dirs = [path.dirname(resolved), ...(source.lib_dirs ?? []).filter(dir=>!inside(path.join(directory,'managed'),dir))];
    } else {
      source.exe = resolved;
    }
    if (source.vision && config.settings.vision !== 'off') {
      source.vision = {...source.vision};
      for (const key of ['exe','cpu_exe']) {
        if (source.vision[key]) source.vision[key] = program(source.vision[key]);
      }
    }
    const draftPacks = !isGlimmer(source) && config.settings.server?.drafting === 'dflash2'
      ? findDraftPacks(source,control,directory) : undefined;
    if (draftPacks) source.exe = resolved;
    const run = prepareConfig(source, config.settings, id, config.settings.context ?? 0, worker.device, draftPacks?.[0]);
    const resourceProfile = config.settings.server?.resource_profile;
    const qwen4 = source.nmsBinding?.family === 'qwen4-35b-a3b' && run.arch === 'qwen4exp_q4_lite';
    const nativeQwen4 = qwen4 && !run.args.some(arg => arg === '--native' || arg.startsWith('--native='));
    if (resourceProfile && (!serverFields.resource_profile.values.includes(resourceProfile) || !qwen4)) {
      throw Error('Ressourcen-Vorauswahlen sind für dieses Strata-Profil nicht verfügbar.');
    }
    if (config.settings.server?.automatic_context && !qwen4) {
      throw Error('Die automatische Kontextwahl ist für dieses Strata-Profil nicht verfügbar.');
    }
    const tokenizeHash = qualifiedTokenizeServers.get(controlVersion);
    const preflight = run.arch === 'qwen4exp_q4_lite' && !!tokenizeHash &&
      createHash('sha256').update(fs.readFileSync(server)).digest('hex') === tokenizeHash;
    return {control, components, python, server, run, draftPacks, resourceProfile, nativeQwen4, sourceFile,
      settings:config.settings, preflight, scopedReasoning:preflight && usesScopedReasoning(controlVersion)};
  }
  async function load(worker, id, launch, canceled) {
    if (active) throw Error('Ein NMS-Strata-Prozess läuft bereits.');
    const {control, components, python, server, run} = launch;
    const smi = path.join(process.env.SystemRoot ?? 'C:\\Windows','System32','nvidia-smi.exe');
    const cards = await promisify(execFile)(smi,['--query-gpu=index','--format=csv,noheader,nounits'],
      {windowsHide:true,timeout:5000});
    if (cards.stdout.trim() !== '0') throw Error('NMS kann die Strata-GPU auf einem System mit mehreren NVIDIA-Karten noch nicht eindeutig zuordnen.');
    const processes = await promisify(execFile)(smi,['-q','-x'],
      {windowsHide:true,timeout:5000});
    if (foreignComputeProcess(processes.stdout,worker.child?.pid)) {
      throw Error('Die NVIDIA-GPU ist von einer anderen Inferenz-Instanz belegt oder nicht prüfbar.');
    }
    const gpuLoad = await promisify(execFile)(smi,['--query-gpu=memory.free,utilization.gpu,memory.total','--format=csv,noheader,nounits'],
      {windowsHide:true,timeout:5000});
    const [free,utilization,vramMiB] = gpuLoad.stdout.trim().split(',').map(Number);
    if (!Number.isFinite(free) || !Number.isFinite(utilization) || free < 2048) {
      throw Error('Auf der ausgelasteten NVIDIA-GPU ist derzeit zu wenig freier Grafikspeicher für Strata.');
    }
    if (canceled()) throw Error('Strata-Start abgebrochen.');
    if (launch.settings.server?.automatic_context) {
      const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^STRATA_|^PYTHON/i.test(key)));
      Object.assign(env,{STRATA_COMPONENTS_DIR:components, STRATA_ENGINE_BACKEND:'cuda'});
      const script = path.join(path.dirname(directory),'strata-qwen4-memory.py');
      const {context, parallel, vision, options, server:profile, env:profileEnv} = launch.settings;
      const estimate = {context,parallel,vision,
        options:Object.fromEntries(['kv','ram-reserve-mib','vram-reserve-mib','vram-reserve'].map(key=>[key,options?.[key]])),
        env:{STRATA_RAM_KEEP_GIB:profileEnv?.STRATA_RAM_KEEP_GIB},
        server:Object.fromEntries(['resource_profile','drafting','loop','automatic_context'].map(key=>[key,profile[key]]))};
      try {
        const {stdout} = await promisify(execFile)(python,
          ['-s','-B',script,control,launch.sourceFile,JSON.stringify(estimate)],
          {env,cwd:directory,windowsHide:true,timeout:12000});
        const selectedContext = JSON.parse(stdout).context;
        if (!Number.isSafeInteger(selectedContext) || selectedContext < 512 || selectedContext > 1048576) throw Error();
        const contextKey = run.args.some(arg => arg === '--max-ctx' || arg.startsWith('--max-ctx=')) ? '--max-ctx' : '--max-context';
        const replace = /^--max-(?:ctx|context)(?:=|$)/;
        run.args = run.args.filter((arg,index) => !replace.test(arg)
          && !(index && /^--max-(?:ctx|context)$/.test(run.args[index-1]) && !arg.startsWith('--')));
        run.args.push(contextKey,String(selectedContext));
      } catch {
        throw Error('Strata konnte keine automatische Kontextgröße berechnen.');
      }
    }
    if (canceled()) throw Error('Strata-Start abgebrochen.');
    if (launch.resourceProfile) {
      if (!Number.isFinite(vramMiB) || vramMiB <= 0) throw Error('Der Grafikspeicher für das Ressourcenprofil konnte nicht ermittelt werden.');
      const ramMiB = os.totalmem()/1024**2;
      const overrides = launch.settings.options ?? {};
      if (launch.nativeQwen4) {
        run.args = resourceArgs(run.args,launch.resourceProfile,{
          ramMiB, vramMiB, vision:run.args.includes('--vision') && !run.args.some((arg,i) => arg === '--vision-device' && run.args[i+1] === 'cpu'), overrides,
        });
      } else if (run.env.STRATA_RAM_KEEP_GIB === undefined) {
        run.env.STRATA_RAM_KEEP_GIB = String(launch.resourceProfile === 'performance' ? 2 : Math.round(ramMiB * 0.2) / 1024);
      }
    }
    const state = path.join(directory, 'state');
    fs.mkdirSync(state, {recursive:true});
    const file = path.join(state, 'launch-' + randomBytes(12).toString('hex') + '.json');
    const port = await allocatePort();
    fs.writeFileSync(file, JSON.stringify(run), {flag:'wx'});
    const key = randomBytes(32).toString('hex');
    const env = Object.fromEntries(Object.entries(process.env).filter(([key]) => !/^STRATA_|^(?:PYTHONPATH|PYTHONHOME|CUDA_VISIBLE_DEVICES|HIP_VISIBLE_DEVICES|ROCR_VISIBLE_DEVICES)$/i.test(key)));
    Object.assign(env, {STRATA_API_KEY:key, STRATA_HOME:state, STRATA_STATE_DIR:state,
      STRATA_PROFILE_DIR:path.join(state,'profiles'), STRATA_RUNTIME_DIR:path.join(state,'runtime'),
      STRATA_INSTALL_DIR:directory, STRATA_SETTINGS_FILE:path.join(state,'settings.json'),
      STRATA_COMPONENTS_DIR:components, STRATA_DOCUMENTS_DIR:state});
    // Let Control bind its HTTP listener before loading either set of weights.
    // The explicit load below gives the model and Vision their own startup window.
    const entry = launch.preflight
      ? ['-B',path.join(root,'strata-token-preflight.py'),...(launch.scopedReasoning ? ['--scoped-reasoning'] : []),server]
      : [server];
    const child = spawn(python, ['-s',...entry,'--engine','strata','--config',file,'--host','127.0.0.1',
      '--port',String(port),'--offline','--strict-model','--lazy'], {cwd:control,env,windowsHide:true,stdio:'ignore'});
    const instance = {file, child, port, key, worker, id, state:'loading', qualifiedQwen4:launch.preflight, scopedReasoning:launch.scopedReasoning,
      reasoningIdentity:reasoningIdentity(worker,id)};
    active = instance;
    let failed = false;
    child.once('error', () => { failed = true; });
    child.once('exit', () => { if (active === instance) active = undefined; try { fs.rmSync(file,{force:true}); } catch {} });
    const upstream = {authorization:'Bearer ' + key};
    try {
      const deadline = Date.now() + 15000;
      let ready = false;
      while (!failed && child.exitCode === null && Date.now() < deadline && !canceled()) {
        if (child.pid && await ownsListener(instance)) {
          await request(port, '/v1/models', upstream);
          ready = true;
          break;
        }
        await delay(100);
      }
      if (!ready || canceled()) throw Error('Der NMS-Strata-Prozess meldet keine Betriebsbereitschaft.');
      const response = await request(port, '/v1/models', upstream);
      const alreadyLoaded = response.data?.some(row => row.id === id && row.status?.value === 'loaded');
      const result = alreadyLoaded ? {loaded:true} : await request(port, '/v1/load', upstream, {model:id}, 300000);
      if (result.loaded !== true || failed || active !== instance || canceled()) throw Error('Strata konnte das Modell nicht laden.');
      if (launch.preflight) {
        const probe = await request(port, '/tokenize', upstream,
          {model:id,messages:[{role:'user',content:'Token preflight'}]},4000).catch(() => null);
        instance.exactTokenPreflight = Number.isSafeInteger(probe?.count) && probe.count > 0 &&
          Array.isArray(probe.tokens) && probe.tokens.length === probe.count &&
          Number.isSafeInteger(probe.max_model_len) && probe.max_model_len > 0;
      }
      if (launch.draftPacks) {
        const metrics = await request(port, '/metrics', upstream);
        if (metrics.engine?.drafting !== 'dflash2') throw Error('Strata hat DFlash2 für dieses Modell nicht aktiviert.');
      }
      instance.state = 'loaded';
    } catch (error) {
      await stop();
      throw error;
    }
  }
  async function verifyReasoning(worker, id, canceled) {
    const instance = lookup(worker, id);
    if (!instance || instance.state !== 'loaded') return false;
    if (reasoningFor(worker,id)) return true;
    const options = [];
    const auth = {authorization:'Bearer ' + instance.key};
    const candidates = instance.scopedReasoning ? ['none','low','medium','high','xhigh']
      : instance.qualifiedQwen4 ? ['none','low','high','xhigh'] : ['none','high'];
    for (const effort of candidates) {
      if (canceled() || lookup(worker, id) !== instance) return false;
      try {
        const result = await request(instance.port, '/v1/chat/completions', auth, {
          model:id, reasoning_effort:effort, temperature:0, max_tokens:128,
          messages:[{role:'user',content:'Calculate (127 * 23) - (42 * 17). Give the number.'}],
        }, 12000);
        const message = result?.choices?.[0]?.message;
        const thinks = typeof message?.reasoning_content === 'string' && !!message.reasoning_content.trim();
        if (effort === 'none' ? !thinks && typeof message?.content === 'string' && !!message.content.trim() : thinks) options.push(effort);
      } catch { /* An unsupported or unobservable level remains unknown. */ }
    }
    if (canceled() || lookup(worker, id) !== instance || !options.includes('none') || options.length < 2 ||
        instance.reasoningIdentity !== reasoningIdentity(worker,id)) return false;
    instance.reasoning = {parameter:'reasoning_effort',options};
    reasoningStore.write(id,instance.reasoningIdentity,options);
    return true;
  }
  return {settingsFor, lookup, list, prepare, verifyLaunch, load, stop, verifyReasoning, reasoningFor};
}

module.exports = {createStrataRuntime, createReasoningStore, prepareConfig, bindModel, foreignComputeProcess, resourceArgs};
