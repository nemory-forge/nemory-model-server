'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const {profilePresets} = require('./profile-presets.cjs');

const draft = {gpuLayers:'auto',fitTargetMib:768,ramBudgetMib:4096,cacheTypeK:null,cacheTypeV:null,
  flashAttention:null,loadMode:'mmap',projector:null};
const hardware = {ramTotalMiB:32768,ramFreeMiB:22000,ramReserveMiB:1536};
const profile = new Map([['model','example.gguf'],['ctx-size','64000'],['reasoning','auto']]);
const measured = {gpuMiB:7200,ramMiB:650,loadRamMiB:8106,sharedGpu:false,
  vramTotalMiB:16384,vramFreeMiB:15000,modelContext:65536,q8:false};

test('offers three measured configurations without changing the saved profile or its draft', async () => {
  const calls = [];
  const result = await profilePresets(profile,draft,async (settings,fixed) => {
    calls.push([Object.fromEntries(settings),fixed]);
    return {...measured,q8:settings.get('cache-type-v')==='q8_0'};
  },hardware);
  assert.equal(result.state,'ready');
  assert.deepEqual(result.presets.map(({id,context,q8})=>[id,context,q8]),
    [['compact',16384,false],['balanced',32768,true],['long',65536,true]]);
  assert.deepEqual(calls.map(([settings])=>settings['ctx-size']),['512','65536','16384','32768']);
  assert.ok(calls.every(([settings])=>settings['fit-target']==='768' && settings['load-mode']==='mmap'));
  assert.equal(profile.get('ctx-size'),'64000');
  assert.equal(draft.flashAttention,null);
});

test('keeps within the GGUF context including limits between the usual tiers', async () => {
  const result = await profilePresets(profile,draft,async () => ({...measured,modelContext:24576}),hardware);
  assert.deepEqual(result.presets.map(({context,q8})=>[context,q8]),
    [[4096,false],[16384,false],[24576,false]]);
});

test('selects different tiers for the same model with different VRAM and RAM', async () => {
  const measure = vramTotalMiB => async settings => {
    const estimatedContext = Number(settings.get('ctx-size'));
    const gpuMiB = 8192 + estimatedContext / 8;
    return {...measured, modelContext:262144, estimatedContext, gpuMiB,
      loadRamMiB:gpuMiB + 1500, vramTotalMiB, vramFreeMiB:vramTotalMiB, q8:true};
  };
  const fixedDraft = {...draft,gpuLayers:'99'};
  const compactGpu = await profilePresets(profile,fixedDraft,measure(16384),hardware);
  const largeGpu = await profilePresets(profile,fixedDraft,measure(49152),{...hardware,ramFreeMiB:30000});
  const largeRam = await profilePresets(profile,fixedDraft,measure(49152),{...hardware,ramTotalMiB:65536,ramFreeMiB:60000});
  const lowRam = await profilePresets(profile,fixedDraft,measure(49152),{...hardware,ramTotalMiB:16384,ramFreeMiB:14000});
  assert.deepEqual(compactGpu.presets.map(({context})=>context),[8192,16384,32768]);
  assert.deepEqual(largeGpu.presets.map(({context})=>context),[16384,65536,131072]);
  assert.deepEqual(largeRam.presets.map(({context})=>context),[16384,131072,262144]);
  assert.deepEqual(lowRam.presets.map(({context})=>context),[8192,16384,32768]);
});

test('uses extra RAM for offload and respects each model limit on the same hardware', async () => {
  const estimate = async (settings, fixed) => {
    const estimatedContext = Number(settings.get('ctx-size'));
    const loadRamMiB = 6000 + estimatedContext / 4;
    return {...measured,modelContext:settings.get('model') === 'short.gguf' ? 98304 : 262144,
      estimatedContext,gpuMiB:fixed?22000:4096,ramMiB:loadRamMiB-4096,loadRamMiB,q8:true};
  };
  const unboundedRam = {...draft,ramBudgetMib:null};
  const ram64 = {...hardware,ramTotalMiB:65536,ramFreeMiB:60000};
  const ram128 = {...hardware,ramTotalMiB:131072,ramFreeMiB:120000};
  const medium = await profilePresets(profile,unboundedRam,estimate,ram64);
  const large = await profilePresets(profile,unboundedRam,estimate,ram128);
  const short = await profilePresets(new Map([['model','short.gguf']]),unboundedRam,estimate,ram128);
  const limited = await profilePresets(profile,{...draft,ramBudgetMib:20000},estimate,ram128);
  assert.deepEqual([medium,large,short,limited].map(({presets})=>presets.at(-1)?.context),
    [131072,262144,98304,65536]);
  assert.equal(large.presets.at(-1)?.placement,'automatic');
});

