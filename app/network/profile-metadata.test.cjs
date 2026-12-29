'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');
const {multiGpuHandler} = require('./gateway.cjs');
const {parseProfiles} = require('./model-memory.cjs');
const {createProfileMetadata,fingerprint,modelDisplayFields,reasoningFingerprint,migrateReasoningProof,upgradeReasoningProofs} = require('./profile-metadata.cjs');
const {createProfileManagement} = require('./profile-management.cjs');
const {verifyIdleReasoning} = require('./check-profile-capabilities.cjs');

const id = 'fixture-llm';
const build = 'b12894';
const boolReasoning = {parameter:'chat_template_kwargs.enable_thinking',options:[false,true],default:true};
const writeJson = (file,value) => fs.writeFileSync(file,JSON.stringify(value));
function syntheticGguf(file,template) {
  const num = (size,n) => {
    const bytes = Buffer.alloc(size);
    if (size === 8) bytes.writeBigUInt64LE(BigInt(n));
    else bytes.writeUInt32LE(n);
    return bytes;
  };
  const string = value => Buffer.concat([num(8,Buffer.byteLength(value)),Buffer.from(value)]);
  fs.writeFileSync(file,Buffer.concat([Buffer.from('GGUF'),num(4,3),num(8,0),num(8,template?4:3),
    string('general.name'),num(4,8),string('Test Model 9B'),
    string('tokenizer.fixture'),num(4,9),num(4,0),num(8,300*1024),Buffer.alloc(300*1024),
    string('general.file_type'),num(4,4),num(4,15),
    ...(template?[string('tokenizer.chat_template'),num(4,8),string(template)]:[])]));
}

function fixture() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(),'nms-model-catalog-'));
  const config = path.join(root,'config');
  fs.mkdirSync(config);
  const modelFile = path.join(root,'model.gguf');
  const source = modelFile+'.nms-info.json';
  const presetPath = path.join(config,'models-gpu-1.ini');
  const assertions = path.join(config,'model-api-metadata.json');
  syntheticGguf(modelFile);
  const revision = '1'.repeat(40);
  writeJson(source,{pipeline:'text-generation',manifest:{file:'model.gguf',size:fs.statSync(modelFile).size,sha256:'2'.repeat(64),revision}});
  const ini = 'version = 1\n[*]\nctx-size = 8192\n['+id+']\nmodel = model.gguf\nn-predict = 2048\n';
  fs.writeFileSync(presetPath,ini);
  const settings = parseProfiles(ini).get(id);
  const backend = 'cuda';
  const record = {fingerprint:fingerprint(root,settings,build,backend),
    capabilities:{streaming:true,toolCalls:true,reasoning:boolReasoning,private:'never-pass-through'},
    modalities:{input:['text'],output:['text']},private:'never-pass-through'};
  const write = value => writeJson(assertions,{schemaVersion:1,profiles:{[id]:value}});
  write(record);
  const cleanup = () => {
    for (const file of [assertions,presetPath,source,modelFile]) fs.unlinkSync(file);
    fs.rmdirSync(config);
    fs.rmdirSync(root);
  };
  return {root,worker:{slot:1,build,backend,presetPath},write,record,modelFile,revision,cleanup};
}

