'use strict';
const test=require('node:test');
const assert=require('node:assert/strict');
const http=require('node:http');
const https=require('node:https');
const fs=require('node:fs');
const {handler,routerHeaders,discoveryArgs}=require('./gateway.cjs');
const os=require('node:os'),path=require('node:path');const {spawn}=require('node:child_process');
const tlsFixtureDir=process.env.NMS_LEGACY_GATE_TEST_SECURITY;
const tlsFixtureReady=!!tlsFixtureDir && ['server-cert.pem','server-key.pem'].every(name=>fs.existsSync(path.join(tlsFixtureDir,name)));
const listen=(s)=>new Promise(r=>s.listen(0,'127.0.0.1',()=>r(s.address().port)));
const close=(s)=>new Promise(r=>s.close(r));
const delay=(ms)=>new Promise(r=>setTimeout(r,ms));

test('local edits and shared-file removal keep unrelated streams and presets active',async()=>{
  const {createHash}=require('node:crypto');
  const {multiGpuHandler}=require('./gateway.cjs');
  const {splitPresets,reloadWorkers,jsonRequest}=require('./gpu-runtime.cjs');
  const {readProfiles}=require('./model-memory.cjs');
  const root=fs.mkdtempSync(path.join(os.tmpdir(),'nms-live-profile-test-'));
  const config=path.join(root,'config');
  fs.mkdirSync(config);
  const ini=path.join(config,'models.ini'), target=path.join(root,'delete-00001-of-00003.gguf'), other=path.join(root,'keep.gguf');
  const shard=path.join(root,'delete-00002-of-00003.gguf'), missingShard=path.join(root,'delete-00003-of-00003.gguf');
  const sidecar=target+'.nms-info.json';
  const slot = n => '# nms-gpu-slot = '+n+'\n';
  const section=(id,model,context,n)=>'['+id+']\nmodel = '+model+'\nctx-size = '+context+'\n'+slot(n);
  const missing=path.join(root,'gone.gguf');
  const prefix='version = 1\n'+section('orphan',missing,1024,1), keep=section('keep',other,2048,2);
  const edit=(context,n)=>section('edit',target,context,n);
  const alias=(context)=>section('alias',target,context,2);
  const original=prefix+edit(1024,1)+alias(1024)+keep;
  for (const file of [target,shard,sidecar,other]) fs.writeFileSync(file,'test-model');
  fs.writeFileSync(ini,original);
  const unloaded=[];
  let releaseKeep, releaseTarget;
  const keepGate=new Promise(resolve=>{releaseKeep=resolve;});
  const targetGate=new Promise(resolve=>{releaseTarget=resolve;});
  const parts=splitPresets(original,2).parts;
  const workers=[], backends=[];
  const slotStates=[new Map([['edit','loaded']]),new Map([['keep','loaded']])];
  let rejectReload=false;
  let gateway,control;
  try {
    for (const id of [1,2]) {
      const presetPath=path.join(config,'worker-'+id+'.ini');
      fs.writeFileSync(presetPath,parts[id-1]+(id===2 ? 'load-on-startup = true\n' : ''));
      const states=slotStates[id-1];
      let presets=readProfiles(presetPath);
      const backend=http.createServer(async(req,res)=>{
        const url=new URL(req.url,'http://127.0.0.1');
        const reply=(value,status=200)=>{
          res.writeHead(status,{'content-type':'application/json'});res.end(JSON.stringify(value));
        };
        if (url.pathname==='/health') return reply({status:'ok'});
        if (['/models','/v1/models'].includes(url.pathname)) {
          if (url.searchParams.get('reload')) {
            if (rejectReload) {rejectReload=false;return reply({},503);}
            presets=readProfiles(presetPath);
          }
          return reply({data:[...presets.keys()].map(id=>({id,status:{value:states.get(id)??'unloaded'}}))});
        }
        if (url.pathname==='/slots') return reply([{id:0,is_processing:false}]);
        const model=url.searchParams.get('model');
        if (url.pathname==='/props') return reply({default_generation_settings:{n_ctx:Number(presets.get(model).get('ctx-size'))}});
        let bytes='';
        for await (const chunk of req) bytes+=chunk;
        const body=JSON.parse(bytes);
        if (url.pathname==='/models/unload') {
          unloaded.push(body.model);states.set(body.model,'unloaded');return reply({success:true});
        }
        if (url.pathname==='/tokenize') {
          states.set(body.model,'loaded');return reply({tokens:[]});
        }
        if (url.pathname==='/v1/chat/completions') {
          res.writeHead(200,{'content-type':'text/event-stream'});
          res.write('data: {"choices":[{"delta":{"content":"first"}}]}\n\n');
          await (body.model==='keep' ? keepGate : targetGate);
          return res.end('data: [DONE]\n\n');
        }
        return reply({},404);
      });
      workers.push({slot:id,presetPath,port:await listen(backend)});
      backends.push(backend);
    }
    const handler=await multiGpuHandler(workers,{
      keys:()=>[],headers:()=>({}),info:{},emit:()=>{},localProfileRoot:root,contextConfiguration:{},
      fetchJson:jsonRequest,reload:(update,options)=>reloadWorkers(root,workers,()=>({}),update,null,options),
    });
    gateway=http.createServer(handler);
    control=http.createServer(handler.localProfiles);
    const base='http://127.0.0.1:'+await listen(gateway);
    const local='http://127.0.0.1:'+await listen(control);
    const post=(endpoint,body)=>fetch(endpoint,{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(body)});
    const mutation=(expected,updated,ids,files=[])=>({
      expected:createHash('sha256').update(expected).digest('hex'),updated,ids,files,modelRoot:root,
    });
    const initialRequest=mutation(original,prefix+edit(1024,1)+alias(1536)+keep,['alias']);
    assert.equal((await post(base+'/nms/local/profile-files',initialRequest)).status,404);
    const stream=await post(base+'/v1/chat/completions',{model:'keep',stream:true});
    assert.equal(stream.status,200);
    const targetStream=await post(base+'/v1/chat/completions',{model:'edit',stream:true});
    assert.equal(targetStream.status,200);
    const busy=await post(local,mutation(original,prefix+edit(1536,1)+alias(1024)+keep,['edit']));
    assert.equal(busy.status,503);
    assert.deepEqual(unloaded,[]);
    assert.equal(fs.readFileSync(ini,'utf8'),original);
    const edited=initialRequest.updated;
    assert.equal((await post(local,initialRequest)).status,200);
    assert.equal(slotStates[1].get('keep'),'loaded');
    assert.match(fs.readFileSync(workers[1].presetPath,'utf8'),/load-on-startup = true/);
    assert.equal((await fetch(base+'/health')).status,200);
    assert.equal((await post(local,initialRequest)).status,409);
    const remove=mutation(edited,prefix+keep,['edit','alias'],[target,shard,sidecar]);
    assert.equal((await post(local,{...remove,files:[target,sidecar]})).status,400);
    assert.equal((await post(local,remove)).status,503);
    assert.ok(fs.existsSync(target));
    releaseTarget();
    assert.match(await targetStream.text(),/\[DONE\]/);

    rejectReload=true;
    const failed=await post(local,remove);
    assert.equal(failed.status,503);
    assert.equal(fs.readFileSync(ini,'utf8'),edited);
    assert.equal(slotStates[0].get('edit'),'loaded');
    assert.ok(fs.existsSync(target));
    const rename=fs.renameSync;
    try {
      fs.renameSync=(from,to) => {
        if (from===sidecar && to.startsWith(sidecar+'.nms-removing-')) throw Error('locked model sidecar fixture');
        return rename(from,to);
      };
      assert.equal((await post(local,remove)).status,503);
      assert.equal(fs.readFileSync(ini,'utf8'),edited);
      assert.ok(fs.existsSync(target));
      assert.ok(fs.existsSync(sidecar));
      assert.equal(slotStates[0].get('edit'),'loaded');
    } finally { fs.renameSync=rename; }
    const removed=await post(local,remove);
    assert.equal(removed.status,200);
    assert.deepEqual((await removed.json()).unloaded,['edit']);
    assert.deepEqual((await (await fetch(base+'/v1/models')).json()).data.map(model=>model.id),['orphan','keep']);
    const clearOrphan=mutation(prefix+keep,'version = 1\n'+keep,['orphan']);
    fs.writeFileSync(missing,'restored');
    assert.equal((await post(local,clearOrphan)).status,409);
    assert.equal(fs.readFileSync(missing,'utf8'),'restored');
    fs.unlinkSync(missing);
    assert.equal((await post(local,clearOrphan)).status,200);
    assert.deepEqual((await (await fetch(base+'/v1/models')).json()).data.map(model=>model.id),['keep']);
    assert.equal(slotStates[1].get('keep'),'loaded');
    assert.ok(fs.existsSync(other));
    assert.ok(!fs.existsSync(target));
    assert.ok(!fs.existsSync(shard));
    assert.ok(!fs.existsSync(missingShard));
    assert.ok(!fs.existsSync(sidecar));
    assert.ok(unloaded.every(id=>id==='edit'));
    const beforeAdd='version = 1\n'+keep;
    const added=beforeAdd+section('added',other,1024,2);
    const create=mutation(beforeAdd,added,['added']);
    rejectReload=true;
    assert.equal((await post(local,create)).status,503);
    assert.equal(fs.readFileSync(ini,'utf8'),beforeAdd);
    assert.equal((await post(local,create)).status,200);
    assert.deepEqual((await (await fetch(base+'/v1/models')).json()).data.map(model=>model.id),['keep','added']);
    assert.equal(slotStates[1].get('keep'),'loaded');
    assert.ok(unloaded.every(id=>id==='edit'));
    releaseKeep();
    assert.match(await stream.text(),/\[DONE\]/);
  } finally {
    releaseTarget();
    releaseKeep();
    await Promise.all([gateway,control,...backends].filter(Boolean).map(close));
    assert.equal(path.dirname(root),os.tmpdir());
    assert.match(path.basename(root),/^nms-live-profile-test-/);
    fs.rmSync(root,{recursive:true});
  }
});

