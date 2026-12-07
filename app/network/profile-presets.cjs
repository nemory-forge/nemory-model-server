'use strict';
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const MiB = 1024 ** 2;
const contextStep = 512;
const contextTiers = [512, 1024, 2048, 4096, 8192, 16384, 32768, 65536, 131072, 262144];

function configure(profile, draft, tuningFields, globals) {
  const settings = new Map(profile);
  const assign = (key,value)=>{
    if (value != null) settings.set(key,String(value));
    else if (globals.has(key)) settings.set(key,globals.get(key));
    else settings.delete(key);
  };
  for (const [key, value] of [
    ['n-gpu-layers', draft.gpuLayers],
    ['fit-target', draft.fitTargetMib],
    ['cache-type-k', draft.cacheTypeK],
    ['cache-type-v', draft.cacheTypeV],
    ['flash-attn', draft.flashAttention],
    ['load-mode', draft.loadMode],
    ['mmproj', draft.projector],
  ]) {
    assign(key,value);
  }
  if (draft.tuning) for (const [name,{key}] of Object.entries(tuningFields)) {
    assign(key,draft.tuning[name]);
  }
  return settings;
}

function placementFits(value, context, {ramTotalMiB, ramReserveMiB, ramBudgetMiB, vramReserveMiB}) {
  return value && (value.estimatedContext == null || value.estimatedContext >= context) &&
    value.loadRamMiB <= ramTotalMiB - ramReserveMiB &&
    (ramBudgetMiB == null || value.ramMiB <= ramBudgetMiB) &&
    (value.devices ? value.devices.every(gpu=>gpu.shared || gpu.used<=Math.max(0,gpu.total-gpu.reserve))
      : value.sharedGpu || value.gpuMiB === 0 || value.gpuMiB <= (value.vramTotalMiB ?? 0) - vramReserveMiB);
}