test('reads configured limits, GGUF, revision and confirmed metadata; drops stale or unknown facts',()=>{
  const f = fixture();
  try {
    const metadata = createProfileMetadata(f.root);
    const model = {id,context_length:131072,status:{value:'unloaded'}};
    assert.deepEqual(metadata(f.worker,model),{
      displayName:'Test Model 9B',type:'llm',revision:f.revision,quantization:'Q4_K_M',
      limits:{contextTokens:8192,maxOutputTokens:2048},modalities:{input:['text'],output:['text']},
      contextOptions:{configuredTokens:8192,presets:[0,4096,8192,16384,32768,65536,131072,262144,524288,1048576],custom:{minimumTokens:512,maximumTokens:1048576}},
      generationDefaults:{max_tokens:2048},
      capabilities:{streaming:true,toolCalls:true,reasoning:boolReasoning},
      nmsReasoningSource:'runtime_probe',
    });
    f.write({...f.record,capabilities:{streaming:false,toolCalls:'unknown',reasoning:{...boolReasoning,default:'true'}}});
    assert.deepEqual(metadata(f.worker,model).capabilities,{streaming:false});
    f.write({...f.record,capabilities:{reasoning:false,jsonSchema:false}});
    assert.deepEqual(metadata(f.worker,model).capabilities,{reasoning:false,jsonSchema:false});
    const fixed = {mode:'fixed',streamField:'choices[].delta.reasoning_content'};
    f.write({...f.record,capabilities:{reasoning:fixed}});
    assert.deepEqual(metadata(f.worker,model).capabilities.reasoning,fixed);
    f.write({...f.record,capabilities:{reasoning:{...fixed,streamField:'private.field'}}});
    assert.deepEqual(metadata(f.worker,model).capabilities.reasoning,{mode:'fixed'});
    const effort = {parameter:'reasoning_effort',options:['low','medium','high'],default:'medium'};
    f.write({...f.record,capabilities:{reasoning:effort}});
    assert.deepEqual(metadata(f.worker,model).capabilities.reasoning,effort);
    assert.equal(metadata({...f.worker,build:'b13000'},model).capabilities,undefined);
    assert.equal(metadata({...f.worker,backend:'vulkan'},model).capabilities,undefined);
    fs.appendFileSync(f.worker.presetPath,'n-predict = -1\n');
    assert.equal(metadata(f.worker,model).capabilities,undefined);
    assert.deepEqual(metadata(f.worker,model).limits,{contextTokens:8192});
    const settings = parseProfiles(fs.readFileSync(f.worker.presetPath,'utf8')).get(id);
    f.write({...f.record,fingerprint:fingerprint(f.root,settings,build,'cuda')});
    fs.appendFileSync(f.modelFile,Buffer.from([0]));
    assert.equal(metadata(f.worker,model).capabilities,undefined);
    assert.equal(metadata(f.worker,model).revision,undefined);
  } finally { f.cleanup(); }
});

test('does not publish unverified Reasoning from an embedded chat template',()=>{
  const f=fixture();
  try {
    const yesNo=`{%- set enable_thinking = enable_thinking | default(false) -%}
{%- if enable_thinking -%}{{- '<|think|>' -}}{%- endif -%}`;
    const metadata=createProfileMetadata(f.root);
    const model={id,status:{value:'unloaded'}};
    fs.appendFileSync(f.worker.presetPath,'jinja = true\n');
    syntheticGguf(f.modelFile,yesNo);
    assert.equal(metadata(f.worker,model).capabilities,undefined);
    assert.equal(metadata(f.worker,model).nmsReasoningSource,undefined);
    const options=`{%- set effort = reasoning_effort|default('xhigh') %}
{%- if effort not in ('xhigh', 'medium', 'low') %}{{ raise_exception('bad value') }}{% endif %}<think>`;
    syntheticGguf(f.modelFile,options);
    assert.equal(metadata(f.worker,model).capabilities,undefined);
    fs.appendFileSync(f.worker.presetPath,'chat-template-kwargs = {"enable_thinking":false}\n');
    assert.equal(metadata(f.worker,model).capabilities,undefined);
    fs.appendFileSync(f.worker.presetPath,'jinja = false\n');
    assert.equal(metadata(f.worker,model).nmsReasoningSource,undefined);
  } finally { f.cleanup(); }
});

