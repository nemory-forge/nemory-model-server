'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');
const {createHash} = require('node:crypto');
const {multiGpuHandler} = require('./gateway.cjs');
const {parseProfiles, MemoryAdmissionError} = require('./model-memory.cjs');
const {createProfileMetadata} = require('./profile-metadata.cjs');
const {createContextConfiguration,managementPermission,contextPath} = require('./profile-context.cjs');

const current = 'test-profile';
const sibling = 'another-context-profile';

test('changes saved and temporary contexts, preserving active requests and rolling back',async()=>{
  const root = fs.mkdtempSync(path.join(os.tmpdir(),'nms-context-'));
  const config = path.join(root,'config'), security = path.join(root,'security');
  fs.mkdirSync(config);fs.mkdirSync(security);
  const presetPath=path.join(config,'models-gpu-1.ini'), saved=path.join(config,'models.ini');
  const data = '['+current+']\r\nmodel = model.gguf\r\nctx-size = 8192 # custom comment\r\nn-gpu-layers = 0\r\n\r\n'
    +'['+sibling+']\r\nmodel = model.gguf\r\nctx-size = 1024\r\nn-gpu-layers = 0\r\n';
  for (const file of [presetPath,saved]) fs.writeFileSync(file,data);
  fs.writeFileSync(path.join(root,'model.gguf'),'model fixture');
  const permissions = path.join(security,'profile-management-keys.json');
  const setPermission = allowed => fs.writeFileSync(permissions, JSON.stringify(allowed
    ? [createHash('sha256').update('manager-fixture').digest('hex')] : []));
  let keyMode = true;
  const keys=()=>keyMode?['manager-fixture','chat-fixture']:[];
  const events=[];
  let server, loaded=null, active, busy=false, rejectBudget=false, failTokens, activeOverride, reloads=0, settings=parseProfiles(data);
  const models=()=>[current,sibling].map(id=>({
    id,status:{value:loaded===id?'loaded':'unloaded',args:['--ctx-size',settings.get(id).get('ctx-size')]},
  }));
  const worker={root,presetPath,port:1,slot:1,device:'CUDA0'};
  const metadata=createProfileMetadata(root);
  try {
    const route = await multiGpuHandler([worker],{
      keys,headers:()=>({}),info:{},emit:e=>events.push(e),profileMetadata:metadata,
      contextConfiguration:createContextConfiguration(root,()=>32768),
      authorizeManagement:req=>managementPermission(root,req.headers,keys()),
      check:async()=>{
        if(rejectBudget)throw new MemoryAdmissionError('insufficient_shared_ram','fixture memory admission failure');
      },
      fetchJson:async(_port,route,_headers,body)=>{
        if(route==='/v1/models') return {object:'list',data:models()};
        if(route==='/models?reload=1') {
          reloads++;
          settings=parseProfiles(fs.readFileSync(presetPath,'utf8'));
          return {data:models()};
        }
        if(route.startsWith('/slots?')) return [{is_processing:busy,id:0}];
        if(route.startsWith('/props?')) return {default_generation_settings:{n_ctx:active}};
        if(route==='/models/unload') {loaded=null;active=undefined;return {success:true};}
        if(route==='/tokenize') {
          const value=Number(settings.get(body.model).get('ctx-size'))||32768;
          if(value===failTokens) throw Error('fixture load failure');
          loaded=body.model;active=value===16384 && activeOverride !== undefined ? activeOverride : Math.ceil(value / 256) * 256;
          return {tokens:[]};
        }
        throw Error('Unexpected upstream route '+route);
      },
    });
    server=http.createServer((req,res)=>{
      if(req.headers['x-test-protocol']==='tls') req.socket.encrypted=true;
      else delete req.socket.encrypted;
      route(req,res);
    });
    await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
    const base='http://127.0.0.1:'+server.address().port;
    const call=async(url,input,{method='POST',key='manager-fixture',secure=true}={})=>{
      const response=await fetch(base+url,{
        method,headers:{authorization:'Bearer '+key,'content-type':'application/json',...(secure&&{'x-test-protocol':'tls'})},
        ...(input&&{body:JSON.stringify(input)}),
      });
      return {status:response.status,id:response.headers.get('x-request-id'),body:await response.json()};
    };
    const catalog=async()=>await call('/v1/models',null,{method:'GET'});
    const save=(value,expected=undefined,options={})=>call(`/v1/profiles/${current}/context`,{model:current,contextTokens:value,expectedContextTokens:expected},{method:'PATCH',...options});
    const temporary=(value,model=current)=>call(`/v1/profiles/${model}/load`,{model,contextTokens:value});
    const authorize = async(options={})=>(await call('/v1/server',null,{method:'GET',...options})).body.capabilities.contextManagement.authorized;
    const forbidden = response=>{
      assert.equal(response.status,403);
      assert.equal(response.body.error.code,'context_management_forbidden');
      assert.ok(response.id);
      assert.equal(response.body.error.request_id,response.id);
    };
    assert.equal(await authorize(),false);
    forbidden(await save(12000,8192));
    forbidden(await temporary(12000));
    setPermission(true);
    assert.equal(await authorize(),true);
    assert.equal(await authorize({secure:false}),false);
    assert.equal(await authorize({key:'chat-fixture'}),false);
    forbidden(await save(12000,8192,{secure:false}));
    forbidden(await call(`/v1/profiles/${current}/load`,{model:current,contextTokens:12000},{secure:false}));
    forbidden(await save(12000,8192,{key:'chat-fixture'}));
    keyMode = false;
    assert.equal(await authorize(),false);
    forbidden(await temporary(12000));
    keyMode = true;
    assert.equal((await temporary(12000.2)).body.error.code,'context_invalid');
    assert.equal((await save(48000,8192)).body.error.code,'context_above_model_limit');
    assert.equal(reloads,0);
    const before=(await catalog()).body.data[0];
    assert.equal(before.status.value,'unloaded');
    assert.equal(before.limits.activeContextTokens,undefined);
    assert.deepEqual(before.contextProfiles,[{id:sibling,contextTokens:1024}]);

    const savedResult=await save(12000,8192);
    assert.deepEqual(savedResult.body,{success:true,model:current,contextTokens:12000,applyOnNextLoad:true});
    assert.match(fs.readFileSync(saved,'utf8'),/ctx-size = 12000 # custom comment\r\n/);
    assert.equal(loaded,null);
    assert.equal((await save(8192,4096)).body.error.code,'context_changed');
    assert.equal((await call(`/v1/profiles/${current}/load`,{model:current})).status,200);
    assert.equal(active,12032);

    const rounded=await temporary(12000);
    assert.deepEqual(rounded.body,{success:true,model:current,contextTokens:12000,activeContextTokens:12032,applyOnNextLoad:false});
    assert.equal((await catalog()).body.data[0].contextOptions.temporary,true);
    const trial=await temporary(16384);
    assert.deepEqual(trial.body,{success:true,model:current,contextTokens:12000,activeContextTokens:16384,applyOnNextLoad:false});
    const details=(await catalog()).body.data[0];
    assert.equal(details.limits.contextTokens,12000);
    assert.equal(details.limits.activeContextTokens,16384);
    assert.equal(details.contextOptions.temporary,true);
    assert.equal((await temporary(48000,sibling)).body.error.code,'context_above_model_limit');
    assert.equal(active,16384);
    const normal=await call(`/v1/profiles/${current}/load`,{model:current});
    assert.equal(normal.status,200);
    assert.equal(active,12032);

    busy=true;
    const denied=await save(16384,12000);
    assert.equal(denied.body.error.code,'model_switch_busy');
    assert.equal(denied.body.error.request_id,denied.id);
    assert.equal(active,12032);
    assert.ok(events.some(e=>e.requestId===denied.id&&e.endpoint===contextPath));
    busy=false;
    rejectBudget=true;
    assert.equal((await save(16384,12000)).body.error.code,'insufficient_shared_ram');
    assert.equal(active,12032);
    rejectBudget=false;
    activeOverride=512;
    assert.equal((await temporary(16384,sibling)).body.error.code,'context_load_failed');
    assert.equal(active,12032);
    activeOverride=undefined;
    assert.equal((await call(`/v1/profiles/${current}/load`,{model:current})).status,200);
    failTokens=16384;
    assert.equal((await save(16384,12000)).body.error.code,'context_load_failed');
    assert.equal(active,12032);
    assert.equal(fs.readFileSync(saved,'utf8'),fs.readFileSync(presetPath,'utf8'));
    failTokens=undefined;
    const defaults=await save(0,12000);
    assert.equal(defaults.status,200);
    assert.equal(defaults.body.contextTokens,0);
    assert.equal(defaults.body.activeContextTokens,32768);
    assert.equal((await temporary(2048)).body.activeContextTokens,2048);
    assert.equal((await call(`/v1/profiles/${current}/unload`,{model:current})).status,200);
    assert.equal(loaded,null);
    assert.equal((await call(`/v1/profiles/${current}/load`,{model:current})).status,200);
    assert.equal(active,32768);
    setPermission(false);
    assert.equal(await authorize(),false);
    forbidden(await save(12000,0));
    forbidden(await temporary(2048));
    assert.equal((await call(`/v1/profiles/${current}/load`,{model:current})).status,200);
  } finally{
    if(server) await new Promise(resolve=>server.close(resolve));
    for (const file of fs.readdirSync(config))fs.unlinkSync(path.join(config,file));
    fs.unlinkSync(path.join(security,'profile-management-keys.json'));
    fs.unlinkSync(path.join(root,'model.gguf'));
    fs.rmdirSync(config);fs.rmdirSync(security);fs.rmdirSync(root);
  }
});
