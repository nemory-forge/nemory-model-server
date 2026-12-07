
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const http = require('node:http');
const {profilesWithBudgets, parseHostEstimate, parseVulkanSharedEstimate, parseLoadedMemory, checkBudget, MemoryAdmissionError} = require('./model-memory.cjs');
const {withMemoryAdmission, multiGpuHandler} = require('./gateway.cjs');
const {applyStartup} = require('./model-startup.cjs');
const preset = '[*]\nparallel=1\nctx-size=8192\n[Limited]\n# nms-ram-budget-mib = 500\nn-gpu-layers=0\n[free]\nctx-size=4096\n';
const report = size => ' |   - Host      |    ' + size + ' = 100 + 50 + 12 |\n';
const success = 'common_fit_params: successfully fit params to free device memory';

test('reports model allocations by GPU and host and keeps lazy file data separate', () => {
  const devices=[{device:'Vulkan0',slot:1},{device:'Vulkan1',slot:4}];
  const lines=[
    "[50111] I srv    load_model: loading model 'test.gguf'",
    '[50111] I load_tensors: loading model tensors (load_mode = mmap)',
    '[50111] I load_tensors: Vulkan0 model buffer size = 8000.00 MiB',
    "[50112] I srv    load_model: loading model 'test.gguf'",
    '[50112] I common_memory_breakdown_print: Host 10000 = 5000 + 3000 + 2000',
    '[50112] I add: tensor per_layer_token_embd.weight (size = 1024 MiB) lazy read enabled',
    '[50112] I load_tensors: loading model tensors (load_mode = mmap)',
    '[50112] I load_tensors: Vulkan0 model buffer size = 800.00 MiB',
    '[50112] I load_tensors: Vulkan1 model buffer size = 400.00 MiB',
    '[50112] I load_tensors: CPU_Mapped model buffer size = 1100.00 MiB',
    '[50112] I load_tensors: CPU_REPACK model buffer size = 2.50 MiB',
    '[50112] I llama_context: constructing llama_context',
    '[50112] I llama_kv_cache: Vulkan1 KV buffer size = 100.00 MiB',
    '[50112] I llama_memory_recurrent: CPU RS buffer size = 10.00 MiB',
    '[50112] I llama_context: CPU output buffer size = 2.00 MiB',
    '[50112] I sched_reserve: Vulkan_Host compute buffer size = 10.00 MiB',
    '[50112] I sched_reserve: Vulkan_Host compute buffer size = 20.00 MiB',
    '[50112] I srv    load_model: prompt cache is enabled, size limit: 8192 MiB',
  ];
  assert.deepEqual(parseLoadedMemory(lines.join('\n'),50112,devices),{
    gpus:[{gpuSlot:1,weightsMiB:800,contextMiB:0,computeMiB:0},
          {gpuSlot:4,weightsMiB:400,contextMiB:100,computeMiB:0}],
    host:{weightsMiB:2.5,contextMiB:10,computeMiB:22},mapped:true,partial:false,
    lazyFileMiB:1024,mappedMiB:1100,promptCacheLimitMiB:8192,
  });
  assert.equal(parseLoadedMemory(lines.join('\n'),50113,devices),null);
  assert.equal(parseLoadedMemory(lines.join('\n'),50112,devices.slice(0,1)).partial,true);
});

test('recognizes profile limits and the last host estimate from the fitter', async () => {
  const rules = profilesWithBudgets(preset);
  assert.equal(rules.size,1);
  assert.equal(rules.get('limited').get('ctx-size'),'8192');
  assert.equal(rules.get('limited').get('n-gpu-layers'),'0');
  assert.equal(parseHostEstimate(report(8000)+report(430)+success),430);
  assert.throws(()=>parseHostEstimate(report(500)),{code:'memory_estimate_unavailable'});
  assert.equal(await checkBudget('unused',rules.get('limited'),async()=>500,()=>600),500);
  await assert.rejects(checkBudget('unused',rules.get('limited'),async()=>501,()=>900),{code:'ram_budget_exceeded'});
  await assert.rejects(checkBudget('unused',rules.get('limited'),async()=>475,()=>436),{code:'insufficient_available_ram'});
});