test('Responses maps Codex reasoning only for the selected profile with verified options',async()=>{
  const {multiGpuHandler}=require('./gateway.cjs');
  const options = {
    effort:{parameter:'reasoning_effort',options:['none','low','high','auto']},
    thinking:{parameter:'chat_template_kwargs.enable_thinking',options:[false,true]},
    unverified:{parameter:'reasoning_effort',options:['low']},
    fixed:{mode:'fixed'},
  };
  const seen=[];
  const backend=http.createServer(async(req,res)=>{
    const chunks=[];
    for await (const chunk of req) chunks.push(chunk);
    const payload=JSON.parse(Buffer.concat(chunks));
    seen.push(payload);
    if (payload.stream) {
      return res.writeHead(200,{'content-type':'text/event-stream'})
        .end('event: response.completed\ndata: {"type":"response.completed","response":{"status":"completed"}}\n\n');
    }
    return res.writeHead(200,{'content-type':'application/json'}).end('{"status":"completed"}');
  });
  const port=await listen(backend);
  const guard=await multiGpuHandler([{port,slot:1}],{
    keys:()=>[],headers:()=>({}),info:{},emit:()=>{},
    fetchJson:async()=>({data:Object.keys(options).map(id=>({id,status:{value:'loaded'}}))}),
    profileMetadata:(_,model)=>({
      capabilities:{reasoning:options[model.id]},
      nmsReasoningSource:model.id==='unverified' ? undefined : 'runtime_probe',
    }),
  });
  const gateway=http.createServer(guard);
  const base='http://127.0.0.1:'+await listen(gateway);
  const post=(body,endpoint='/v1/responses')=>fetch(base+endpoint,{
    method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({input:'fixture',...body}),
  });
  try {
    const catalogue=(await (await fetch(base+'/v1/models')).json()).data;
    for (const [id,expected] of [['effort',['none','low','high']],['thinking',['none','high']],['unverified',undefined],['fixed',undefined]]) {
      assert.deepEqual(catalogue.find(model=>model.id===id).capabilities.reasoning.responsesEfforts,expected);
      const detail=await (await fetch(base+'/v1/models/'+id)).json();
      assert.deepEqual(detail.capabilities.reasoning.responsesEfforts,expected);
    }
    const stream=await post({model:'effort',reasoning:{effort:'low',summary:'auto'},stream:true});
    assert.equal(stream.status,200);
    assert.match(await stream.text(),/event: response.completed/);
    assert.deepEqual(seen.at(-1),{input:'fixture',model:'effort',stream:true,reasoning:{summary:'auto'},reasoning_effort:'low'});
    for (const [effort,expected] of [['none',false],['high',true]]) {
      const response=await post({model:'thinking',reasoning:{effort},chat_template_kwargs:{custom:'keep'}},'/responses');
      assert.equal(response.status,200);
      await response.text();
      assert.deepEqual(seen.at(-1),{input:'fixture',model:'thinking',chat_template_kwargs:{custom:'keep',enable_thinking:expected}});
    }
    for (const body of [
      {model:'effort',reasoning:{summary:'auto'}},
      {model:'effort',reasoning:{effort:null}},
      {model:'unverified',reasoning_effort:'low'},
      {model:'thinking',chat_template_kwargs:{enable_thinking:false}},
    ]) {
      const response=await post(body);
      assert.equal(response.status,200);
      await response.text();
      assert.deepEqual(seen.at(-1),{input:'fixture',...body});
    }
    const agrees=await post({model:'effort',reasoning:{effort:'high'},reasoning_effort:'high'});
    assert.equal(agrees.status,200);
    await agrees.text();
    assert.deepEqual(seen.at(-1),{input:'fixture',model:'effort',reasoning_effort:'high'});
    const forwarded=seen.length;
    for (const [model,effort,native,code] of [
      ['effort','medium',{},'unsupported_reasoning_effort'],
      ['effort','auto',{},'unsupported_reasoning_effort'],
      ['thinking','low',{},'unsupported_reasoning_effort'],
      ['unverified','low',{},'unsupported_reasoning_effort'],
      ['fixed','high',{},'unsupported_reasoning_effort'],
      ['effort','high',{reasoning_effort:'low'},'conflicting_reasoning_effort'],
      ['thinking','none',{chat_template_kwargs:{enable_thinking:true}},'conflicting_reasoning_effort'],
      [undefined,'high',{},'model_required'],
    ]) {
      const response=await post({model,reasoning:{effort},...native,stream:true});
      assert.equal(response.status,400);
      assert.equal((await response.json()).error.code,code);
    }
    assert.equal(seen.length,forwarded);
  } finally {
    await Promise.all([close(backend),close(gateway)]);
  }
});