test('publishes only tested levels, fixed or explicit lack of support and retains them unloaded',async()=>{
  const f=fixture();
  let state='unloaded',busy=false,mode='toggle';
  const plainProperties={chat_template_caps:{supports_reasoning_effort:false,supports_preserve_reasoning:false},
    default_generation_settings:{params:{reasoning_format:'none'}},chat_template:'ordinary'};
  const chats=[];
  const server=http.createServer(async(req,res)=>{
    const url=new URL(req.url,'http://127.0.0.1');
    let reply;
    if (url.pathname==='/v1/models') reply={data:[{id,status:{value:state}}]};
    else {
      assert.equal(url.searchParams.get('autoload'),'false');
      if (url.pathname==='/slots') reply=[{is_processing:busy}];
      else if (url.pathname==='/props') reply=mode==='toggle'
        ? {chat_template_caps:{},chat_template:'{% if enable_thinking %}…{% endif %}'}
        : mode==='plain' || mode==='truncated' ? plainProperties
          : {chat_template_caps:mode==='unsupported'?{supports_reasoning:false}:{},chat_template:'ordinary'};
      else {
        let body=''; for await (const chunk of req) body+=chunk;
        const request=JSON.parse(body), thinking=request.chat_template_kwargs?.enable_thinking ?? false;
        if (url.pathname==='/apply-template') reply={prompt:mode==='toggle'?String(thinking):'standard'};
        else if (url.pathname==='/v1/chat/completions') {
          chats.push(request);
          const delta=thinking||mode==='fixed'?{reasoning_content:'thinking'}:{content:'answer'};
          return res.end('data: '+JSON.stringify({choices:[{delta,finish_reason:mode==='truncated'?'length':'stop'}]})+'\n\ndata: [DONE]\n\n');
        }
      }
    }
    res.end(JSON.stringify(reply));
  });
  try {
    await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
    const worker={...f.worker,root:f.root,port:server.address().port};
    const run=()=>verifyIdleReasoning(worker,id,{},new AbortController().signal);
    f.write({...f.record,capabilities:{streaming:true}});
    assert.equal(await run(),'unloaded');
    state='loaded'; busy=true;
    assert.equal(await run(),'waiting');
    assert.equal(chats.length,0);
    busy=false;
    assert.equal(await run(),'verified');
    assert.equal(chats.length,2);
    assert(chats.every(chat=>chat.cache_prompt===false));
    state='unloaded';
    const row=createProfileMetadata(f.root)(worker,{id,status:{value:state}});
    assert.equal(row.nmsReasoningSource,'runtime_probe');
    assert.deepEqual(row.capabilities.reasoning,{...boolReasoning,default:false,streamField:'choices[].delta.reasoning_content'});
    assert.equal(row.capabilities.streaming,true);
    for (const [variant,expected] of [['fixed',{mode:'fixed',streamField:'choices[].delta.reasoning_content'}],['unsupported',false],['plain',false],['truncated',undefined],['inconclusive',undefined]]) {
      state='loaded';mode=variant;
      f.write({...f.record,capabilities:{streaming:true}});
      const before=chats.length;
      assert.equal(await run(),expected===undefined?'inconclusive':'verified');
      assert.equal(chats.length-before,variant==='unsupported'?0:1);
      state='unloaded';
      const after=createProfileMetadata(f.root)(worker,{id,status:{value:state}});
      assert.deepEqual(after.capabilities?.reasoning,expected);
      assert.equal(after.nmsReasoningSource,expected===undefined?undefined:'runtime_probe');
    }
  } finally {
    await new Promise(resolve=>server.close(resolve));
    f.cleanup();
  }
});