test('checks an authenticated cold API load, preserves streaming and skips a loaded model', async () => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(),'nms-memory-gateway-'));
  const configDir=path.join(root,'config');
  const config=path.join(configDir,'models.ini');
  await fs.mkdir(configDir);
  await fs.writeFile(config,preset);
  let mode='unloaded',checks=0,forwards=0;
  const handler=withMemoryAdmission((req,res,buffered)=>{
    forwards++;
    assert.equal(req.headers.authorization,'Bearer second');
    assert.deepEqual(JSON.parse(buffered),{model:'alias',stream:true});
    res.setHeader('content-type','text/event-stream');
    res.end('data: [DONE]\n\n');
  },{
    root,keys:()=>['first','second'],
    models:async auth=>{
      assert.equal(auth.authorization,'Bearer second');
      return [{id:'Limited',aliases:['alias'],status:{value:mode}},{id:'free',status:{value:'unloaded'}}];
    },
    check:async(_root,profile)=>{
      checks++;
      assert.equal(profile.get('# nms-ram-budget-mib'),'500');
      throw new MemoryAdmissionError('ram_budget_exceeded','budget exceeded');
    },
  });
  const server=http.createServer(handler);
  try {
    await new Promise(r=>server.listen(0,'127.0.0.1',r));
    const url='http://127.0.0.1:'+server.address().port+'/v1/chat/completions';
    const post=()=>fetch(url,{method:'POST',headers:{authorization:'Bearer second','content-type':'application/json'},
      body:JSON.stringify({model:'alias',stream:true})});
    const blocked=await post();
    assert.equal(blocked.status,503);
    assert.equal((await blocked.json()).error.code,'ram_budget_exceeded');
    assert.equal(checks,1);
    assert.equal(forwards,0);
    mode='loaded';
    const allowed=await post();
    assert.equal(allowed.status,200);
    assert.equal(await allowed.text(),'data: [DONE]\n\n');
    assert.equal(checks,1);
    assert.equal(forwards,1);
  } finally {
    if(server.listening) await new Promise(r=>server.close(r));
    await fs.unlink(config);
    await fs.rmdir(configDir);
    await fs.rmdir(root);
  }
});

test('charges unified Vulkan allocations to host RAM and keeps discrete VRAM separate', async () => {
  const text = 'ggml_vulkan: 0 = Radeon RX 7600 | uma: 0 |\n' +
    'ggml_vulkan: 1 = Radeon Graphics | uma: 1 |\n' +
    ' | - Vulkan1 (Radeon Graphics) | 8192 = 5000 + (2700 = 2500 + 64 + 136) + 492 |\n';
  assert.equal(parseVulkanSharedEstimate(text,'Vulkan0'),0);
  assert.equal(parseVulkanSharedEstimate(text,'Vulkan1'),2700);
  assert.equal(parseVulkanSharedEstimate(text,'CUDA0'),0);
  assert.throws(()=>parseVulkanSharedEstimate('','Vulkan1'),{code:'memory_estimate_unavailable'});
  const noBudget = new Map([['model','model.gguf']]);
  assert.equal(await checkBudget('fixture',noBudget,async()=>2700,()=>5500,true),2700);
  await assert.rejects(checkBudget('fixture',noBudget,async()=>2700,()=>3800,true),{code:'insufficient_shared_ram'});
  const staged = async () => ({host:340,load:2818});
  await assert.rejects(checkBudget('fixture',noBudget,staged,()=>4000,true),error=>{
    assert.equal(error.code,'insufficient_shared_ram');
    assert.equal(error.details.hostMiB,340);
    assert.equal(error.details.loadingAllowanceMiB,2478);
    return true;
  });
  assert.equal(await checkBudget('fixture',noBudget,staged,()=>5000,true),2818);
});

test('rejects a split that exceeds one GPU even if the group and host have space', async () => {
  const profile = new Map([['model','fixture.gguf']]);
  const devices = [
    {device:'Vulkan0',used:3000,free:4000,reserve:1024,shared:false},
    {device:'Vulkan1',used:2000,free:16000,reserve:1024,shared:false},
    {device:'Vulkan2',used:1000,free:512,reserve:0,shared:true},
  ];
  const estimate = async () => ({host:1400,load:6400,devices});
  await assert.rejects(checkBudget('fixture',profile,estimate,()=>16000,true),error=>{
    assert.equal(error.code,'insufficient_device_vram');
    assert.equal(error.details.device,'Vulkan0');
    assert.equal(error.details.shortageMiB,24);
    return true;
  });
  devices[0].free=5000;
  assert.equal(await checkBudget('fixture',profile,estimate,()=>16000,true),6400);
});