test('affected llama.cpp adapts grouped Responses tools across JSON, streaming, replay and token counting',async()=>{
  const {multiGpuHandler}=require('./gateway.cjs');
  const fakeTool=(name)=>({type:'function',name,description:'Fixture',strict:false,
    parameters:{type:'object',properties:{value:{type:'number'}}}});
  const tools=[
    fakeTool('send_input'),
    {type:'namespace',name:'group_a',description:'First group',tools:[fakeTool('send_input'),fakeTool('spawn_agent')]},
    {type:'namespace',name:'group_b',description:'Second group',tools:[fakeTool('send_input')]},
  ];
  const requests=[];
  const backend=http.createServer(async(req,res)=>{
    const chunks=[];
    for await (const chunk of req) chunks.push(chunk);
    const body=JSON.parse(Buffer.concat(chunks));
    requests.push(body);
    if (req.url.startsWith('/v1/responses/input_tokens')) {
      return res.writeHead(200,{'content-type':'application/json'}).end('{"input_tokens":42}');
    }
    const items=(body.tools ?? []).filter(tool=>tool.type==='function').map((tool,index)=>({
      type:'function_call',name:tool.name,id:'fc_'+index,call_id:'call_'+index,arguments:'{"value":42}',
    }));
    const response={id:'resp_fixture',status:'completed',output:items,tools:body.tools,tool_choice:body.tool_choice};
    if (!body.stream) return res.writeHead(200,{'content-type':'application/json'}).end(JSON.stringify(response));
    res.writeHead(200,{'content-type':'text/event-stream'});
    const emit=(type,data)=>res.write('event: '+type+'\r\nid: fixture\r\ndata: '+JSON.stringify({type,...data})+'\r\n\r\n');
    for (const [index,item] of items.entries()) {
      const event={output_index:index,item_id:item.id};
      emit('response.output_item.added',{...event,item:{...item,arguments:''}});
      emit('response.function_call_arguments.delta',{...event,delta:item.arguments});
      emit('response.function_call_arguments.done',{...event,name:item.name,arguments:item.arguments});
      emit('response.output_item.done',{...event,item});
    }
    emit('response.completed',{response});
    res.end();
  });
  const port=await listen(backend);
  const probes=new Map();
  const route=await multiGpuHandler([{port,slot:1,build:'b13810'},{port:0,slot:2,build:'b99999'}],{
    keys:()=>[],headers:()=>({}),info:{},emit:()=>{},
    proxy:(_,emit,worker)=>handler(port,emit,worker),
    fetchJson:async(backendPort,pathname,headers,payload)=>{
      if (pathname.startsWith('/v1/responses/input_tokens?')) {
        probes.set(backendPort,(probes.get(backendPort)??0)+1);
        const description=payload.tools?.[0]?.tools?.[0]?.description ?? '';
        return {input_tokens:backendPort===port ? 20 : 20+description.length};
      }
      return {data:[{id:backendPort===port?'legacy':'native',status:{value:'loaded'}}]};
    },
    profileMetadata:()=>({nmsReasoningSource:'runtime_probe',
      capabilities:{reasoning:{parameter:'reasoning_effort',options:['medium']}}}),
  }).catch(async error=>{await close(backend);throw error});
  const gateway=http.createServer(route);
  const base='http://127.0.0.1:'+await listen(gateway);
  const post=(body,endpoint='/v1/responses')=>fetch(base+endpoint,{
    method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify(body),
  });
  const body={model:'legacy',input:'fixture',tools,parallel_tool_calls:true,
    reasoning:{effort:'medium'},
    tool_choice:{type:'function',namespace:'group_b',name:'send_input'}};
  try {
    const first=await post(body);
    assert.equal(first.status,200);
    const result=await first.json();
    assert.deepEqual(result.tools,tools);
    assert.deepEqual(result.tool_choice,body.tool_choice);
    assert.deepEqual(result.output.map(({name,namespace})=>[name,namespace]),[
      ['send_input',undefined],['send_input','group_a'],['spawn_agent','group_a'],['send_input','group_b'],
    ]);
    const upstream=requests.at(-1);
    const names=upstream.tools.map(tool=>tool.name);
    assert.equal(new Set(names).size,4);
    assert.deepEqual(upstream.tool_choice,{type:'function',function:{name:names[3]}});
    assert.equal(upstream.parallel_tool_calls,true);
    assert.equal(upstream.reasoning_effort,'medium');
    assert.deepEqual(upstream.tools[1],{...tools[1].tools[0],name:names[1],description:'First group\n\nFixture'});

    const output={type:'function_call_output',call_id:result.output[1].call_id,output:'42'};
    const replay={...body,stream:true,input:[
      {role:'user',content:'fixture'},result.output[1],output,result.output[3],
      {type:'function_call_output',call_id:result.output[3].call_id,output:'99'},
    ],tool_choice:{type:'allowed_tools',mode:'required',tools:[
      {type:'function',name:'send_input'},{type:'function',name:'send_input',namespace:'group_a'},
    ]}};
    const streamed=await post(replay);
    assert.equal(streamed.status,200);
    const raw=await streamed.text();
    assert.match(raw,/id: fixture/);
    assert.ok(!raw.includes(names[1]));
    const events=raw.split('\n').filter(line=>line.startsWith('data: ')).map(line=>JSON.parse(line.slice(6)));
    assert.deepEqual(events.find(event=>event.type==='response.completed').response.output,result.output);
    const added=events.find(event=>event.type==='response.output_item.added'&&event.output_index===1);
    const delta=events.find(event=>event.type==='response.function_call_arguments.delta'&&event.output_index===1);
    const done=events.find(event=>event.type==='response.function_call_arguments.done'&&event.output_index===1);
    assert.deepEqual(added.item,{...result.output[1],arguments:''});
    assert.equal(delta.item_id,result.output[1].id);
    assert.equal(delta.delta,result.output[1].arguments);
    assert.equal(done.namespace,'group_a');
    assert.equal(done.name,'send_input');
    const translated=requests.at(-1);
    const {namespace,...replayedCall}=result.output[1];
    assert.deepEqual(translated.input[1],{...replayedCall,name:names[1]});
    assert.deepEqual(translated.input[2],output);
    assert.deepEqual(translated.tool_choice,{type:'allowed_tools',allowed_tools:{mode:'required',tools:[
      {type:'function',function:{name:names[0]}},{type:'function',function:{name:names[1]}},
    ]}});
    const counted=await post(replay,'/v1/responses/input_tokens');
    assert.equal(counted.status,200);
    assert.deepEqual(await counted.json(),{input_tokens:42});
    assert.deepEqual(requests.at(-1),translated);

    const historyOnly=await post({model:'legacy',input:replay.input});
    assert.equal(historyOnly.status,200);
    await historyOnly.text();
    assert.equal(requests.at(-1).input[1].name,names[1]);
    const previous=requests.length;
    for (const invalid of [
      {...body,tools:[...tools,fakeTool(names[1])]},
      {...body,tools:[...tools,tools[1]]},
      {...body,tool_choice:{type:'function',namespace:'wrong_group',name:'send_input'}},
    ]) {
      const rejected=await post(invalid);
      assert.equal(rejected.status,400);
      assert.equal((await rejected.json()).error.code,'invalid_responses_tools');
    }
    assert.equal(requests.length,previous);
    const native=await post({...body,model:'native'});
    assert.equal(native.status,200);
    await native.text();
    assert.deepEqual(requests.at(-1).tools,tools);
    assert.deepEqual([...probes.values()],[4,4]);
  } finally {
    await Promise.all([close(backend),close(gateway)]);
  }
});

test('Responses accepts its terminal events without changing Chat Completions',async()=>{
  const events=[];
  const backend=http.createServer(async(req,res)=>{
    const url=new URL(req.url,'http://localhost');
    res.writeHead(200,{'content-type':'text/event-stream'});
    const type=url.searchParams.get('type');
    if(type==='missing') return res.end('data: [DONE]\n\n');
    res.end('event: '+type+'\ndata: '+JSON.stringify({
      type,response:{usage:{input_tokens:14,output_tokens:3},...(type==='response.failed'&&{error:{message:'confidential failure'}})},
    })+'\n\n');
  });
  const server=http.createServer(handler(await listen(backend),event=>events.push(event)));
  const base='http://127.0.0.1:'+await listen(server);
  try {
    for (const [endpoint,type,outcome,error] of [
      ['/v1/responses','response.completed','completed'],
      ['/responses','response.incomplete','incomplete'],
      ['/v1/responses','response.failed','failed','upstream_stream_error'],
      ['/v1/responses','missing','failed','upstream_stream_incomplete'],
      ['/v1/chat/completions','response.completed','failed','upstream_stream_incomplete'],
    ]) {
      const response=await fetch(base+endpoint+'?type='+type,{method:'POST',body:'{}'});
      const body=await response.text();
      const recorded=events.find(event=>event.requestId===response.headers.get('x-request-id')&&event.state==='finished');
      assert.equal(recorded.streamOutcome,outcome);
      assert.equal(recorded.errorCode,error);
      assert.doesNotMatch(body,/confidential failure|\[DONE\]/);
      if(error) {
        assert.match(body,new RegExp(error));
        assert.ok(body.includes(response.headers.get('x-request-id')));
      } else {
        assert.ok(body.startsWith('event: '+type+'\n'));
        assert.equal(recorded.inputTokens,14);
        assert.equal(recorded.outputTokens,3);
      }
    }
  } finally {await close(server);await close(backend);}
});