test('prefers a balanced placement that fits now without extra CPU offload', async () => {
  const estimate = async (settings, fixed) => {
    const estimatedContext = Number(settings.get('ctx-size'));
    const wide = estimatedContext >= 65536;
    const gpuMiB = wide && fixed ? 20000 : 10000;
    return {...measured,modelContext:262144,estimatedContext,gpuMiB,ramMiB:fixed?900:4000,
      loadRamMiB:gpuMiB + (fixed?1000:4500),q8:true};
  };
  const {presets} = await profilePresets(profile,draft,estimate,hardware);
  assert.deepEqual(presets.map(({id,context,placement})=>[id,context,placement]),[
    ['compact',16384,'gpu'],['balanced',32768,'gpu'],['long',262144,'automatic'],
  ]);
});

test('rejects a downscaled fit and falls back when Q8 was not measured', async () => {
  const result = await profilePresets(profile,draft,async settings => ({
    ...measured,modelContext:131072,estimatedContext:Math.min(Number(settings.get('ctx-size')),65536),
  }),hardware);
  assert.deepEqual(result.presets.map(({context,q8})=>[context,q8]),
    [[16384,false],[32768,false],[65536,false]]);
});

test('fits a smaller GPU through RAM and honours a manual RAM budget', async () => {
  const smallGpu = async (_settings, fixed) => fixed ? {...measured,vramTotalMiB:4096,vramFreeMiB:4096} :
    {...measured,gpuMiB:2048,ramMiB:3000,loadRamMiB:5304,vramTotalMiB:4096,vramFreeMiB:4096};
  const result = await profilePresets(profile,draft,smallGpu,{...hardware,ramFreeMiB:5900});
  assert.ok(result.presets.every(preset=>preset.placement==='automatic' && preset.needsRecheck));
  assert.equal(result.presets.length,3);
  assert.equal((await profilePresets(profile,{...draft,ramBudgetMib:2048},smallGpu,hardware)).state,'no_fit');
});

test('keeps a fixed layer count and accounts for unified memory once', async () => {
  const smallUma = async (settings,fixed) => {
    assert.equal(settings.get('n-gpu-layers'),'20');
    assert.equal(fixed,true);
    return {...measured,sharedGpu:true,gpuMiB:2400,ramMiB:3500,loadRamMiB:3756,
      vramTotalMiB:512,vramFreeMiB:128,modelContext:8192};
  };
  const result = await profilePresets(profile,{...draft,gpuLayers:'20'},smallUma,hardware);
  assert.equal(result.state,'ready');
  assert.deepEqual(result.presets.map(({context})=>context),[2048,4096,8192]);
  assert.ok(result.presets.every(preset=>preset.placement==='shared' && preset.vramMiB===null &&
    preset.ramMiB===3500 && !preset.needsRecheck));
});

test('an unavailable estimator offers no guessed profiles', async () => {
  const result = await profilePresets(profile,draft,async () => { throw new Error('incomplete estimate'); },hardware);
  assert.deepEqual(result,{state:'unavailable',presets:[]});
});

test('keeps CPU-only profiles on the CPU', async () => {
  const result = await profilePresets(profile,{...draft,gpuLayers:'0'},async (settings,fixed) => {
    assert.equal(settings.get('n-gpu-layers'),'0');
    assert.equal(fixed,true);
    return {...measured,gpuMiB:0,vramTotalMiB:undefined,vramFreeMiB:undefined,modelContext:8192};
  },hardware);
  assert.deepEqual(result.presets.map(({context})=>context),[2048,4096,8192]);
  assert.ok(result.presets.every(preset=>preset.placement==='cpu' && preset.vramMiB===0));
});
