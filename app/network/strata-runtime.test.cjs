'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const {createReasoningStore, prepareConfig, bindModel, foreignComputeProcess, resourceArgs} = require('./strata-runtime.cjs');
const {multiGpuHandler} = require('./gateway.cjs');
const {jsonRequest, splitPresets} = require('./gpu-runtime.cjs');

test('WDDM desktop graphics do not block Strata and independent compute still does', () => {
  const app=(pid,type,name)=>'<process_info><pid>'+pid+'</pid><type>'+type+'</type><process_name>'+name+'</process_name></process_info>';
  const report=(...entries)=>'<processes>'+entries.join('')+'</processes>';
  assert.equal(foreignComputeProcess(report(app(10,'C+G','explorer.exe'),app(11,'C','llama-server.exe')),11),false);
  assert.equal(foreignComputeProcess(report(app(12,'C','another-engine.exe')),11),true);
  assert.equal(foreignComputeProcess(report(app(13,'C+G','strata-q4-lite.exe')),11),true);
  assert.equal(foreignComputeProcess('<processes />',11),false);
  assert.throws(()=>foreignComputeProcess('<unavailable />',11),/nicht geprüft/);
});

test('Strata overrides preserve prepared model arguments and NMS owns access', () => {
  const original = {
    backend:'cuda', api_key:'external', before_load:'external command',
    args:['--pack','a pack','--kv=fp16','--max-context','8192'],
    user_args:['--prefill','256'], gpu:[3], vision:{gpu:true},
    env:{STRATA_EXAMPLE:'based',STRATA_API_KEY:'external',CUDA_VISIBLE_DEVICES:'3'},
  };
  const config = prepareConfig(original, {
    env:{STRATA_EXAMPLE:'edited'}, options:{kv:'int8',spec:'2'}, parallel:2, vision:'off',
  }, 'test-profile', 4096, 'CUDA0');
  assert.deepEqual(config.args,['--pack','a pack','--prefill','256','--kv','int8','--spec','2','--max-context','4096']);
  assert.deepEqual(config.env,{STRATA_EXAMPLE:'edited'});
  assert.deepEqual(config.gpu,[0]);
  assert.equal(config.parallel,2);
  assert.equal(config.model_name,'test-profile');
  assert.equal(config.api_key,undefined);
  assert.equal(config.before_load,undefined);
  assert.equal(config.vision,undefined);
  assert.equal(original.api_key,'external');
  assert.throws(() => prepareConfig(original,{options:{port:'8080'}},'x',0,'CUDA0'),/Strata-Engine-Option/);
});