test('token preflight keeps the loaded profile and cache owner, with legacy tokenizer fallback',async()=>{
  const {multiGpuHandler}=require('./gateway.cjs');
  const calls=[];
  let restores=0, legacy=false;
  let releaseRead, markReadStarted;
  const heldRead=new Promise(resolve=>{releaseRead=resolve;});
  const readStarted=new Promise(resolve=>{markReadStarted=resolve;});
  const backend=http.createServer(async(req,res)=>{
    calls.push(req.url);
    req.resume();
    if(req.url.includes('held=true')) {
      markReadStarted();
      await heldRead;
    }
    if (req.url.includes('broken=true')) {
      res.writeHead(200,{'content-type':'text/event-stream'});
      return res.end('data: {"choices":[]}\n\n');
    }
    res.setHeader('content-type','application/json');
    res.end('{"ok":true}');
  });
  const worker={port:await listen(backend),slot:1};
  const route=await multiGpuHandler([worker],{
    keys:()=>['fixture'],headers:()=>({}),info:{},emit:()=>{},
    promptCache:{enabledFor:()=>true,restore:()=>{restores++}},
    fetchJson:async(_port,route,_headers,body)=>{
      if(route==='/v1/models') return {data:[{id:'chat',status:{value:'loaded'}},{id:'other',status:{value:'unloaded'}}]};
      const url=new URL(route,'http://localhost');
      assert.equal(url.searchParams.get('autoload'),'false');
      if(url.pathname==='/slots') return [{id:0,is_processing:false}];
      if(url.pathname==='/props') return {default_generation_settings:{n_ctx:128}};
      if(url.pathname==='/v1/chat/completions/input_tokens') {
        assert.equal(body.tools[0].function.name,'fixture');
        if(legacy) throw Error('HTTP 404');
        return {input_tokens:3};
      }
      if(url.pathname==='/apply-template') return {prompt:'private rendered prompt'};
      if(url.pathname==='/tokenize') {
        assert.deepEqual(body,{model:'chat',content:'private rendered prompt',parse_special:true,add_special:true});
        return {tokens:[1,2,3]};
      }
      assert.fail('Unexpected worker request: '+route);
    },
  });
  const gateway=http.createServer(route);
  const base='http://127.0.0.1:'+await listen(gateway);
  function post(path,body,authorized=true) {
    return fetch(base+path,{method:'POST',body:JSON.stringify(body),headers:{'content-type':'application/json',
      ...(authorized&&{authorization:'Bearer fixture'}),'x-nms-cache-session':'d48669fb-dbe3-469e-98aa-1d17f4243977'}});
  }
  const count='/v1/profiles/chat/token-preflight';
  const chat={model:'chat',messages:[{role:'user',content:'fixture'}],tools:[{type:'function',function:{name:'fixture'}}]};
  try {
    assert.equal((await post(count,chat,false)).status,401);
    assert.equal((await post('/v1/chat/completions',chat)).status,200);
    assert.equal(restores,1);
    for (legacy of [false,true]) {
      const result=await post(count,chat);
      assert.equal(result.status,200);
      assert.deepEqual(await result.json(),{model:'chat',inputTokens:3,activeContextTokens:128,availableOutputTokens:125});
    }
    for(const path of ['/apply-template','/tokenize','/v1/chat/completions/input_tokens']) {
      assert.equal((await post(path+'?autoload=true',chat)).status,200);
      assert.equal(calls.at(-1),path+'?autoload=false&model=chat');
    }
    for(const path of [count,'/tokenize','/apply-template']) {
      const result=await post(path===count?'/v1/profiles/other/token-preflight':path,{...chat,model:'other'});
      assert.equal(result.status,409);
      const {error}=await result.json();
      assert.equal(error.code,'model_not_loaded');
      assert.equal(error.request_id,result.headers.get('x-request-id'));
    }
    assert.equal((await post(count,{...chat,messages:[{role:'user',content:[{type:'image_url'}]}]})).status,400);
    assert.equal((await post('/v1/chat/completions',chat)).status,200);
    assert.equal(restores,1);
    assert.equal(calls.length,5);
    const parallelRead=post('/tokenize?held=true',chat);
    await readStarted;
    const parallelChat=post('/v1/chat/completions',chat);
    await delay(20);
    assert.match(calls.at(-1),/\/tokenize\?/);
    releaseRead();
    assert.equal((await parallelRead).status,200);
    assert.equal((await parallelChat).status,200);
    assert.equal((await post('/v1/chat/completions',chat)).status,200);
    assert.equal(restores,1);
    const broken = await post('/v1/chat/completions?broken=true',{...chat,stream:true});
    assert.equal(broken.status,200);
    const brokenStream = await broken.text();
    assert.match(brokenStream,/upstream_stream_incomplete/);
    assert.doesNotMatch(brokenStream,/\[DONE\]/);
    assert.equal((await post('/v1/chat/completions',chat)).status,200);
    assert.equal(restores,2);
  } finally {releaseRead();await close(gateway);await close(backend);}
});

test('discovers only listeners bound to the enabled LAN address, with their actual ports',()=>{
  const config={lanEnabled:true,lanAddress:'192.0.2.10',httpPort:11111,httpsPort:11112};
  const local=http.createServer();
  local.address=()=>({address:'127.0.0.1',port:11111});
  const unbound=http.createServer();
  const lanHttp=http.createServer();
  lanHttp.address=()=>({address:config.lanAddress,port:18141});
  const lanHttps=https.createServer();
  lanHttps.address=()=>({address:config.lanAddress,port:18142});
  const servers=[local,unbound,lanHttp,lanHttps];
  assert.deepEqual(discoveryArgs(config,servers),['http:18141','https:18142']);
  assert.deepEqual(discoveryArgs({...config,lanEnabled:false},servers),[]);
});

test('forwards streaming unchanged and logs only safe request metadata',async()=>{
  const events=[];
  const backend=http.createServer((req,res)=>{
    if(req.url?.split('?')[0]==='/health'){res.end('{"status":"ok"}');return;}
    req.resume();req.on('end',()=>{res.writeHead(200,{'content-type':'text/event-stream'});res.write('data: first\n\n');setTimeout(()=>res.end('data: [DONE]\n\n'),120);});
  });
  const backendPort=await listen(backend);const gateway=http.createServer(handler(backendPort,e=>events.push(e)));const gatewayPort=await listen(gateway);
  try{
    const chunks=[];let firstAt=0;const start=Date.now();
    await new Promise((resolve,reject)=>{const req=http.request({host:'127.0.0.1',port:gatewayPort,path:'/v1/chat/completions?secret=hidden',method:'POST',headers:{authorization:'Bearer test-secret'}},res=>{res.on('data',c=>{if(!firstAt)firstAt=Date.now();chunks.push(c.toString());});res.on('end',resolve);res.on('error',reject)});req.on('error',reject);req.end('{"messages":[{"content":"private-prompt"}]}');});
    assert.equal(chunks.join(''),'data: first\n\ndata: [DONE]\n\n');assert.ok(firstAt-start<110,'first stream frame was buffered');
    assert.deepEqual(events.map(e=>e.state),['started','finished']);assert.equal(events[1].status,200);assert.ok(events[1].durationMs>=100);
    assert.ok(!JSON.stringify(events).includes('private-prompt'));assert.ok(!JSON.stringify(events).includes('test-secret'));assert.ok(!JSON.stringify(events).includes('secret=hidden'));
    assert.equal(events[1].streamOutcome,'completed');
    assert.ok(events[1].upstreamHeadersAtMs>=0);
    assert.ok(events[1].firstSseAtMs>=events[1].upstreamHeadersAtMs);
    const health = await fetch('http://127.0.0.1:'+gatewayPort+'/health?private-health-query');
    assert.equal(health.status,200);
    assert.equal((await health.json()).status,'ok');
    assert.equal(events.at(-1).endpoint,'/health');
    assert.equal(events.at(-1).requestId,health.headers.get('x-request-id'));
    assert.doesNotMatch(JSON.stringify(events),/private-health-query/);
    const profile = await fetch('http://127.0.0.1:'+gatewayPort+'/v1/models/example-private-id?private-detail-query');
    await profile.text();
    assert.equal(events.at(-1).endpoint,'/v1/models');
    assert.equal(events.at(-1).route,'/v1/models/{id}');
    assert.doesNotMatch(JSON.stringify(events),/private-detail-query|example-private-id/);
    const unknown = await fetch('http://127.0.0.1:'+gatewayPort+'/some-private-route?private-value');
    await unknown.text();
    assert.equal(events.at(-1).endpoint,'/other');
    assert.equal(events.at(-1).route,undefined);
    assert.doesNotMatch(JSON.stringify(events),/some-private-route|private-value/);
  }finally{await close(gateway);await close(backend)}
});

test('preserves the context window error code in JSON and SSE without exposing backend details',async()=>{
  const events=[];
  const failure={error:{type:'exceed_context_size_error',code:400,message:'private backend diagnostics'}};
  const backend=http.createServer((req,res)=>{
    req.resume();
    if(req.url.includes('stream=1')){
      res.writeHead(200,{'content-type':'text/event-stream'});
      return res.end('data: '+JSON.stringify(failure)+'\n\ndata: [DONE]\n\n');
    }
    res.writeHead(400,{'content-type':'application/json'});
    res.end(JSON.stringify(failure));
  });
  const backendPort=await listen(backend);
  const gateway=http.createServer(handler(backendPort,event=>events.push(event)));
  const port=await listen(gateway);
  try{
    for (const stream of [false,true]) {
      const response=await fetch('http://127.0.0.1:'+port+'/v1/chat/completions'+(stream?'?stream=1':''),{
        method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({stream,messages:[]}),
      });
      assert.equal(response.status,stream?200:400);
      const wire=await response.text();
      const body=JSON.parse(stream?wire.split('\n')[1].slice(6):wire);
      assert.equal(body.error.code,'context_length_exceeded');
      assert.equal(body.error.request_id,response.headers.get('x-request-id'));
      assert.doesNotMatch(wire,/private backend|\[DONE\]/);
      assert.equal(events.at(-1).errorCode,'context_length_exceeded');
    }
  }finally{await close(gateway);await close(backend);}
});