test('a requested Reasoning check waits, shares its result across parallel loads and reuses a saved proof',async()=>{
  const f=fixture();
  const loadedModel={id,status:{value:'unloaded'}};
  const incumbent={id:'incumbent',status:{value:'loaded'}};
  let acknowledge, release, verified=0, loads=0, waitForWorker=true;
  let finishChat, unloads=0;
  const checked=new Promise(resolve=>{acknowledge=resolve;});
  const pending=new Promise(resolve=>{release=resolve;});
  let handler,server;
  try {
    const yesNo=`{%- set enable_thinking = enable_thinking | default(false) -%}
{%- if enable_thinking -%}{{- '<|think|>' -}}{%- endif -%}`;
    syntheticGguf(f.modelFile,yesNo);
    fs.appendFileSync(f.worker.presetPath,'jinja = true\n');
    f.write({...f.record,capabilities:{streaming:true}});
    const settings=parseProfiles(fs.readFileSync(f.worker.presetPath,'utf8')).get(id);
    handler=await multiGpuHandler([{...f.worker,root:f.root}],{
      keys:()=>[],headers:()=>({}),info:{},emit:()=>{},contextConfiguration:{},check:async()=>undefined,
      profileMetadata:createProfileMetadata(f.root),
      reasoningVerificationTimeoutMs:1200,
      verifyReasoning:async(worker,profile,_headers,signal)=>{
        assert.equal(worker.slot,1);assert.equal(profile,id);assert.equal(signal.aborted,false);
        if (waitForWorker) return 'waiting';
        verified++;acknowledge();await pending;
        assert.equal(signal.aborted,false,'a duplicate load call must not abort the running check');
        f.write({fingerprint:fingerprint(f.root,settings,worker.build,worker.backend),
          reasoningFingerprint:reasoningFingerprint(f.root,settings),capabilities:{reasoning:boolReasoning}});
        return 'verified';
      },
      proxy:()=> (req,res)=>{
        if (req.method==='GET') return res.end('{}');
        res.write('started');
        finishChat=()=>res.end('finished');
      },
      fetchJson:async(_,endpoint)=>{
        if (endpoint.startsWith('/slots?')) return [{is_processing:false}];
        if (endpoint==='/models/unload') {unloads++;incumbent.status.value='unloaded';return {};}
        if (endpoint==='/tokenize') {loads++;loadedModel.status.value='loaded';return {tokens:[]};}
        assert.equal(endpoint,'/v1/models');return {data:[loadedModel,incumbent]};
      },
    });
    server=http.createServer(handler);
    await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
    const origin=`http://127.0.0.1:${server.address().port}`;
    const profile=`/v1/profiles/${id}`;
    const post=body=>fetch(origin+profile+'/load',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(body)});
    const get=path=>fetch(origin+path).then(response=>response.json());
    const detail='/v1/models/'+id;
    assert.equal((await get('/v1/models')).data[0].capabilities?.reasoning,undefined);
    assert.equal((await get(detail)).nmsReasoningSource,undefined);
    assert.equal(loadedModel.status.value,'unloaded');assert.equal(verified,0);
    const active=await fetch(origin+'/v1/chat/completions',{method:'POST',headers:{'content-type':'application/json'},
      body:JSON.stringify({messages:[{role:'user',content:'Fixture without an explicit model'}]})});
    const busy=await post({verifyReasoning:true});
    assert.equal(busy.status,503);
    assert.equal((await busy.json()).error.code,'model_switch_busy');
    assert.equal(incumbent.status.value,'loaded');assert.equal(unloads,0);
    finishChat();await active.text();
    const ordinary=await post({});assert.deepEqual(await ordinary.json(),{success:true});
    assert.equal(loadedModel.status.value,'loaded');assert.equal(verified,0);assert.equal(unloads,1);
    assert.equal((await get(profile+'/load-status')).reasoningVerification,undefined);
    const invalid=await post({verifyReasoning:'yes'});assert.equal(invalid.status,400);
    const first=await post({verifyReasoning:true});const requestId=first.headers.get('x-request-id');
    assert.deepEqual(await first.json(),{success:true,reasoningVerification:{state:'waiting',request_id:requestId}});
    await require('node:timers/promises').setTimeout(220);
    assert.equal((await get(profile+'/load-status')).reasoningVerification.state,'waiting');
    waitForWorker=false;
    await Promise.race([checked, require('node:timers/promises').setTimeout(2500,null,{ref:false}).then(()=>assert.fail('probe not invoked'))]);
    const second=await post({verifyReasoning:true});
    assert.notEqual(second.headers.get('x-request-id'),requestId);
    assert.deepEqual(await second.json(),{success:true,reasoningVerification:{state:'checking',request_id:requestId}});
    const checks=await Promise.all(['/props','/slots'].map(path=>fetch(origin+path+'?model='+id+'&autoload=false',{signal:AbortSignal.timeout(600)})));
    assert(checks.every(response=>response.status===200));
    assert.equal((await get(profile+'/load-status')).reasoningVerification.state,'checking');
    release();
    let status;
    for(let i=0;i<20;i++) {
      status=(await get(profile+'/load-status')).reasoningVerification;
      if(status.state!=='checking')break;
      await require('node:timers/promises').setTimeout(20);
    }
    assert.deepEqual(status,{state:'complete',request_id:requestId,reused:false});
    assert.equal((await get(detail)).nmsReasoningSource,'runtime_probe');
    const responsesReasoning={...boolReasoning,responsesEfforts:['none','high']};
    assert.deepEqual((await get(detail)).capabilities.reasoning,responsesReasoning);
    assert.deepEqual((await (await post({verifyReasoning:true})).json()).reasoningVerification,{state:'complete',reused:true});
    assert.equal(loads,1);assert.equal(verified,1);
    loadedModel.status.value='unloaded';
    assert.deepEqual((await get('/v1/models')).data[0].capabilities.reasoning,responsesReasoning);
    assert.deepEqual(createProfileMetadata(f.root)(f.worker,{id}).capabilities.reasoning,boolReasoning);

    fs.appendFileSync(f.modelFile,Buffer.from([0]));
    assert.equal((await get(detail)).capabilities?.reasoning,undefined);
    waitForWorker=true;
    const retry=await post({verifyReasoning:true});const retryId=retry.headers.get('x-request-id');
    assert.equal((await retry.json()).reasoningVerification.state,'waiting');
    for(let i=0;i<32;i++) {
      status=(await get(profile+'/load-status')).reasoningVerification;
      if(status.state==='failed')break;
      await require('node:timers/promises').setTimeout(50);
    }
    assert.equal(status.state,'failed');
    assert.equal(status.error.code,'reasoning_verification_timeout');
    assert.equal(status.error.request_id,retryId);
    assert.equal(loadedModel.status.value,'loaded');
  } finally {
    finishChat?.();
    release();
    handler?.stopReasoningChecks();
    if(server) await new Promise(resolve=>server.close(resolve));
    f.cleanup();
  }
});

