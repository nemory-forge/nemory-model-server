'use strict';

const assert=require('node:assert/strict');
const fs=require('node:fs');
const http=require('node:http');
const os=require('node:os');
const path=require('node:path');
const test=require('node:test');
const {multiGpuHandler}=require('./gateway.cjs');
const {splitPresets}=require('./gpu-runtime.cjs');
const {parseProfiles,MemoryAdmissionError}=require('./model-memory.cjs');
const {createProfileManagement}=require('./profile-management.cjs');
const {createProfileMetadata}=require('./profile-metadata.cjs');
const {cacheSession}=require('./prompt-cache.cjs');

const manage='/v1/profiles/first', duplicate=manage+'/duplicate';
const preflight=manage+'/load-preflight', status=manage+'/load-status';
const readProfiles=file=>parseProfiles(fs.readFileSync(file,'utf8'));

test('authorizes scoped profile writes and applies or restores GPU and context overrides', async t=>{
  const root=fs.mkdtempSync(path.join(os.tmpdir(),'nms-profile-api-'));
  const config=path.join(root,'config');
  fs.mkdirSync(config);
  const original='[*]\nparallel = 1\n\n[first]\nmodel = fixture.gguf\nctx-size = 8192\nalias = named-first\n'
    +'load-on-startup = true\nn-gpu-layers = 0\n\n[second]\nmodel = fixture.gguf\nctx-size = 4096\n# nms-gpu-slot = 2\n';
  const file=path.join(config,'models.ini');
  fs.writeFileSync(file,original);
  const workers=[1,2].map(slot=>({slot,root,port:slot,presetPath:path.join(config,'gpu'+slot+'.ini')}));
  let saved=splitPresets(original,2);
  let live=[{id:'first',context:8192},{id:'second',context:4096}];
  let fail=false, busy=false, loading, tokenAttempt, unauthorized=false;
  const remoteActions=[];
  function stage(text,slots) {
    saved=splitPresets(text,2);
    for (const worker of workers.filter(w=>slots.includes(w.slot))) fs.writeFileSync(worker.presetPath,saved.parts[worker.slot-1]);
  }
  stage(original,[1,2]);
  const list=slot=>({data:[...readProfiles(workers[slot-1].presetPath)].map(([id,settings])=>({
    id,aliases:settings.get('alias')?[settings.get('alias')]:[],status:{value:live[slot-1]?.id===id?'loaded':'unloaded',args:['--model','C:/private/model.gguf'],preset:'model = C:/private/model.gguf'},
  }))});
  const metadata=createProfileMetadata(root);
  const route=await multiGpuHandler(workers,{
    keys:()=>['operator','ordinary'],headers:()=>({}),info:{},emit:()=>{},
    profileMetadata:metadata,sharedProfiles:worker=>readProfiles(worker.presetPath),profileManagement:createProfileManagement(root,2),authorizeAdvanced:req=>!unauthorized && req.headers.authorization==='Bearer operator',
    promptCache:{enabledFor:()=>false,configuredProfiles:()=>new Set(),remote(action){remoteActions.push(action);return {totalBytes:0};}},
    reload:async(update,{text,slots})=>{
      stage(text,slots);
      update(workers.map(worker=>list(worker.slot)),slots);
    },
    fetchJson:async(slot,url,_headers,body)=>{
      if (url==='/v1/models') return list(slot);
      if (url.startsWith('/slots?')) return [{id:0,is_processing:busy}];
      if (url.startsWith('/props?')) return {default_generation_settings:{n_ctx:live[slot-1]?.context}};
      if (url==='/models/unload') {live[slot-1]=null;return {};}
      if (url==='/tokenize') {
        if (fail && body.model==='first' && slot===2) throw Error('fixture rejection');
        if (loading && body.model==='first' && slot===2) {tokenAttempt();await loading;}
        const context=Number(readProfiles(workers[slot-1].presetPath).get(body.model).get('ctx-size')) || 8192;
        live[slot-1]={id:body.model,context:Math.ceil(context/256)*256};
        return {tokens:[]};
      }
      throw Error('unexpected upstream route: '+url);
    },
    estimate:async()=>({host:200,load:400,deviceMiB:300}),
    freeRam:()=>8000,
    check:async(_root,profile,estimate)=>{
      assert.equal((await estimate(root,profile)).load,400);
      if (profile.get('ctx-size')==='16000') throw new MemoryAdmissionError('insufficient_shared_ram','fixture');
    },
    proxy:()=> (_req,res)=>{res.end('{"ok":true}');},
  });
  const server=http.createServer((req,res)=>{
    req.socket.encrypted=req.headers['x-test-protocol']==='tls';
    route(req,res);
  });
  t.after(async()=>{
    await new Promise(resolve=>server.close(resolve));
    const resolved=fs.realpathSync(root);
    assert.equal(path.dirname(resolved),fs.realpathSync(os.tmpdir()));
    fs.rmSync(resolved,{recursive:true});
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  async function call(url,body,{method=body?'POST':'GET',key='operator',secure=true,session}={}) {
    const response=await fetch('http://127.0.0.1:'+server.address().port+url,{
      method,headers:{authorization:'Bearer '+key,'content-type':'application/json',
        ...(secure&&{'x-test-protocol':'tls'}),...(session&&{'x-nms-cache-session':session})},
      ...(body&&{body:JSON.stringify(body)}),
    });
    return {status:response.status,id:response.headers.get('x-request-id'),data:await response.json()};
  }
  const patch=(settings,expectedRevision)=>call(manage,{model:'first',settings,expectedRevision},{method:'PATCH'});
  const load=(overrides,model='first')=>call(`/v1/profiles/${model}/load`,{model,overrides});
  const field=async()=> (await call(manage)).data;
  const caps=async options=>(await call('/v1/server',null,options)).data.capabilities.profileManagement;

  assert.equal((await caps()).authorized,true);
  assert.equal((await caps({secure:false})).authorized,false);
  assert.equal((await caps({key:'ordinary'})).authorized,false);
  assert.equal((await caps()).settingsPath,'/v1/profiles/{id}');
  for (const [url,method] of [['/server-info.json','GET'],['/models','GET'],['/%6dodels','GET'],
    ['/models/load','POST'],['/models/unload','POST'],['/nms/models/token-preflight','POST'],
    ['/nms/profiles/manage','PATCH'],['/nms/profiles/context','PATCH'],['/nms/profiles/duplicate','POST'],
    ['/nms/models/preflight','POST'],['/nms/models/load-status','GET'],['/nms/cache','GET']]) {
    const removed=await call(url,null,{method});
    assert.equal(removed.status,404,url);
    assert.equal(removed.data.error.code,'route_not_found');
    assert.equal(removed.data.error.request_id,removed.id);
  }
  const listResult=await call('/v1/models');
  const detail=await call('/v1/models/named-first');
  assert.equal(detail.status,200);
  assert.deepEqual(detail.data,listResult.data.data.find(model=>model.id==='first'));
  assert.deepEqual(detail.data.status,{value:'loaded'});
  assert(!JSON.stringify(listResult.data).includes('C:/private'));
  assert.equal((await call('/v1/models/%6dissing')).data.error.code,'model_not_found');
  assert.equal((await call('/v1/models?reload=1')).data.error.code,'catalogue_reload_local_only');
  assert.deepEqual((await call('/v1/profiles/first')).data,await field());
  assert.equal((await call('/v1/profiles/first',null,{secure:false})).status,403);
  assert.equal((await call('/v1/profiles/first/load',null)).status,405);
  const mismatch=await call('/v1/profiles/first/load',{model:'second'});
  assert.equal(mismatch.status,400);
  assert.equal(mismatch.data.error.request_id,mismatch.id);
  const denied=await call(manage,{model:'first',settings:{temperature:0.2}},{method:'PATCH',key:'ordinary'});
  assert.equal(denied.status,403);
  assert.equal(denied.data.error.request_id,denied.id);
  assert.equal((await load({contextTokens:12000},'unknown')).status,404);
  assert.equal((await patch({modelPath:'C:/literal'})).data.error.details.field,'modelPath');
  assert.equal((await patch({displayName:'x\n[injected]'})).status,400);
  assert.deepEqual((await field()).fields.gpuSlot.values,[1,2]);
  assert.equal((await patch({vramReserveMiB:1024,gpuLayers:4})).data.error.details.field,'vramReserveMiB');

  const before=await field();
  const rename=await call('/v1/profiles/first',{settings:{displayName:'A # name',description:'Display; description'},expectedRevision:before.revision},{method:'PATCH'});
  assert.equal(rename.status,200);
  assert.equal(rename.data.applyOnNextLoad,false);
  assert.equal(live[0].id,'first');
  assert.equal((await call('/v1/models')).data.data[0].displayName,'A # name');
  assert.equal((await patch({temperature:0.4},before.revision)).status,409);
  busy=true;
  assert.equal((await patch({temperature:0.4})).data.error.code,'model_switch_busy');
  busy=false;
  const edited=await patch({temperature:0.4,topP:0.9,maxOutputTokens:123,reasoning:'auto'});
  assert.equal(edited.status,200);
  assert.equal(edited.data.settings.maxOutputTokens,123);
  assert.equal(live[0],null);
  const storedWhileUnloaded=await call(manage);
  assert.equal(storedWhileUnloaded.status,200);
  assert.equal(storedWhileUnloaded.data.settings.reasoning,'auto');
  assert.equal(storedWhileUnloaded.data.settings.maxOutputTokens,123);
  assert.equal((await call('/v1/models')).data.data.find(model=>model.id==='first').status.value,'unloaded');
  assert.equal(live[0],null,'looking up saved settings must not load the profile');
  assert.equal((await call(manage,null,{secure:false})).status,403);
  assert.equal((await call(manage,null,{key:'ordinary'})).status,403);
  assert.equal(live[1].id,'second');
  assert.equal((await call('/v1/profiles/named-first/load',null,{method:'POST'})).status,200);

  const copy=await call('/v1/profiles/first/duplicate',{newModel:'first-16k',settings:{contextTokens:16384,gpuSlot:2,displayName:'First 16K'}});
  assert.equal(copy.status,201);
  assert.equal(copy.data.settings.contextTokens,16384);
  assert.equal(live[0].id,'first');
  const cloned=readProfiles(file).get('first-16k');
  assert.equal(cloned.get('model'),'fixture.gguf');
  assert.equal(cloned.has('alias'),false);
  assert.equal(cloned.get('load-on-startup'),'false');
  assert.equal((await call(duplicate,{model:'first',newModel:'FIRST-16K'})).status,409);
  const savedBytes=fs.readFileSync(file,'utf8');
  assert.equal((await call(preflight,{model:'first'})).status,200);
  assert.deepEqual((await call('/v1/profiles/first/load-preflight',{}, {method:'POST'})).data,(await call(preflight,{model:'first'})).data);
  const preview=await call(preflight,{model:'first',overrides:{gpuSlot:2,contextTokens:16000}});
  assert.equal(preview.data.admission,'recheck_after_unload');
  assert.equal(preview.data.estimatedVramMiB,300);
  assert.equal(fs.readFileSync(file,'utf8'),savedBytes);
  assert.equal(live[1].id,'second');

  fail=true;
  assert.equal((await load({gpuSlot:2,contextTokens:12000})).data.error.code,'profile_apply_failed');
  assert.equal(live[0].id,'first');
  assert.equal(live[1].id,'second');
  assert.equal(fs.readFileSync(file,'utf8'),savedBytes);
  fail=false;
  let proceed;
  loading=new Promise(resolve=>{proceed=resolve;});
  const reached=new Promise(resolve=>{tokenAttempt=resolve;});
  const request=load({contextTokens:12000,gpuSlot:2});
  await reached;
  try {
    assert.equal((await call(status)).data.phase,'loading');
  } finally { proceed(); }
  const temp=await request;
  loading=null;
  assert.equal(temp.status,200);
  assert.equal(temp.data.contextTokens,8192);
  assert.equal(temp.data.activeContextTokens,12032);
  assert.equal(temp.data.gpuSlot,2);
  assert.equal((await field()).settings.gpuSlot,null);
  assert.equal((await field()).temporaryOverrides.gpuSlot,2);
  assert.equal((await call('/v1/chat/completions',{model:'first',temperature:0.6})).status,200);
  assert.equal(fs.readFileSync(file,'utf8'),savedBytes);
  assert.equal((await call(manage+'/load',{model:'first'})).status,200);
  assert.equal(live[0].id,'first');
  assert.equal(live[0].context,8192);
  assert.equal((await field()).temporaryOverrides,undefined);
  assert.equal((await patch({gpuSlot:2})).status,200);
  assert.equal((await call(status)).data.gpuSlot,2);
  assert.deepEqual((await call('/v1/profiles/first/load-status')).data,(await call(status)).data);

  const session='a-session-for-fixtures-001';
  const cache=manage+'/cache?scope=session';
  assert.equal((await call(cache,null,{key:'ordinary'})).data.error.code,'cache_session_required');
  assert.equal((await call(cache,null,{key:'ordinary',session,secure:false})).status,403);
  assert.equal((await call(cache,null,{method:'DELETE',key:'ordinary',session})).status,200);
  assert.deepEqual(remoteActions.at(-1),{action:'clear',id:'first',
    session:cacheSession({headers:{authorization:'Bearer ordinary','x-nms-cache-session':session}})});
  assert.equal((await call(manage+'/cache',null,{method:'DELETE',key:'ordinary'})).status,403);
  assert.equal((await call(manage+'/cache',null,{method:'DELETE'})).status,200);
  assert.equal((await call('/v1/cache')).status,200);
  assert.equal((await call('/v1/profiles/first/cache',null,{method:'DELETE',key:'ordinary'})).status,403);
  assert.equal((await call('/v1/profiles/first/cache',null,{method:'DELETE'})).status,200);
  assert.deepEqual(remoteActions.at(-1),{action:'clear',id:'first',session:false});
  unauthorized=true;
  assert.equal((await patch({temperature:0.2})).status,403);
});