test('records a client abort once without changing stream cancellation',async()=>{
  const events=[];let closed=false;
  const backend=http.createServer((req,res)=>{req.resume();req.on('end',()=>{res.writeHead(200,{'content-type':'text/event-stream'});res.write('data: first\n\n');res.on('close',()=>{closed=true})})});
  const backendPort=await listen(backend);const gateway=http.createServer(handler(backendPort,e=>events.push(e)));const gatewayPort=await listen(gateway);
  try{
    await new Promise((resolve,reject)=>{const req=http.request({host:'127.0.0.1',port:gatewayPort,path:'/v1/chat/completions',method:'POST'},res=>res.once('data',()=>{res.destroy();resolve()}));req.on('error',reject);req.end('{}')});
    for(let i=0;i<30&&(!closed||events.length<2);i++)await delay(20);
    assert.equal(closed,true);assert.deepEqual(events.map(e=>e.state),['started','aborted']);
    assert.equal(events[1].streamOutcome,'aborted');
    assert.equal(events[1].errorCode,'client_disconnected');
    assert.equal(events[1].status,200);
  }finally{await close(gateway);await close(backend)}
});

test('preserves authenticated HTTPS responses with certificate verification',{skip:!tlsFixtureReady},async()=>{
  const allowedToken='nms-test-allowed-token', rejectedToken='nms-test-rejected-token';
  const events=[];const backend=http.createServer((req,res)=>{req.resume();req.on('end',()=>{res.writeHead(req.headers.authorization===`Bearer ${allowedToken}`?200:401,{'content-type':'application/json'});res.end('{"ok":true}');})});
  const backendPort=await listen(backend);const cert=fs.readFileSync(path.join(tlsFixtureDir,'server-cert.pem'));const key=fs.readFileSync(path.join(tlsFixtureDir,'server-key.pem'));
  const gateway=https.createServer({key,cert},handler(backendPort,e=>events.push(e)));const port=await listen(gateway);
  const request=(token)=>new Promise((resolve,reject)=>{const req=https.request({host:'127.0.0.1',port,path:'/v1/chat/completions',method:'POST',ca:cert,rejectUnauthorized:true,headers:{authorization:`Bearer ${token}`}},res=>{let body='';res.on('data',c=>body+=c);res.on('end',()=>resolve({status:res.statusCode,body}))});req.on('error',reject);req.end('{}')});
  try{assert.equal((await request(rejectedToken)).status,401);const ok=await request(allowedToken);assert.equal(ok.status,200);assert.equal(ok.body,'{"ok":true}');assert.deepEqual(events.map(e=>e.state),['started','finished','started','finished']);assert.equal(events[1].status,401);assert.ok(events.every(e=>e.protocol==='HTTPS'));
    const logs=JSON.stringify(events);
    assert.ok(!logs.includes(allowedToken) && !logs.includes(rejectedToken));
  }
  finally{await close(gateway);await close(backend)}
});

test('extracts model and actual usage without exposing request or response text',async()=>{
 const events=[];const backend=http.createServer((req,res)=>{req.resume();req.on('end',()=>{res.writeHead(200,{'content-type':'text/event-stream'});res.write('data: {"choices":[{"delta":{"content":"private-answer"}}]}\n\n');res.end('data: {"usage":{"prompt_tokens":23,"completion_tokens":8}}\n\ndata: [DONE]\n\n')})});
 const bp=await listen(backend);const gateway=http.createServer(handler(bp,e=>events.push(e)));const gp=await listen(gateway);
 try{await new Promise((resolve,reject)=>{const req=http.request({host:'127.0.0.1',port:gp,path:'/v1/chat/completions',method:'POST'},res=>{res.resume();res.on('end',resolve)});req.on('error',reject);req.end(JSON.stringify({model:'qwen-test',messages:[{content:'private-prompt'}]}))});const done=events.find(e=>e.state==='finished');assert.equal(done.model,'qwen-test');assert.equal(done.inputTokens,23);assert.equal(done.outputTokens,8);assert.ok(!JSON.stringify(events).includes('private-'))}finally{await close(gateway);await close(backend)}
});

test('model lifetime totals stay private and reset when the model process changes',
  {skip:!process.env.NMS_LEGACY_GATE_TEST_SECURITY},async t=>{
  const {startGateway,multiGpuHandler}=require('./gateway.cjs');
  const {jsonRequest}=require('./gpu-runtime.cjs');
  const root=fs.mkdtempSync(path.join(os.tmpdir(),'nms-model-usage-'));
  const security=path.join(root,'security');
  fs.mkdirSync(security);
  for (const name of ['server-cert.pem','server-key.pem']) {
    fs.copyFileSync(path.join(process.env.NMS_LEGACY_GATE_TEST_SECURITY,name),path.join(security,name));
  }
  const servers=[];
  t.after(async()=>{
    await Promise.all(servers.filter(server=>server.listening).map(close));
    fs.rmSync(root,{recursive:true});
  });
  let modelPort=50001;
  const backend=http.createServer((req,res)=>{
    req.resume();
    res.setHeader('content-type','application/json');
    res.end(req.url==='/v1/models'
      ? JSON.stringify({data:[{id:'sample',status:{value:'loaded',args:['--port',String(modelPort)]}}]})
      : JSON.stringify({choices:[],usage:{prompt_tokens:120,completion_tokens:30,prompt_tokens_details:{cached_tokens:60}}}));
  });
  servers.push(backend);
  const port=await listen(backend);
  const reservations=await Promise.all([0,1,2].map(async()=>{const server=http.createServer();return {server,port:await listen(server)};}));
  const [httpPort,httpsPort,internalPort]=reservations.map(item=>item.port);
  await Promise.all(reservations.map(item=>close(item.server)));
  const guard=await multiGpuHandler([{slot:1,port}],{keys:()=>[],headers:()=>({}),info:{},fetchJson:jsonRequest,emit:()=>{}});
  servers.push(...await startGateway({localEnabled:true,lanEnabled:false,lanAddress:'127.0.0.1',httpPort,httpsPort,internalPort},security,guard));
  const token=fs.readFileSync(path.join(security,'local-profile-control.token'),'utf8').trim();
  const catalogue=async()=>await (await fetch('http://127.0.0.1:'+internalPort+'/nms/local/model-catalogue',
    {headers:{authorization:'Bearer '+token}})).json();
  const inference=async()=>await (await fetch('http://127.0.0.1:'+httpPort+'/v1/chat/completions',
    {method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({model:'sample'})})).json();
  assert.equal((await catalogue()).data[0].nmsUsage.requests,0);
  await inference();
  await inference();
  assert.deepEqual((await catalogue()).data[0].nmsUsage,{
    inputTokens:240,outputTokens:60,cachedInputTokens:120,requests:2,usageReported:2,cacheReported:2,lastCachedInputTokens:60,
  });
  const publicCatalogue=await (await fetch('http://127.0.0.1:'+httpPort+'/v1/models')).json();
  assert.equal(publicCatalogue.data[0].nmsUsage,undefined);
  modelPort++;
  assert.equal((await catalogue()).data[0].nmsUsage.requests,0);
});