test('list and detail routes return confirmed reasoning without loading or contacting model props',async()=>{
  const f = fixture();
  const calls = [];
  const original = {id,object:'model',owned_by:'llamacpp',status:{value:'unloaded',extra:true}};
  let server;
  try {
    const handler = await multiGpuHandler([f.worker],{
      keys:()=>['fixture-key'],headers:()=>({}),info:{name:'Nemory Model Server'},
      profileMetadata:createProfileMetadata(f.root),emit:()=>{},
      fetchJson:async(_port,route,_headers,body)=>{
        calls.push({route,body});
        assert.equal(route,'/v1/models');
        assert.equal(body,undefined);
        return {object:'list',data:[original]};
      },
      promptCache:{configuredProfiles:()=>new Set([id])},
    });
    server = http.createServer(handler);
    await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
    const base = 'http://127.0.0.1:'+server.address().port;
    assert.equal((await fetch(base+'/v1/models')).status,401);
    const headers = {authorization:'Bearer fixture-key'};
    for (const route of ['/v1/models',`/v1/models/${id}`,'/v1/models']) {
      const response = await fetch(base+route,{headers});
      assert.equal(response.status,200);
      const json = await response.json();
      const model = json.data?.[0] ?? json;
      assert.deepEqual(model.status,{value:'unloaded'});
      assert.equal(model.id,id);
      assert.equal(model.nmsGpuSlot,1);
      assert.equal(model.nmsPromptCacheEnabled,true);
      assert.deepEqual(model.capabilities.reasoning,{...boolReasoning,responsesEfforts:['none','high']});
    }
    assert.equal(calls.length,4);
  } finally {
    if (server) await new Promise(resolve=>server.close(resolve));
    f.cleanup();
  }
});