test('a Strata profile cannot autoload through llama.cpp', () => {
  const preset='[regular]\nload-on-startup = true\n[strata]\n# nms-strata = {}\nload-on-startup = true\n';
  assert.match(splitPresets(preset,1).parts[0], /\[regular\]\nload-on-startup = true[\s\S]+\[strata\]\n# nms-strata = \{\}\n+load-on-startup = false/);
});

test('native setup keeps its own context flag and cannot redirect model assets using an override', () => {
  const source = {backend:'cuda',args:['--model','model.strata','--max-ctx','8192']};
  assert.deepEqual(prepareConfig(source, {}, 'native', 4096, 'CUDA0').args,
    ['--model','model.strata','--max-ctx','4096']);
  assert.throws(()=>prepareConfig(source,{options:{model:'another.strata'}},'native',0,'CUDA0'),/Strata-Engine-Option/);
});

test('Qwen4 profile overrides disable Loop and apply a configured reasoning level', () => {
  const source={backend:'cuda',arch:'qwen4exp_q4_lite',qwen4_loop:'adapter.safetensors',loop_direct_t1:true,
    args:['--model','model.strata','--loop-adapter','adapter.safetensors','--loop-passes','2'],
    effort:'high',thinking:'on',ui_thinking_written:'on'};
  const config=prepareConfig(source,{server:{loop:false,effort:'off'}},'qwen4',0,'CUDA0');
  assert.deepEqual(config.args,['--model','model.strata']);
  assert.equal(config.qwen4_loop,undefined);
  assert.equal(config.effort,'off');
  assert.equal(config.thinking,'off');
  assert.equal(source.qwen4_loop,'adapter.safetensors');
});

test('switches speculative decoding without combining DFlash2, MTP and Loop', () => {
  const source = {
    backend:'cuda', arch:'qwen4exp_q4_lite', qwen4_mtp:'layer.strata', qwen4_mtp_mode:'off',
    qwen4_loop:'adapter.safetensors', mtp:false, drafting:'off',
    args:['--model','weights.strata','--spec','2','--mtp','layer.strata','--loop-adapter','adapter.safetensors'],
  };
  const pack = {file:'draft.pack',vocab:'draft_vocab.bin',tap:'block-input',window:5,confidence:0.5};
  const dflash = prepareConfig(source,{server:{drafting:'dflash2',mtp:false}},'drafted',0,'CUDA0',pack);
  assert.equal(dflash.drafting,'manual');
  assert.equal(dflash.mtp,undefined);
  assert.equal(dflash.parallel,1);
  assert.equal(dflash.qwen4_loop,undefined);
  assert.deepEqual(dflash.args,['--model','weights.strata','--draft','dflash2','--draft-model','draft.pack',
    '--draft-fallback','none','--draft-tap','block-input','--mtp-draft-vocab','draft_vocab.bin','--spec','5','--draft-conf','0.5']);
  assert.throws(()=>prepareConfig(source,{server:{drafting:'dflash2'},parallel:2},'drafted',0,'CUDA0',pack),/eine Anfrage/);
  assert.throws(()=>prepareConfig(source,{server:{drafting:'dflash2'}},'drafted',0,'CUDA0'),/Draft-Paket/);
  const mtp = prepareConfig(source,{server:{drafting:'mtp'}},'drafted',0,'CUDA0');
  assert.equal(mtp.qwen4_mtp_mode,'on');
  assert.equal(mtp.mtp,undefined);
  assert.equal(prepareConfig(source,{server:{drafting:'off'}},'drafted',0,'CUDA0').mtp,false);
  assert.equal(source.qwen4_mtp_mode,'off');
});

test('resource presets change launch reserves while preserving manual values', () => {
  const hardware={ramMiB:32768,vramMiB:16384,vision:false,overrides:{}};
  assert.deepEqual(resourceArgs([], 'work', hardware),['--ram-reserve-mib','6554','--vram-reserve','1536']);
  assert.deepEqual(resourceArgs([], 'performance', {...hardware,vision:true}),
    ['--ram-reserve-mib','2048','--vram-reserve','2048']);
  const manual=['--ram-reserve-mib','8192','--vram-reserve','2048'];
  assert.deepEqual(resourceArgs(manual,'performance',{...hardware,overrides:{'ram-reserve-mib':'8192','vram-reserve-mib':'2048'}}),manual);
});

test('switches Vision for native Strata and Qwen4 GGUF and keeps their flags distinct', () => {
  const native={backend:'cuda',arch:'qwen4exp_q4_lite',args:['--model','model.strata','--vision','vision.strata','--vision-device','gpu']};
  assert.deepEqual(prepareConfig(native,{vision:'cpu'},'native',0,'CUDA0').args,
    ['--model','model.strata','--vision','vision.strata','--vision-device','cpu']);
  const gguf={backend:'cuda',arch:'qwen4exp_q4_lite',args:['--native','model.gguf','--vision'],
    vision:{exe:'strata-vision',mmproj:'mmproj.gguf',gpu:false}};
  const draft={file:'draft.pack',vocab:'draft_vocab.bin',tap:'block-input',window:5,confidence:0.5};
  const launch=prepareConfig(gguf,{vision:'gpu',options:{'ram-reserve-mib':'10240',spec:'6','draft-conf':'0.35'},
    server:{automatic_context:true,drafting:'dflash2'}},'gguf',0,'CUDA0',draft);
  assert.equal(launch.vision.gpu,true);
  assert.equal(launch.env.STRATA_RAM_KEEP_GIB,'10');
  assert.equal(launch.args.includes('--ram-reserve-mib'),false);
  assert.deepEqual(launch.args.slice(-4),['--spec','6','--draft-conf','0.35']);
  assert.equal(launch.automatic_context,undefined);
  assert.equal(gguf.vision.gpu,false);
});

test('Muse Glimmer keeps its own context, concurrency and accessory arguments', () => {
  const source = {backend:'cuda',arch:'muse-glimmer',glimmer_mmproj:'X:/m/vision.gguf',
    glimmer_draft:'X:/m/draft.gguf',args:['--model','X:/m/main.gguf','--ctx','4096','--parallel','1',
      '--mmproj','X:/m/vision.gguf','--vision-mode','auto','--draft','X:/m/draft.gguf']};
  const options = {options:{},env:{},parallel:2,vision:'cpu',server:{drafting:'dflash2'}};
  const enabled = prepareConfig(source,options,'glimmer',8192,'CUDA0');
  assert.deepEqual(enabled.args,['--model','X:/m/main.gguf','--mmproj','X:/m/vision.gguf','--draft','X:/m/draft.gguf',
    '--ctx','8192','--parallel','2','--vision-mode','cpu']);
  const disabled = prepareConfig(source,{...options,vision:'off',server:{drafting:'off'}},'glimmer',8192,'CUDA0');
  assert.deepEqual(disabled.args,['--model','X:/m/main.gguf','--ctx','8192','--parallel','2']);
  assert.equal(disabled.ui_vision_enabled,false);
  assert.throws(()=>prepareConfig(source,{...options,options:{mmproj:'X:/other.gguf'}},'glimmer',8192,'CUDA0'),
    /über das NMS-Profil verwaltet/);
});

test('binds a prepared configuration to the exact selected model and detects changed files', t => {
  const fixture = fs.mkdtempSync(path.join(os.tmpdir(),'nms-strata-binding-'));
  t.after(()=>fs.rmSync(fixture,{recursive:true,force:true}));
  const directory=path.join(fixture,'strata'), models=path.join(fixture,'models'), prepared=path.join(directory,'prepared','model');
  fs.mkdirSync(prepared,{recursive:true});
  fs.mkdirSync(models);
  const model=path.join(models,'model.strata'), wrong=path.join(models,'other.strata');
  fs.writeFileSync(model,'fake-header');
  fs.writeFileSync(wrong,'fake-header');
  const config={args:['--model',model],nmsBinding:{model,modelRoot:models,preparedRoot:prepared,files:[{path:model,size:11}]}};
  assert.doesNotThrow(()=>bindModel(directory,config,model));
  assert.throws(()=>bindModel(directory,config,wrong),/gehört nicht/);
  fs.appendFileSync(model,'partial data');
  assert.throws(()=>bindModel(directory,config,model),/geändert/);
});

test('Strata proof survives a new runtime and invalidates on model, template or Control changes', t => {
  const directory=fs.mkdtempSync(path.join(os.tmpdir(),'nms-strata-reasoning-'));
  t.after(()=>fs.rmSync(directory,{recursive:true,force:true}));
  const model=path.join(directory,'model.gguf');
  const engine=path.join(directory,'strata.exe');
  const manifest=path.join(directory,'nms-strata-active.json');
  const configFile=path.join(directory,'profiles','model.json');
  const control=path.join(directory,'managed','version-1-0000000000000000','control');
  fs.mkdirSync(path.dirname(configFile),{recursive:true});
  fs.mkdirSync(path.join(control,'serve'),{recursive:true});
  fs.writeFileSync(model,'model');
  fs.writeFileSync(engine,'engine');
  fs.writeFileSync(configFile,JSON.stringify({exe:engine,args:['--native',model]}));
  const version=controlVersion=>fs.writeFileSync(manifest,JSON.stringify({
    generation:'version-1-0000000000000000',controlVersion,qwen4Entry:'strata.exe',engineEntry:'strata-engine.exe',
  }));
  version('0.1.89');
  for (const file of ['server.py','frontend.py','responses.py','chat_template.jinja']) {
    fs.writeFileSync(path.join(control,'serve',file),'test');
  }
  const worker={device:'CUDA0',backend:'cuda'};
  const config={profile:new Map([['model',model]]),settings:{runConfig:configFile}};
  let store=createReasoningStore(directory);
  const fingerprint=store.identity(worker,config);
  assert.match(fingerprint,/^[a-f0-9]{64}$/);
  store.write('orca',fingerprint,['none','high']);
  store=createReasoningStore(directory);
  assert.deepEqual(store.read('orca',store.identity(worker,config)),{parameter:'reasoning_effort',options:['none','high']});
  assert.equal(store.read('other-profile',fingerprint),undefined);
  fs.appendFileSync(model,'new weights');
  assert.equal(store.read('orca',store.identity(worker,config)),undefined);
  store.write('orca',store.identity(worker,config),['none','high']);
  fs.appendFileSync(path.join(control,'serve','chat_template.jinja'),'new template');
  assert.equal(store.read('orca',store.identity(worker,config)),undefined);
  store.write('orca',store.identity(worker,config),['none','high']);
  version('0.1.90');
  assert.equal(store.read('orca',store.identity(worker,config)),undefined);
});

test('gateway switches between simulated runtimes and keeps the Strata credential private', async t => {
  const listen = async server => {
    await new Promise(resolve => server.listen(0,'127.0.0.1',resolve));
    t.after(() => new Promise(resolve => server.close(resolve)));
    return server.address().port;
  };
  let llama = 'loaded', active = false;
  const llamaCalls = [];
  const worker = {slot:1,build:'b13805'};
  const json = (res, body) => res.writeHead(200,{'content-type':'application/json'}).end(JSON.stringify(body));
  worker.port = await listen(http.createServer((req,res) => {
    llamaCalls.push(req.url);
    if (req.url === '/v1/models') return json(res,{data:[{id:'regular',status:{value:llama}},{id:'study',status:{value:'unloaded'}}]});
    if (req.url.startsWith('/slots')) return json(res,[{id:0,is_processing:false}]);
    if (req.url === '/models/unload') llama = 'unloaded';
    if (req.url === '/tokenize') llama = 'loaded';
    return json(res,{success:true});
  }));
  let seen, seenResponses, finishSlow, context = 262144;
  const counts = [];
  const port = await listen(http.createServer(async (req,res) => {
    if (req.url.startsWith('/slots')) return json(res,[{id:0,is_processing:false,n_ctx:context}]);
    if (req.url === '/metrics') {
      assert.equal(req.headers.authorization,'Bearer internal-key');
      return json(res,{
        engine:{vram_experts:3153,host_experts:7087,vram:{per_device:{'0':{mapped_mib:4096,free_mib:2048}}}},
        live:{state:'generating',prompt_tokens:30,generated:12,tok_s:7.5,prefill_tok_s_mean:25},
        requests:[{file_mb:6,output:'private content'}],
      });
    }
    let body = '';
    for await (const chunk of req) body += chunk;
    const payload = JSON.parse(body);
    const route = new URL(req.url,'http://localhost').pathname;
    seen = {key:req.headers.authorization,model:payload.model};
    if (route === '/tokenize') {
      counts.push({key:req.headers.authorization,payload});
      const count = payload.reasoning_effort === 'none' ? 200 : 235;
      return json(res,{count,tokens:Array(count).fill(42),max_model_len:262144});
    }
    if (route === '/v1/messages/count_tokens') return json(res,{input_tokens:7});
    if (route === '/v1/responses') {
      seenResponses=payload;
      return res.writeHead(200,{'content-type':'text/event-stream'}).end(
        'event: response.completed\ndata: {"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":7,"output_tokens":2}}}\n\n');
    }
    if (route === '/v1/messages') {
      return res.writeHead(200,{'content-type':'text/event-stream'}).end(
        'event: message_stop\ndata: {"type":"message_stop"}\n\n');
    }
    if (payload.messages?.[0]?.content === 'slow request' && payload.stream) {
      res.writeHead(200,{'content-type':'text/event-stream'}).write('data: {"choices":[{"delta":{"content":"streamed"}}]}\n\n');
      finishSlow = () => res.end('data: [DONE]\n\n');
      return;
    }
    if (payload.stream) {
      return res.writeHead(200,{'content-type':'text/event-stream'}).end(
        'data: {"choices":[{"delta":{"content":"streamed"}}]}\n\ndata: [DONE]\n\n');
    }
    return json(res,{choices:[{message:{content:'simulated answer'}}]});
  }));
  const instance = {port,key:'internal-key',id:'study'};
  let reasoningProof;
  const strata = {
    settingsFor:(_,id) => id === 'study' ? {} : null,
    lookup:(_,id) => active && (!id || id === 'study') ? instance : null,
    reasoningFor:(_,id) => id === 'study' ? reasoningProof : undefined,
    list:(_,models) => ({data:models.data.map(row=>row.id === 'study' ?
      {...row,nmsRuntime:'strata',status:{value:active?'loaded':'unloaded'}} : row)}),
    prepare:() => ({}),
    load:async () => {assert.equal(llama,'unloaded');active=true;},
    stop:async () => {active=false;},
  };
  const auth = {authorization:'Bearer public-key','content-type':'application/json'};
  const guard = await multiGpuHandler([worker],{
    keys:()=>['public-key'],headers:()=>auth,strata,info:{},
    fetchJson:jsonRequest,emit:()=>{},check:async()=>undefined,
  });
  const gateway = await listen(http.createServer(guard));
  const activity = await listen(http.createServer(guard.modelActivity));
  const post = (route,body) => fetch('http://127.0.0.1:'+gateway+route,{method:'POST',headers:auth,body:JSON.stringify(body)});
  const loaded = await post('/v1/profiles/study/load',{verifyReasoning:true});
  assert.equal(loaded.status,200);
  assert.deepEqual((await loaded.json()).reasoningVerification,{state:'complete',outcome:'unsupported',verified:false});
  const get = route => fetch('http://127.0.0.1:'+gateway+route,{headers:auth});
  const rawMetrics = await get('/metrics?model=study&autoload=false');
  assert.equal(rawMetrics.status,404);
  assert.doesNotMatch(await rawMetrics.text(),/private content/);
  const {data} = await (await get('/v1/models')).json();
  const capabilities = data.find(model => model.id === 'study').nmsOperations;
  assert.equal(data.find(model => model.id === 'study').nmsStrataPlacement,undefined);
  assert.equal(capabilities.responses,true);
  assert.equal(capabilities.exactTokenPreflight,false);
  assert.equal((await (await get('/v1/profiles/study/load-status')).json()).state,'loaded');
  const chat = await post('/v1/chat/completions',{model:'study',messages:[{role:'user',content:'test'}]});
  assert.equal(chat.status,200);
  assert.equal((await chat.json()).choices[0].message.content,'simulated answer');
  assert.deepEqual(seen,{key:'Bearer internal-key',model:'study'});
  const stream = await post('/v1/chat/completions',{model:'study',messages:[{role:'user',content:'test'}],stream:true});
  assert.equal(stream.status,200);
  assert.match(await stream.text(), /data:.*streamed[\s\S]*data: \[DONE\]/);
  const grouped={model:'study',input:'test',stream:true,tools:[
    {type:'namespace',name:'fixture_group',tools:[{type:'function',name:'read_fixture'}]},
  ]};
  const responses = await post('/responses',grouped);
  assert.equal(responses.status,200);
  assert.match(await responses.text(), /event: response.completed/);
  assert.deepEqual(seenResponses,grouped);
  const messages = await post('/v1/messages',{model:'study',messages:[{role:'user',content:'test'}],max_tokens:16,stream:true});
  assert.equal(messages.status,200);
  assert.match(await messages.text(), /event: message_stop/);
  assert.deepEqual(await (await post('/v1/messages/count_tokens',{model:'study',messages:[{role:'user',content:'test'}]})).json(),{input_tokens:7});
  const anthropic = key => fetch('http://127.0.0.1:'+gateway+'/v1/messages/count_tokens',{
    method:'POST',headers:{'x-api-key':key,'content-type':'application/json'},
    body:JSON.stringify({model:'study',messages:[{role:'user',content:'test'}]}),
  });
  assert.equal((await anthropic('wrong')).status,401);
  assert.equal((await anthropic('public-key')).status,200);
  const slow = await post('/v1/chat/completions',{model:'study',messages:[{role:'user',content:'slow request'}],stream:true});
  try {
    let rate;
    for (let attempt=0; attempt<30 && !rate; attempt++) {
      const sample=await fetch('http://127.0.0.1:'+activity,{headers:{'x-nms-activity-rates':'1'}});
      rate=(await sample.json()).rates[0];
      if (!rate) await new Promise(resolve=>setTimeout(resolve,30));
    }
    assert.ok(Number.isFinite(rate?.sampledAt));
    const {sampledAt, ...metrics} = rate;
    assert.deepEqual(metrics,{gpuSlot:1,phase:'decode',tokensPerSecond:7.5,lastPromptTokensPerSecond:25,inputTokens:30,outputTokens:12});
  } finally {
    finishSlow();
    await slow.text();
  }
  assert.equal((await post('/v1/embeddings',{model:'study',input:'test'})).status,501);
  const unsupported = await post('/v1/profiles/study/token-preflight',{messages:[{role:'user',content:'test'}]});
  assert.equal(unsupported.status,501);
  assert.equal(llamaCalls.includes('/tokenize'),false);

  strata.verifyReasoning = async () => {
    instance.reasoning = {parameter:'reasoning_effort',options:['none','high']};
    reasoningProof=instance.reasoning;
    return true;
  };
  const checked = await post('/v1/profiles/study/load',{verifyReasoning:true});
  assert.deepEqual((await checked.json()).reasoningVerification,{state:'complete',verified:true});
  const checkedModel = await (await get('/v1/models/study')).json();
  assert.deepEqual(checkedModel.capabilities.reasoning,{...instance.reasoning,responsesEfforts:['none','high']});
  assert.equal(checkedModel.nmsReasoningSource,'runtime_probe');
  for (const effort of ['none','high']) {
    const body={model:'study',input:'fixture',reasoning:{effort,summary:'auto'},stream:true};
    const reply=await post('/v1/responses',body);
    assert.equal(reply.status,200);
    assert.match(await reply.text(),/event: response.completed/);
    assert.deepEqual(seenResponses,body);
  }
  const unsupportedEffort=await post('/v1/responses',{model:'study',input:'fixture',reasoning:{effort:'low'}});
  assert.equal(unsupportedEffort.status,400);
  assert.equal((await unsupportedEffort.json()).error.code,'unsupported_reasoning_effort');
  assert.equal(checkedModel.nmsOperations.reasoningVerification,true);

  instance.exactTokenPreflight = true;
  const preflight = '/v1/profiles/study/token-preflight';
  const model = await (await get('/v1/models/study')).json();
  assert.equal(model.nmsOperations.exactTokenPreflight,true);
  const replay = {
    model:'study',
    messages:[
      {role:'user',content:'Read the fixture.'},
      {role:'assistant',content:null,tool_calls:[{id:'call_1',type:'function',function:{name:'read_fixture',arguments:'{}'}}]},
      {role:'tool',tool_call_id:'call_1',content:'42'},
    ],
    tools:[{type:'function',function:{name:'read_fixture',parameters:{type:'object',properties:{}}}}],
  };
  for (const [reasoning_effort,inputTokens] of [['none',200],['high',235]]) {
    const body = {...replay,reasoning_effort};
    const reply = await post(preflight,body);
    assert.equal(reply.status,200);
    assert.deepEqual(await reply.json(),{model:'study',inputTokens,activeContextTokens:262144,availableOutputTokens:262144-inputTokens});
    assert.deepEqual(counts.at(-1),{key:'Bearer internal-key',payload:body});
  }
  const wrongKey = await fetch('http://127.0.0.1:'+gateway+preflight,{
    method:'POST',headers:{...auth,authorization:'Bearer wrong'},body:JSON.stringify(replay),
  });
  assert.equal(wrongKey.status,401);
  assert.equal((await post('/tokenize',replay)).status,501);
  assert.ok((await post('/v1/tokenize',replay)).status >= 400);
  assert.equal((await post(preflight,{...replay,add_generation_prompt:false})).status,400);
  assert.equal(counts.length,2);
  context = 131072;
  const staleContext = await post(preflight,replay);
  assert.equal(staleContext.status,502);
  assert.equal((await staleContext.json()).error.code,'token_preflight_failed');
  const regular = await post('/v1/profiles/regular/load',{});
  assert.equal(regular.status,200,await regular.text());
  assert.equal(llama,'loaded');
  assert.equal(active,false);
  const unloaded = await post(preflight,replay);
  assert.equal(unloaded.status,409);
  assert.equal((await unloaded.json()).error.code,'model_not_loaded');
  const unloadedModel=await (await get('/v1/models/study')).json();
  assert.equal(unloadedModel.nmsOperations.exactTokenPreflight,false);
  assert.deepEqual(unloadedModel.capabilities?.reasoning.responsesEfforts,['none','high']);
  reasoningProof=undefined;
  assert.equal((await (await get('/v1/models/study')).json()).capabilities?.reasoning,undefined);
  const withoutProof=await post('/v1/responses',{model:'study',input:'fixture',reasoning:{effort:'high'},stream:true});
  assert.equal(withoutProof.status,400);
  assert.equal((await withoutProof.json()).error.code,'unsupported_reasoning_effort');
  assert.equal(active,false);
  assert.equal(llama,'loaded');
  assert.ok(llamaCalls.includes('/models/unload'));
  assert.ok(llamaCalls.includes('/tokenize'));
});