test('legacy gateway drains streams through a private, authenticated listener',
  {skip:!process.env.NMS_LEGACY_GATE_TEST_SECURITY},async()=>{
  const {startGateway}=require('./gateway.cjs');
  const root=fs.mkdtempSync(path.join(os.tmpdir(),'nms-legacy-drain-'));
  const security=path.join(root,'security');
  const config=path.join(root,'config');
  const servers=[];
  let release;
  const endStream=new Promise(resolve=>{release=resolve;});
  const backend=http.createServer(async(req,res)=>{
    req.resume();
    if(req.url==='/health') return res.end('{"status":"ok"}');
    res.writeHead(200,{'content-type':'text/event-stream'});
    res.write('data: {"choices":[{"delta":{"content":"fixture"}}]}\n\n');
    await endStream;
    res.end('data: [DONE]\n\n');
  });
  try {
    fs.mkdirSync(security);fs.mkdirSync(config);
    for (const name of ['server-cert.pem','server-key.pem']) {
      fs.copyFileSync(path.join(process.env.NMS_LEGACY_GATE_TEST_SECURITY,name),path.join(security,name));
    }
    fs.writeFileSync(path.join(config,'server-access.json'),'{"apiKeyEnabled":false}');
    const internalPort=await listen(backend);
    const reservations=await Promise.all([0,1].map(async()=>{const server=http.createServer();return {server,port:await listen(server)};}));
    const [httpPort,httpsPort]=reservations.map(item=>item.port);
    await Promise.all(reservations.map(item=>close(item.server)));
    servers.push(...await startGateway({localEnabled:true,lanEnabled:false,lanAddress:'127.0.0.1',httpPort,httpsPort,internalPort},
      security,null,{legacyControl:true}));
    const local=JSON.parse(fs.readFileSync(path.join(security,'legacy-gateway-control.json')));
    const control='http://127.0.0.1:'+local.port+'/nms/local/gpu-drain';
    const publicBase='http://127.0.0.1:'+httpPort;
    const chat=()=>fetch(publicBase+'/v1/chat/completions',{method:'POST',headers:{'content-type':'application/json'},
      body:'{"model":"fixture","stream":true}'});
    const auth={authorization:'Bearer '+local.token};
    assert.equal(local.pid,process.pid);
    assert.equal(servers.find(server=>server.address().port===local.port).address().address,'127.0.0.1');
    assert.equal((await fetch(control,{method:'POST'})).status,401);
    assert.equal((await fetch(publicBase+'/nms/local/gpu-drain',{method:'POST',headers:auth})).status,404);
    const first=await chat();
    assert.equal(first.status,200);
    let drained=false;
    const work=fetch(control,{method:'POST',headers:auth}).then(result=>{drained=true;return result;});
    let blocked;
    for (let attempt=0;attempt<25;attempt++) {
      const response=await chat();
      if (response.status===503) {blocked=response;break;}
      await response.body.cancel();
      await delay(20);
    }
    assert.equal((await blocked.json()).error.code,'gpu_mode_switching');
    assert.equal(drained,false);
    assert.equal((await fetch(publicBase+'/health')).status,200);
    release();
    assert.match(await first.text(),/\[DONE\]/);
    assert.equal((await work).status,200);
    assert.equal((await fetch(control,{method:'DELETE',headers:auth})).status,200);
    assert.match(await (await chat()).text(),/\[DONE\]/);
  } finally {
    release();
    await Promise.all([...servers,backend].filter(server=>server.listening).map(close));
    assert.equal(path.dirname(root),os.tmpdir());
    assert.match(path.basename(root),/^nms-legacy-drain-/);
    fs.rmSync(root,{recursive:true});
  }
});

test('model observer authenticates with the current first API key when enabled',()=>{
 const root=fs.mkdtempSync(path.join(os.tmpdir(),'nms-tracker-auth-'));const config=path.join(root,'config'),security=path.join(root,'security');
 fs.mkdirSync(config);fs.mkdirSync(security);
 try{
  fs.writeFileSync(path.join(config,'server-access.json'),JSON.stringify({apiKeyEnabled:false}));
  assert.deepEqual(routerHeaders(config,security),{});
  fs.writeFileSync(path.join(config,'server-access.json'),JSON.stringify({apiKeyEnabled:true}));
  assert.throws(()=>routerHeaders(config,security));
  fs.writeFileSync(path.join(security,'api-key.txt'),'\nfirst-fixture\nsecond-fixture\n');
  assert.deepEqual(routerHeaders(config,security),{authorization:'Bearer first-fixture'});
 }finally{
  fs.unlinkSync(path.join(config,'server-access.json'));fs.unlinkSync(path.join(security,'api-key.txt'));
  fs.rmdirSync(config);fs.rmdirSync(security);fs.rmdirSync(root);
 }
});

test('gateway records a loaded model while no application UI is running',{skip:!tlsFixtureReady},async()=>{
 const root=fs.mkdtempSync(path.join(os.tmpdir(),'nms-gateway-tracker-'));const config=path.join(root,'network.json');const access=path.join(root,'server-access.json');const recorded=path.join(root,'last-model.json');
 const backend=http.createServer((req,res)=>{
  if(req.url==='/models/sse'){res.writeHead(200,{'content-type':'text/event-stream'});res.flushHeaders();setTimeout(()=>res.write('data: {"model":"test-loaded","event":"status_change","data":{"status":"loaded"}}\n\n'),100);return}
  res.setHeader('content-type','application/json');res.end(req.url==='/v1/models'?'{"data":[]}':'{"status":"ok"}');
 });
 let child;try{
  const backendPort=await listen(backend);
  const reservations=await Promise.all([0,1].map(async()=>{const server=http.createServer();return {server,port:await listen(server)}}));
  const [httpPort,httpsPort]=reservations.map(x=>x.port);await Promise.all(reservations.map(x=>close(x.server)));
  fs.writeFileSync(config,JSON.stringify({localEnabled:true,lanEnabled:false,lanAddress:'192.0.2.10',httpPort,httpsPort,internalPort:backendPort}));fs.writeFileSync(access,JSON.stringify({apiKeyEnabled:false}));
  child=spawn(process.execPath,[path.join(__dirname,'gateway.cjs'),config,tlsFixtureDir],{windowsHide:true,stdio:'ignore'});
  for(let i=0;i<100&&!fs.existsSync(recorded);i++)await delay(50);
  assert.ok(fs.existsSync(recorded),'Gateway hat die letzte Modell-ID nicht gespeichert');
  assert.deepEqual(JSON.parse(fs.readFileSync(recorded,'utf8')),{model:'test-loaded'});
 }finally{
  if(child){child.kill();await new Promise(r=>child.once('exit',r))}
  if(backend.listening)await close(backend);
  for(const file of [recorded,config,access])if(fs.existsSync(file))fs.unlinkSync(file);
  fs.rmdirSync(root);
 }
});

test('samples decoded tokens only for an active generation on the loopback activity endpoint',async()=>{
  const {multiGpuHandler}=require('./gateway.cjs');
  const id='fixture-model';
  let samples=0, finish;
  const backend=http.createServer((req,res)=>{
    const url=new URL(req.url,'http://127.0.0.1');
    if(url.pathname==='/v1/models') return res.end(JSON.stringify({data:[{id,status:{value:'loaded'}}]}));
    if(url.pathname==='/slots'){
      assert.equal(url.searchParams.get('model'),id);
      assert.equal(url.searchParams.get('autoload'),'false');
      return res.end(JSON.stringify([{id:0,id_task:2,is_processing:true,n_prompt_tokens_processed:11,n_prompt_tokens_cache:5,
        next_token:[{n_decoded:24*++samples}]}]));
    }
    req.resume();
    req.on('end',()=>{
      res.writeHead(200,{'content-type':'text/event-stream'});
      res.write('data: {"model":"fixture-model"}\n\n');
      finish=()=>res.end('data: [DONE]\n\n');
    });
  });
  const worker={port:await listen(backend),slot:2,device:'Vulkan1'};
  const route=await multiGpuHandler([worker],{keys:()=>[],headers:()=>({}),info:{},emit:()=>{},
    fetchJson:require('./gpu-runtime.cjs').jsonRequest});
  const gateway=http.createServer(route);
  const privateControl=http.createServer(route.modelActivity);
  const base='http://127.0.0.1:'+await listen(gateway);
  const control='http://127.0.0.1:'+await listen(privateControl)+'/nms/model-activity';
  const headers={'x-nms-activity-rates':'1'};
  const activity=async useRates=>(await fetch(control,{headers:useRates ? headers : {}})).json();
  try{
    assert.deepEqual(await activity(true),{working:false,rates:[]});
    assert.equal((await fetch(base+'/nms/model-activity',{headers})).status,404);
    const stream=await fetch(base+'/v1/chat/completions',{method:'POST',headers:{'content-type':'application/json'},
      body:JSON.stringify({model:id,stream:true})});
    assert.deepEqual(await activity(false),{working:true});
    assert.equal(samples,0);
    assert.deepEqual(await activity(true),{working:true,rates:[]});
    let active;
    for(let i=0;i<35;i++){
      active=await activity(true);
      if(active.rates[0]?.tokensPerSecond)break;
      await delay(50);
    }
    assert.equal(active.working,true);
    assert.equal(active.rates[0]?.gpuSlot,2);
    assert.ok(active.rates[0].tokensPerSecond>0);
    assert.equal(active.rates[0].inputTokens,16);
    assert.equal(active.rates[0].outputTokens,48);
    assert.equal(samples,2);
    finish();
    assert.match(await stream.text(),/\[DONE\]/);
    assert.deepEqual(await activity(true),{working:true,rates:[]});
    assert.equal(samples,2);
  }finally{finish?.();await close(privateControl);await close(gateway);await close(backend);}
});