test('preserves verified Reasoning across backend, CUDA/Vulkan and context changes',()=>{
  const f=fixture();
  const template=path.join(f.root,'template.jinja');
  try {
    fs.writeFileSync(template,'{{ messages }}');
    fs.appendFileSync(f.worker.presetPath,'chat-template-file = template.jinja\n');
    const settings=parseProfiles(fs.readFileSync(f.worker.presetPath,'utf8')).get(id);
    const proof=fingerprint(f.root,settings,build,'cuda');
    const stable=reasoningFingerprint(f.root,settings);
    f.write({...f.record,fingerprint:proof,reasoningFingerprint:stable});
    const metadata=createProfileMetadata(f.root);
    const model={id,status:{value:'unloaded'}};
    assert.equal(metadata(f.worker,model).capabilities.toolCalls,true);
    assert.deepEqual(metadata({...f.worker,build:'b12946',backend:'vulkan'},model).capabilities,{reasoning:boolReasoning});
    fs.appendFileSync(f.worker.presetPath,'ctx-size = 16384\n');
    const moved={...f.worker,build:'b13000',backend:'vulkan'};
    assert.deepEqual(metadata(moved,model).capabilities,{reasoning:boolReasoning});
    assert.equal(metadata(moved,model).limits.contextTokens,16384);
    fs.writeFileSync(template,'{{ messages | reverse }}');
    assert.equal(metadata(moved,model).capabilities,undefined);
  } finally { fs.unlinkSync(template); f.cleanup(); }
});

test('migrates only legacy Reasoning whose old fingerprint proves the current model and template',()=>{
  const f=fixture();
  try {
    const current={...f.worker,build:'b12946',backend:'vulkan'};
    const model={id,status:{value:'unloaded'}};
    const metadata=createProfileMetadata(f.root);
    const preset=parseProfiles(fs.readFileSync(f.worker.presetPath,'utf8')).get(id);
    assert.equal(metadata(current,model).capabilities,undefined);
    assert.equal(migrateReasoningProof(f.root,preset,f.record,'b12895','cuda'),undefined);
    assert.equal(migrateReasoningProof(f.root,preset,f.record,build,'cuda').reasoningFingerprint,reasoningFingerprint(f.root,preset));

    fs.appendFileSync(f.worker.presetPath,'chat-template-kwargs = {"enable_thinking":false}\n');
    assert.equal(upgradeReasoningProofs(f.root,[current]),0);
    fs.writeFileSync(f.worker.presetPath,fs.readFileSync(f.worker.presetPath,'utf8').replace(/chat-template-kwargs.*\n/,''));
    assert.equal(upgradeReasoningProofs(f.root,[current]),1);
    assert.equal(upgradeReasoningProofs(f.root,[{...current,build:'b13400'}]),0);
    assert.deepEqual(metadata(current,model).capabilities,{reasoning:boolReasoning});
    assert.deepEqual(metadata({...current,build:'b13400'},model).capabilities,{reasoning:boolReasoning});
    fs.appendFileSync(f.modelFile,Buffer.from([0]));
    assert.equal(metadata(current,model).capabilities,undefined);
  } finally { f.cleanup(); }
});

test('model labels leave context in limits and quantization in its own field',()=>{
  assert.deepEqual(modelDisplayFields(undefined,'qwen3.8-27b-ud-iq3_s-8k',undefined,'Qwen3.8-27B-UD-IQ3_S.gguf'),
    {displayName:'qwen3.8-27b',quantization:'UD-IQ3_S'});
  assert.deepEqual(modelDisplayFields('Qwen 3.8 27B – 8K','profile','IQ3_S'),
    {displayName:'Qwen 3.8 27B',quantization:'IQ3_S'});
  assert.deepEqual(modelDisplayFields('GPT OSS 20B','profile',undefined,'GPT-OSS-20B-MXFP4-00001-of-00002.gguf'),
    {displayName:'GPT OSS 20B',quantization:'MXFP4'});
  const orca = 'Qwen4-35B-A3B-RP-Uncensored-OrcaRCO';
  assert.deepEqual(modelDisplayFields('Bf16_Src','orca-strata','BF16',orca+'-IQ3_XXS.gguf'),
    {displayName:orca,quantization:'IQ3_XXS'});
  assert.deepEqual(modelDisplayFields('FP16-source','custom-profile','F16'),
    {displayName:'custom-profile',quantization:'F16'});
});