for (const [devices, consumedRam, secondFits] of [
  [['CUDA0','Vulkan1'],3000,false],
  [['CUDA0','CUDA1'],900,true],
  [['Vulkan0','Vulkan1'],900,true],
]) {
  test('serializes shared RAM admission for '+devices.join(' and '),async()=>{
    const states = new Map([[1,'unloaded'],[2,'unloaded']]);
    const workers = devices.map((device,index)=>({slot:index+1,port:index+1,device}));
    let free = 6600;
    let beginLoad, finishLoad;
    const started = new Promise(resolve=>{beginLoad=resolve});
    const release = new Promise(resolve=>{finishLoad=resolve});
    const estimates=[], forwarded=[];
    const mount = await multiGpuHandler(workers,{
      keys:()=>[],headers:()=>({}),info:{},sharedProfiles:worker=>new Map([['model-'+worker.slot,new Map([['model','fixture']])]]),
      freeRam:()=>free,log:()=>{},
      estimate:async(_root,_profile,{device,shared})=>{
        assert.equal(shared,true);
        estimates.push(device);
        return device===devices[0] ? {host:consumedRam,load:3000} : {host:1100,load:3500};
      },
      fetchJson:async(slot,endpoint,_headers,body)=>{
        if(endpoint==='/v1/models') return {data:[{id:'model-'+slot,status:{value:states.get(slot)}}]};
        assert.equal(endpoint,'/tokenize');
        assert.equal(body.model,'model-'+slot);
        states.set(slot,'loading');
        if(slot===1){beginLoad();await release;free-=consumedRam;}
        states.set(slot,'loaded');
        return {tokens:[]};
      },
      proxy:slot=>(req,res)=>{forwarded.push([slot,req.url]);res.end('response');},
    });
    const server=http.createServer(mount);
    try {
      await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
      const send=(model,endpoint)=>fetch('http://127.0.0.1:'+server.address().port+endpoint,{
        method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({model})});
      const first=send('model-1','/v1/profiles/model-1/load');
      await started;
      const second=send('model-2','/v1/chat/completions');
      await new Promise(resolve=>setTimeout(resolve,40));
      assert.deepEqual(estimates,[devices[0]]);
      assert.equal(states.get(2),'unloaded');
      finishLoad();
      assert.deepEqual(await (await first).json(),{success:true});
      const response=await second;
      if (secondFits) {
        assert.equal(response.status,200);
        assert.equal(await response.text(),'response');
      } else {
        assert.equal(response.status,503);
        assert.equal((await response.json()).error.code,'insufficient_shared_ram');
        assert.equal(states.get(2),'unloaded');
        assert.deepEqual(forwarded,[]);
        free=6200;
        const retry=await send('model-2','/v1/chat/completions');
        assert.equal(await retry.text(),'response');
      }
      assert.equal(states.get(2),'loaded');
      assert.deepEqual(forwarded,[[2,'/v1/chat/completions?autoload=false']]);
    } finally {
      finishLoad();
      server.closeAllConnections();
      await new Promise(resolve=>server.close(resolve));
    }
  });
}