test('routes two GPUs behind one protected API and preserves each model ID and stream',async()=>{
  const {multiGpuHandler}=require('./gateway.cjs');
  const calls=[];
  function backend(id) {
    return http.createServer(async (req,res)=>{
      const url=new URL(req.url,'http://localhost');
      if(url.pathname==='/v1/models')return res.end(JSON.stringify({object:'list',data:[{id,status:{value:'loaded'}}]}));
      if(url.pathname==='/health')return res.end('{"status":"ok"}');
      if(url.pathname==='/props')return res.end(JSON.stringify({model:id,autoload:url.searchParams.get('autoload')}));
      let body='';
      for await (const chunk of req)body+=chunk;
      calls.push({id,method:req.method,path:url.pathname,model:JSON.parse(body).model});
      if(JSON.parse(body).stream){
        res.writeHead(200,{'content-type':'text/event-stream'});
        res.write('data: '+JSON.stringify({model:id,usage:{prompt_tokens:7,completion_tokens:3}})+'\n\n');
        await delay(60);
        return res.end('data: [DONE]\n\n');
      }
      res.end(JSON.stringify({model:id,usage:{prompt_tokens:9,completion_tokens:5}}));
    });
  }
  const servers=[backend('chat-nvidia'),backend('chat-amd')];
  const clients=await Promise.all(servers.map(listen));
  const workers=clients.map((port,index)=>({port,slot:index+1,device:['CUDA0','Vulkan1'][index]}));
  const events=[];
  const route=await multiGpuHandler(workers,{
    emit:event=>events.push(event),
    keys:()=>['fixture'],headers:()=>({authorization:'Bearer fixture'}),info:{build:'fixture-build'},
    fetchJson:require('./gpu-runtime.cjs').jsonRequest,
    promptCache:{
      enabledFor:()=>false,
      configuredProfiles:worker=>new Set(worker.slot===1 ? ['chat-nvidia'] : []),
    },
  });
  const gateway=http.createServer(route);
  const control=http.createServer(route.modelActivity);
  const controlPort=await listen(control);
  async function working() {
    const res=await fetch('http://127.0.0.1:'+controlPort+'/nms/model-activity');
    assert.equal(res.headers.get('cache-control'),'no-store');
    const id = res.headers.get('x-request-id');
    assert.ok(id);
    assert.ok(!events.some(event => event.requestId === id));
    return (await res.json()).working;
  }
  const port=await listen(gateway);
  function api(path, body, allowed=true,extraHeaders={}) {
    return fetch('http://127.0.0.1:'+port+path,{
      ...(body ? {method:'POST',body:JSON.stringify(body)} : {}),
      headers:{'content-type':'application/json',...(allowed?{authorization:'Bearer fixture'}:{}),...extraHeaders},
    });
  }
  try {
    assert.equal((await api('/v1/models',null,false)).status,401);
    const unauthorized = await api('/v1/server',null,false,{'x-correlation-id':'private-invalid-id'});
    assert.equal(unauthorized.status,401);
    const deniedId = unauthorized.headers.get('x-request-id');
    assert.ok(deniedId);
    assert.equal((await unauthorized.json()).error.request_id,deniedId);
    const denied = events.find(e=>e.requestId===deniedId && e.state==='finished');
    assert.equal(denied.errorCode,'invalid_api_key');
    assert.equal(denied.correlationId,undefined);
    assert.equal((await api('/nms/model-activity')).status,404);
    const infoResponse = await api('/v1/server');
    assert.ok(infoResponse.headers.get('x-request-id'));
    assert.ok(events.some(event=>event.requestId === infoResponse.headers.get('x-request-id')));
    const info=await infoResponse.json();
    assert.equal(info.build,'fixture-build');
    assert.equal(info.api_key_required,true);
    assert.deepEqual(info.capabilities,{schemaVersion:1,promptCache:{sessionHeader:'X-NMS-Cache-Session',scope:'chat'},
      tokenPreflight:{path:'/v1/profiles/{id}/token-preflight',requiresLoadedModel:true},
      apiDiagnostics:{requestIdHeader:'X-Request-ID',correlationIdHeader:'X-Correlation-ID',errorRequestIdPath:'error.request_id'}});
    assert.equal(await working(),false);
    const models=(await (await api('/v1/models')).json()).data;
    assert.deepEqual(models.map(v=>[v.id,v.nmsGpuSlot,v.nmsPromptCacheEnabled]),[['chat-nvidia',1,true],['chat-amd',2,false]]);
    const missing = await api('/v1/chat/completions',{model:'private-unknown-id'});
    assert.equal(missing.status,404);
    const requestId = missing.headers.get('x-request-id');
    assert.ok(requestId);
    assert.equal((await missing.json()).error.request_id,requestId);
    const failure = events.find(event=>event.requestId===requestId && event.state==='finished');
    assert.equal(failure.errorOrigin,'gateway');
    assert.equal(failure.errorCode,'model_not_found');
    assert.equal(failure.upstreamStatus,undefined);
    assert.equal(failure.model,undefined);
    assert.equal((await api('/v1/chat/completions',{messages:[]})).status,400);
    assert.deepEqual(await (await api('/props?model=chat-amd&autoload=false')).json(),{model:'chat-amd',autoload:'false'});
    const correlation = 'bc5a11d6-81db-4a2d-b6df-115f58a22444';
    const extraHeaders={'x-correlation-id':correlation,'x-nms-cache-session':'private-cache-session'};
    const [amd,nvidia]=await Promise.all([
      api('/v1/chat/completions',{model:'chat-amd',stream:true},true,extraHeaders),
      api('/v1/chat/completions',{model:'chat-nvidia'},true,extraHeaders),
    ]);
    const ids=[amd,nvidia].map(res=>res.headers.get('x-request-id'));
    assert.equal(new Set(ids).size,2);
    assert.equal(await amd.text(),'data: {"model":"chat-amd","usage":{"prompt_tokens":7,"completion_tokens":3}}\n\ndata: [DONE]\n\n');
    assert.equal((await nvidia.json()).model,'chat-nvidia');
    assert.equal(await working(),true);
    const replies=events.filter(event=>event.state==='finished' && ids.includes(event.requestId));
    assert.equal(replies.length,2);
    assert.ok(replies.every(event=>event.correlationId===correlation));
    assert.doesNotMatch(JSON.stringify(events),/private-cache-session/);
    assert.deepEqual(replies
      .map(({model,gpuSlot,gpuDevice,inputTokens,outputTokens})=>[model,gpuSlot,gpuDevice,inputTokens,outputTokens]).sort(),
      [['chat-amd',2,'Vulkan1',7,3],['chat-nvidia',1,'CUDA0',9,5]]);
    await (await api('/v1/profiles/chat-amd/unload',{model:'chat-amd'})).text();
    assert.deepEqual(calls.map(c=>[c.id,c.model]).sort(),[['chat-amd','chat-amd'],['chat-amd','chat-amd'],['chat-nvidia','chat-nvidia']]);
  } finally {
    await Promise.all([close(gateway),close(control),...servers.map(close)]);
  }
});

test('splits profiles across the selected devices without overriding the device assignment',()=>{
  const {splitPresets}=require('./gpu-runtime.cjs');
  const text='version = 1\n[*]\njinja = true\n[first]\nmodel = A.gguf\n[second]\nmodel = B.gguf\n# nms-gpu-slot = 2\ndevice = CUDA0\n';
  const dual=splitPresets(text,2);
  assert.equal(dual.assignments.get('second'),2);
  assert.match(dual.parts[0],/\[first\]/);
  assert.doesNotMatch(dual.parts[0],/\[second\]/);
  assert.match(dual.parts[1],/\[second\]/);
  assert.match(dual.parts[1],/\[\*\]\njinja = true/);
  assert.doesNotMatch(dual.parts[1],/device\s*=/);
  assert.equal(splitPresets(text,1).assignments.get('second'),1);
  assert.throws(()=>splitPresets(text+'\n[First]\n',2),/doppelt/);
});