async function profilePresets(profile, draft, measure, hardware, tuningFields = {}, globals = new Map()) {
  const settings = configure(profile, draft, tuningFields, globals);
  const automatic = draft.gpuLayers === 'auto' && settings.get('fit') !== 'off';
  const vramReserveMiB = draft.fitTargetMib ?? (settings.get('fit') === 'off' ? 0 : 1024);
  const limits = {...hardware, ramBudgetMiB:draft.ramBudgetMib, vramReserveMiB};
  const estimates = new Map();
  async function probe(context, q8, fixed) {
    const key = [context,q8,fixed].join(':');
    if (!estimates.has(key)) {
      const inputs = new Map(settings);
      inputs.set('ctx-size', String(context));
      inputs.set('fit-ctx', String(context));
      if (fixed && draft.gpuLayers === 'auto') inputs.set('n-gpu-layers','all');
      if (q8) {
        inputs.set('cache-type-k','q8_0');
        inputs.set('cache-type-v','q8_0');
        inputs.set('flash-attn','on');
      }
      estimates.set(key, await measure(inputs, fixed).catch(() => null));
    }
    return estimates.get(key);
  }

  // Read the model limit with a small allocation-free estimate first.
  const discovery = await probe(contextStep, false, true);
  if (!discovery) return {state:'unavailable', presets:[]};
  const maximumContext = Math.min(discovery.modelContext ?? 8192, contextTiers.at(-1));
  const ceiling = Math.floor(maximumContext / contextStep) * contextStep;
  const contexts = [ceiling, ...contextTiers.filter(context => context < ceiling).reverse()]
    .filter(context => context >= contextStep);

  async function estimateFit(context) {
    let q8 = context >= 32768 && !(draft.cacheTypeK === 'q8_0' && draft.cacheTypeV === 'q8_0');
    let value = await probe(context, q8, true);
    if (q8 && !value?.q8) {
      q8 = false;
      value = await probe(context, false, true);
    }
    // Keep an explicitly selected layer count. Use llama.cpp's real fitter
    // for an automatic profile that needs some of its weights in host RAM.
    let placement = draft.gpuLayers === '0' ? 'cpu' : 'gpu';
    if (!placementFits(value, context, limits) && automatic) {
      value = await probe(context, q8, false);
      if (q8 && !value?.q8) {
        q8 = false;
        value = await probe(context, false, false);
      }
      placement = 'automatic';
    }
    if (!placementFits(value, context, limits)) return null;
    if (value.sharedGpu) placement = 'shared';
    const needsRecheck = value.loadRamMiB > Math.max(0, hardware.ramFreeMiB - hardware.ramReserveMiB)
      || (value.devices ? value.devices.some(gpu=>!gpu.shared && gpu.used>Math.max(0,gpu.free-gpu.reserve))
        : !value.sharedGpu && value.gpuMiB > 0 && value.gpuMiB > Math.max(0, (value.vramFreeMiB ?? 0) - vramReserveMiB));
    return {
      context, q8, placement, needsRecheck,
      ramMiB:value.ramMiB, vramMiB:value.sharedGpu ? null : value.gpuMiB, devices:value.devices,
    };
  }

  let longest;
  for (const context of contexts) {
    longest = await estimateFit(context);
    if (longest) break;
  }
  if (!longest) return {state:'no_fit', presets:[]};

  // Aim for roughly a quarter of the maximum while keeping low-end profiles useful.
  const compactTarget = Math.min(16384, Math.max(2048, longest.context / 4));
  const smaller = contexts.filter(context => context < longest.context);
  let compact;
  for (const context of [...smaller.filter(context => context <= compactTarget),
                         ...smaller.filter(context => context > compactTarget).reverse()]) {
    compact = await estimateFit(context);
    if (compact) break;
  }
  if (!compact) return {state:'ready', presets:[{id:'compact', ...longest}]};

  // Prefer a usable intermediate context without additional CPU offload.
  // Fall back to the best measured intermediate if memory is currently busy.
  let balanced;
  let bestRank = Infinity;
  for (const context of smaller.filter(context => context > compact.context)) {
    const candidate = await estimateFit(context);
    if (!candidate) continue;
    const rank = Number(candidate.needsRecheck) * 2 + Number(candidate.placement === 'automatic');
    if (rank >= bestRank) continue;
    balanced = candidate;
    bestRank = rank;
    if (rank === 0) break;
  }
  const presets = [{id:'compact', ...compact}];
  if (balanced) presets.push({id:'balanced', ...balanced});
  presets.push({id:'long', ...longest});
  return {state:'ready', presets};
}

async function main(memory, {root,id,bin,device,draft,sharedSlots=[]}, tuningFields) {
  const preset = path.join(root,'config/models.ini');
  const profile = memory.readProfiles(preset).get(id.toLowerCase());
  const model = profile?.get('model');
  if (!model || !fs.statSync(path.resolve(root,model), {throwIfNoEntry:false})?.isFile()) {
    return {state:'model_missing', presets:[]};
  }
  if (!fs.statSync(path.join(bin,'llama-fit-params.exe'), {throwIfNoEntry:false})?.isFile()) {
    return {state:'runtime_missing', presets:[]};
  }
  profile.delete('tensor-split');
  if (sharedSlots.length>1 && draft.gpuSplit && Object.keys(draft.gpuSplit).length===sharedSlots.length &&
    sharedSlots.every(slot=>Number.isInteger(draft.gpuSplit[slot]) && draft.gpuSplit[slot]>=1 && draft.gpuSplit[slot]<=1000)) {
    profile.set('tensor-split',sharedSlots.map(slot=>draft.gpuSplit[slot]).join(','));
  }
  return profilePresets(profile,draft,
    (settings, fixed) => memory.estimatePresetPlacement(root,settings,{bin,device,fixed}), {
      ramFreeMiB:Math.floor(os.freemem()/MiB),
      ramTotalMiB:Math.floor(os.totalmem()/MiB),
      ramReserveMiB:memory.ramReserveMiB(root),
    }, tuningFields,memory.readProfiles(preset,{globalOnly:true}));
}

module.exports = {profilePresets, main};