test('protects active chats and measures RAM after the same-worker model has unloaded', async () => {
  const workers = [{slot:1,port:1,device:'CUDA0'}, {slot:2,port:2,device:'Vulkan1'}];
  const states = {old:'loaded', target:'unloaded', large:'unloaded', other:'loaded'};
  const estimates = {old:4000, target:10507, large:12620};
  const transitions = [];
  const profile = id => new Map([['model',id]]);
  let free = 11413;
  let backendBusy = false;
  let finishChat;
  const holdChat = new Promise(resolve => { finishChat = resolve; });
  const mount = await multiGpuHandler(workers, {
    keys:()=>[], headers:()=>({}), info:{}, log:()=>{},
    sharedProfiles:()=>new Map(Object.keys(estimates).map(id=>[id,profile(id)])),
    freeRam:()=>free,
    estimate:async (_root, settings) => {
      const id = settings.get('model');
      transitions.push(['estimate',id,free]);
      assert.ok(Object.entries(states).filter(([name])=>name!=='other').every(([,status])=>status==='unloaded'));
      return {host:450,load:estimates[id]};
    },
    fetchJson:async (slot, endpoint, _headers, body) => {
      if (endpoint === '/v1/models') return {data:Object.entries(states)
        .filter(([id]) => slot === 2 ? id === 'other' : id !== 'other')
        .map(([id,value]) => ({id,status:{value}}))};
      assert.equal(slot,1);
      if (endpoint.startsWith('/slots?')) return [{is_processing:backendBusy}];
      if (endpoint === '/models/unload') {
        transitions.push(['unload',body.model]);
        states[body.model] = 'unloading';
        setTimeout(() => { states[body.model]='unloaded'; free=12200; }, 20);
        return {success:true};
      }
      assert.equal(endpoint,'/tokenize');
      transitions.push(['load',body.model]);
      states[body.model] = 'loaded';
      free = 11413;
      return {tokens:[]};
    },
    proxy:slot=>async (req,res,bytes)=>{
      const {model} = JSON.parse(bytes);
      assert.equal(states[model],'loaded');
      assert.equal(new URL(req.url,'http://localhost').searchParams.get('autoload'),'false');
      assert.equal(slot,model === 'other' ? 2 : 1);
      res.write('data: '+JSON.stringify({model})+'\n\n');
      if (model === 'old') await holdChat;
      res.end('data: [DONE]\n\n');
    },
  });
  const server = http.createServer(mount);
  await new Promise(resolve => server.listen(0,'127.0.0.1',resolve));
  const base = 'http://127.0.0.1:'+server.address().port;
  const send = (endpoint,model) => fetch(base+endpoint,{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({model})});
  const chat = model => send('/v1/chat/completions',model);
  const load = model => send(`/v1/profiles/${model}/load`,model);
  const snapshot = async () => (await (await fetch(base+'/v1/models')).json()).data.map(v=>[v.id,v.nmsGpuSlot,v.status.value]);
  try {
    assert.deepEqual(await snapshot(),[['old',1,'loaded'],['target',1,'unloaded'],['large',1,'unloaded'],['other',2,'loaded']]);
    const running = await chat('old');
    assert.equal((await (await load('target')).json()).error.code,'model_switch_busy');
    assert.equal((await (await chat('target')).json()).error.code,'model_switch_busy');
    assert.match(await (await chat('other')).text(),/\[DONE\]/);
    assert.deepEqual(transitions,[]);
    finishChat();
    assert.match(await running.text(),/\[DONE\]/);
    backendBusy = true;
    assert.equal((await (await load('target')).json()).error.code,'model_switch_busy');
    assert.deepEqual(transitions,[]);
    backendBusy = false;
    assert.deepEqual(await (await load('target')).json(),{success:true});
    assert.deepEqual(await snapshot(),[['old',1,'unloaded'],['target',1,'loaded'],['large',1,'unloaded'],['other',2,'loaded']]);
    assert.deepEqual(await (await load('old')).json(),{success:true});
    assert.match(await (await chat('target')).text(),/"model":"target"[\s\S]*\[DONE\]/);
    assert.deepEqual(await snapshot(),[['old',1,'unloaded'],['target',1,'loaded'],['large',1,'unloaded'],['other',2,'loaded']]);
    const rejected = await load('large');
    assert.equal(rejected.status,503);
    assert.deepEqual((await rejected.json()).error.details,
      {requiredMiB:12620,freeMiB:12200,reserveMiB:1536,availableMiB:10664,shortageMiB:1956,hostMiB:450,loadingAllowanceMiB:12170});
    assert.deepEqual(transitions,[
      ['unload','old'],['estimate','target',12200],['load','target'],
      ['unload','target'],['estimate','old',12200],['load','old'],
      ['unload','old'],['estimate','target',12200],['load','target'],
      ['unload','target'],['estimate','large',12200],
    ]);
    assert.deepEqual(await snapshot(),[['old',1,'unloaded'],['target',1,'unloaded'],['large',1,'unloaded'],['other',2,'loaded']]);
  } finally {
    finishChat();
    server.closeAllConnections();
    await new Promise(resolve=>server.close(resolve));
  }
});

test('keeps the configured startup profile for retry after a missing estimate', async () => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(),'nms-memory-startup-'));
  const config=path.join(root,'config');
  await fs.mkdir(config);
  const ini=path.join(config,'models.ini'),settings=path.join(config,'model-lifecycle.json'),last=path.join(config,'last-model.json');
  try {
    await fs.writeFile(ini,'[model]\nmodel=D:/unavailable/model.gguf\nload-on-startup=true\n# nms-ram-budget-mib=500\n');
    await fs.writeFile(settings,JSON.stringify({loadLastModel:true,idleMinutes:15}));
    const result=await applyStartup(ini,settings,last);
    assert.equal(result.selected,null);
    assert.equal(result.idleSeconds,900);
    assert.match(await fs.readFile(ini,'utf8'),/load-on-startup=false/);
    assert.equal(JSON.parse(await fs.readFile(last,'utf8')).model,'model');
  } finally {
    for (const file of await fs.readdir(config)) await fs.unlink(path.join(config,file));
    await fs.rmdir(config);
    await fs.rmdir(root);
  }
});