test('preserves sparse GPU slots and projects a five-card split in physical device order',()=>{
  const {splitPresets,workerPlan}=require('./gpu-runtime.cjs');
  const workers=[1,3,5,7,9].map((slot,index)=>({backend:'cuda',device:'CUDA'+index,slot}));
  const preset='[fixture]\nmodel = fixture.gguf\n# nms-gpu-slot = 7\n# nms-gpu-split = {"1":8,"3":4,"5":2,"7":3,"9":1}\n';
  const separate=workerPlan({workers,mode:'separate'});
  const split=splitPresets(preset,separate.map(w=>w.slot));
  assert.equal(split.assignments.get('fixture'),7);
  assert.doesNotMatch(split.parts[0],/\[fixture\]/);
  assert.doesNotMatch(split.parts[3],/^tensor-split/m);
  const [shared]=workerPlan({workers,mode:'shared',sharedWorkers:workers});
  const common=splitPresets(preset,[shared.slot],shared.devices);
  assert.equal(common.assignments.get('fixture'),1);
  assert.match(common.parts[0],/^# nms-gpu-slot = 7$/m);
  assert.match(common.parts[0],/^tensor-split = 8,4,2,3,1$/m);
});

test('adds a matching request ID and redacted PEG error with multi-turn tool metadata', async () => {
  const events = [];
  const correlation = 'bc5a11d6-81db-4a2d-b6df-115f58a22444';
  const clientRequestId = '95e31064-aa5b-45d0-81d0-2689747bd833';
  let upstream;
  const backend = http.createServer(async (req,res) => {
    for await (const ignored of req) {}
    upstream = {id:req.headers['x-request-id'],correlation:req.headers['x-correlation-id']};
    res.writeHead(500,{'content-type':'application/json','x-request-id':'private-upstream-id'});
    res.end(JSON.stringify({error:{code:500,type:'server_error',
      message:'Generated output does not match the expected PEG-based format. private-output'}}));
  });
  const backendPort = await listen(backend);
  const gateway = http.createServer(handler(backendPort, event=>events.push(event), {slot:1,device:'CUDA0',build:'b13000'}));
  const port = await listen(gateway);
  try {
    const response = await fetch('http://127.0.0.1:'+port+'/v1/chat/completions?private-query',{
      method:'POST',
      headers:{'content-type':'application/json','x-request-id':clientRequestId,'x-correlation-id':correlation,'authorization':'Bearer private-key'},
      body:JSON.stringify({model:'gpt-fixture',stream:false,reasoning_effort:'low',
        messages:[
          {role:'system',content:'private-prompt'},
          {role:'user',content:'private-question'},
          {role:'assistant',tool_calls:[{id:'private-tool-id',function:{name:'private-tool-name',arguments:'private-arguments'}}]},
          {role:'tool',tool_call_id:'private-tool-id',content:'private-result'},
          {role:'tool',tool_call_id:'private-missing-id',content:'private-another-result'},
        ]}),
    });
    const body = await response.text();
    const id = response.headers.get('x-request-id');
    assert.match(id,/^[a-f0-9-]{36}$/);
    assert.notEqual(id,clientRequestId);
    assert.equal(response.status,500);
    assert.deepEqual(upstream,{id,correlation});
    assert.equal(JSON.parse(body).error.request_id,id);
    assert.equal(JSON.parse(body).error.code,'upstream_response_parse_error');
    assert.deepEqual(events.map(event=>event.requestId),[id,id]);
    const done = events[1];
    assert.equal(done.correlationId,correlation);
    assert.match(done.startedAt,/Z$/);
    assert.equal(done.status,500);
    assert.equal(done.upstreamStatus,500);
    assert.equal(done.errorOrigin,'upstream');
    assert.equal(done.errorCode,'upstream_response_parse_error');
    assert.equal(done.backendBuild,'b13000');
    assert.equal(done.requestedReasoning,'low');
    assert.deepEqual(done.roles,['system','user','assistant','tool','tool']);
    assert.deepEqual([done.toolCalls,done.toolResults,done.unmatchedToolResults],[1,2,1]);
    assert.doesNotMatch(body+JSON.stringify(events),/private-/);
  } finally { await close(gateway); await close(backend); }
});


test('reports an incomplete or interrupted SSE transfer even after HTTP 200',async()=>{
  const events=[];
  let attempt=0;
  const backend=http.createServer((req,res)=>{
    req.resume();
    const mode=attempt++;
    res.writeHead(200,{'content-type':'text/event-stream'});
    res.write('data: {"choices":[]}\n\n');
    if(mode===0)res.end();
    else {
      res.write('data: [DONE]\n\n');
      setTimeout(()=>res.destroy(),15);
    }
  });
  const gateway=http.createServer(handler(await listen(backend),e=>events.push(e)));
  const port=await listen(gateway);
  try{
    for(const code of ['upstream_stream_incomplete','upstream_transport_error']){
      const response=await fetch('http://127.0.0.1:'+port+'/v1/chat/completions',{method:'POST',body:'{"stream":true}'});
      const body=await response.text();
      const error=JSON.parse(body.split('\n').filter(line=>line.startsWith('data: ')).at(-1).slice(6)).error;
      assert.equal(response.status,200);
      assert.equal(error.code,code);
      assert.equal(error.request_id,response.headers.get('x-request-id'));
      assert.doesNotMatch(body,/\[DONE\]/);
      const event=events.find(e=>e.requestId===error.request_id && e.state==='finished');
      assert.equal(event.streamOutcome,'failed');
      assert.equal(event.upstreamStatus,200);
    }
  }finally{await close(gateway);await close(backend);}
});

test('maps invalid backend JSON to a redacted parse error with the upstream status',async()=>{
  const events=[];
  const backend=http.createServer((req,res)=>{
    req.resume();
    res.writeHead(200,{'content-type':'application/json'});
    res.end('{"private-output":');
  });
  const gateway=http.createServer(handler(await listen(backend),e=>events.push(e)));
  const port=await listen(gateway);
  try{
    const response=await fetch('http://127.0.0.1:'+port+'/v1/chat/completions',{method:'POST',body:'{}'});
    const body=await response.text();
    const id=response.headers.get('x-request-id');
    assert.equal(response.status,502);
    assert.equal(JSON.parse(body).error.request_id,id);
    assert.equal(JSON.parse(body).error.code,'upstream_response_parse_error');
    assert.doesNotMatch(body+JSON.stringify(events),/private-output/);
    const logged=events.find(e=>e.requestId===id && e.state==='finished');
    assert.equal(logged.upstreamStatus,200);
  }finally{await close(gateway);await close(backend);}
});

test('server info adds NMS version metadata and preserves the backend and cache fields',()=>{
  const {serverInfo}=require('./gateway.cjs');
  const promptCache={sessionHeader:'X-NMS-Cache-Session',scope:'chat'};
  const previous={software:'llama.cpp llama-server',build:'b12894',version:'legacy-backend-version',capabilities:{schemaVersion:1,promptCache}};
  assert.deepEqual(serverInfo(previous,{version:'0.1.24',appVersion:'0.1.24'}),{
    ...previous,version:'0.1.24',appVersion:'0.1.24',
    capabilities:{...previous.capabilities,apiDiagnostics:{
      requestIdHeader:'X-Request-ID',correlationIdHeader:'X-Correlation-ID',errorRequestIdPath:'error.request_id',
    }},
  });
});

test('distinguishes an SSE error from the HTTP status when the stream already started', async () => {
  const events = [];
  const sse = 'data: {"error":{"message":"Generated output does not match the expected PEG-based format. private-output"}}\n\n';
  const backend = http.createServer((req,res) => {
    req.resume();
    res.writeHead(200,{'content-type':'text/event-stream'});
    res.end('data: [DONE]\n\n'+sse);
  });
  const backendPort = await listen(backend);
  const gateway = http.createServer(handler(backendPort, event=>events.push(event)));
  const port = await listen(gateway);
  try {
    const response = await fetch('http://127.0.0.1:'+port+'/v1/chat/completions',{
      method:'POST', headers:{'content-type':'application/json'}, body:JSON.stringify({stream:true,messages:[]}),
    });
    assert.equal(response.status,200);
    const wire=await response.text();
    assert.match(wire,/^event: error\n/);
    const received = JSON.parse(wire.split('\n')[1].slice(6)).error;
    assert.equal(received.code,'upstream_response_parse_error');
    assert.equal(received.request_id,response.headers.get('x-request-id'));
    assert.doesNotMatch(wire,/private-output|\[DONE\]/);
    const done = events.find(event=>event.state==='finished');
    assert.equal(done.requestId,response.headers.get('x-request-id'));
    assert.equal(done.status,200);
    assert.equal(done.upstreamStatus,200);
    assert.equal(done.errorCode,'upstream_response_parse_error');
    assert.equal(done.streamDone,false);
    assert.equal(done.streamOutcome,'failed');
    assert.doesNotMatch(JSON.stringify(events),/private-output/);
  } finally { await close(gateway); await close(backend); }
});