test('applies the verified Reasoning default to chats and preflight while honoring an explicit choice',async t=>{
  const f=fixture();
  const file=path.join(f.root,'config','models.ini');
  const source=fs.readFileSync(f.worker.presetPath,'utf8');
  fs.writeFileSync(file,source+'# nms-reasoning-default = false\n');
  let counted;
  const upstream=http.createServer(async(req,res)=>{
    const chunks=[];
    for await (const chunk of req) chunks.push(chunk);
    res.setHeader('content-type','application/json');
    res.end(Buffer.concat(chunks).toString());
  });
  const listen=server=>new Promise(resolve=>server.listen(0,'127.0.0.1',()=>resolve(server.address().port)));
  f.worker.port=await listen(upstream);
  const events=[];
  const handler=await multiGpuHandler([f.worker],{
    keys:()=>[],headers:()=>({}),info:{},emit:event=>events.push(event),authorizeAdvanced:()=>true,
    profileMetadata:createProfileMetadata(f.root),profileManagement:createProfileManagement(f.root,1),
    fetchJson:async(_port,route,_headers,payload)=>{
      if (route==='/v1/models') return {data:[{id,status:{value:'loaded'}}]};
      if (route.startsWith('/v1/chat/completions/input_tokens?')) {counted=payload;return {input_tokens:10};}
      if (route.startsWith('/props?')) return {default_generation_settings:{n_ctx:8192}};
      throw new Error('Unexpected route '+route);
    },
  });
  const server=http.createServer((req,res)=>{
    req.socket.encrypted=req.headers['x-test-protocol']==='tls';
    handler(req,res);
  });
  const base='http://127.0.0.1:'+await listen(server);
  t.after(async()=>{
    for (const app of [server,upstream]) await new Promise(resolve=>app.close(resolve));
    for (const entry of fs.readdirSync(path.dirname(file)).filter(x=>x.startsWith('models.ini'))) fs.unlinkSync(path.join(path.dirname(file),entry));
    f.cleanup();
  });
  const post=async(route,body)=>{
    const res=await fetch(base+route,{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({model:id,messages:[{role:'user',content:'synthetic'}],...body})});
    assert.equal(res.status,200);
    return res.json();
  };
  const chat='/v1/chat/completions';
  const catalogue=async()=>(await (await fetch(base+'/v1/models')).json()).data[0];
  const patch=reasoningDefault=>fetch(base+`/v1/profiles/${id}`,{method:'PATCH',headers:{'content-type':'application/json','x-test-protocol':'tls'},
    body:JSON.stringify({model:id,settings:{reasoningDefault}})});
  assert.equal((await catalogue()).generationDefaults.reasoning,false);
  assert.deepEqual((await post(chat,{chat_template_kwargs:{other:true}})).chat_template_kwargs,{other:true,enable_thinking:false});
  assert.deepEqual((await post(chat,{chat_template_kwargs:{enable_thinking:true}})).chat_template_kwargs,{enable_thinking:true});
  assert.equal((await post(chat,{reasoning_effort:'low'})).chat_template_kwargs,undefined);
  await post(`/v1/profiles/${id}/token-preflight`,{});
  assert.deepEqual(counted.chat_template_kwargs,{enable_thinking:false});
  const effort={parameter:'reasoning_effort',options:['none','low','xhigh'],default:'xhigh'};
  f.write({...f.record,capabilities:{reasoning:effort}});
  assert.equal((await patch('invalid')).status,400);
  const saved=await patch('low');
  assert.equal(saved.status,200);
  const savedProfile=await saved.json();
  assert.equal(savedProfile.applyOnNextLoad,false);
  assert.deepEqual(savedProfile.fields.reasoningDefault.values,effort.options);
  assert.equal((await post(chat,{})).reasoning_effort,'low');
  assert.equal((await catalogue()).generationDefaults.reasoning,'low');
  assert.equal((await post(chat,{reasoning_effort:'none'})).reasoning_effort,'none');
  fs.appendFileSync(f.modelFile,Buffer.from([0]));
  assert.equal((await post(chat,{})).reasoning_effort,undefined);
  assert.equal((await catalogue()).generationDefaults.reasoning,undefined);
  assert.ok(events.some(event=>event.endpoint===chat && Number.isInteger(event.workerWaitMs) && Number.isInteger(event.upstreamHeadersAtMs)));
});
