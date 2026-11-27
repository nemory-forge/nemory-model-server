'use strict';
const test=require('node:test');
const assert=require('node:assert/strict');
const http=require('node:http');
const https=require('node:https');
const fs=require('node:fs');
const {handler,routerHeaders,discoveryArgs}=require('./gateway.cjs');
const os=require('node:os'),path=require('node:path');const {spawn}=require('node:child_process');
const listen=(s)=>new Promise(r=>s.listen(0,'127.0.0.1',()=>r(s.address().port)));
const close=(s)=>new Promise(r=>s.close(r));
const delay=(ms)=>new Promise(r=>setTimeout(r,ms));

test('discovers only listeners bound to the enabled LAN address, with their actual ports',()=>{
  const config={lanEnabled:true,lanAddress:'192.168.178.10',httpPort:11111,httpsPort:11112};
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
    if(req.url==='/health'){res.end('{"status":"ok"}');return;}
    req.resume();req.on('end',()=>{res.writeHead(200,{'content-type':'text/event-stream'});res.write('data: first\n\n');setTimeout(()=>res.end('data: [DONE]\n\n'),120);});
  });
  const backendPort=await listen(backend);const gateway=http.createServer(handler(backendPort,e=>events.push(e)));const gatewayPort=await listen(gateway);
  try{
    const chunks=[];let firstAt=0;const start=Date.now();
    await new Promise((resolve,reject)=>{const req=http.request({host:'127.0.0.1',port:gatewayPort,path:'/v1/chat/completions?secret=hidden',method:'POST',headers:{authorization:'Bearer test-secret'}},res=>{res.on('data',c=>{if(!firstAt)firstAt=Date.now();chunks.push(c.toString());});res.on('end',resolve);res.on('error',reject)});req.on('error',reject);req.end('{"messages":[{"content":"private-prompt"}]}');});
    assert.equal(chunks.join(''),'data: first\n\ndata: [DONE]\n\n');assert.ok(firstAt-start<110,'first stream frame was buffered');
    assert.deepEqual(events.map(e=>e.state),['started','finished']);assert.equal(events[1].status,200);assert.ok(events[1].durationMs>=100);
    assert.ok(!JSON.stringify(events).includes('private-prompt'));assert.ok(!JSON.stringify(events).includes('test-secret'));assert.ok(!JSON.stringify(events).includes('secret=hidden'));
    const before=events.length;await new Promise((resolve,reject)=>http.get(`http://127.0.0.1:${gatewayPort}/health`,res=>{res.resume();res.on('end',resolve)}).on('error',reject));assert.equal(events.length,before);
  }finally{await close(gateway);await close(backend)}
});

test('records a client abort once without changing stream cancellation',async()=>{
  const events=[];let closed=false;
  const backend=http.createServer((req,res)=>{req.resume();req.on('end',()=>{res.writeHead(200,{'content-type':'text/event-stream'});res.write('data: first\n\n');res.on('close',()=>{closed=true})})});
  const backendPort=await listen(backend);const gateway=http.createServer(handler(backendPort,e=>events.push(e)));const gatewayPort=await listen(gateway);
  try{
    await new Promise((resolve,reject)=>{const req=http.request({host:'127.0.0.1',port:gatewayPort,path:'/v1/chat/completions',method:'POST'},res=>res.once('data',()=>{res.destroy();resolve()}));req.on('error',reject);req.end('{}')});
    for(let i=0;i<30&&(!closed||events.length<2);i++)await delay(20);
    assert.equal(closed,true);assert.deepEqual(events.map(e=>e.state),['started','aborted']);
  }finally{await close(gateway);await close(backend)}
});

test('preserves authenticated HTTPS responses with certificate verification',{skip:!fs.existsSync('D:/AI/Server/security/server-cert.pem')||!fs.existsSync('D:/AI/Server/security/server-key.pem')},async()=>{
  const events=[];const backend=http.createServer((req,res)=>{req.resume();req.on('end',()=>{res.writeHead(req.headers.authorization==='Bearer valid'?200:401,{'content-type':'application/json'});res.end('{"ok":true}');})});
  const backendPort=await listen(backend);const cert=fs.readFileSync('D:/AI/Server/security/server-cert.pem');const key=fs.readFileSync('D:/AI/Server/security/server-key.pem');
  const gateway=https.createServer({key,cert},handler(backendPort,e=>events.push(e)));const port=await listen(gateway);
  const request=(token)=>new Promise((resolve,reject)=>{const req=https.request({host:'127.0.0.1',port,path:'/v1/chat/completions',method:'POST',ca:cert,rejectUnauthorized:true,headers:{authorization:`Bearer ${token}`}},res=>{let body='';res.on('data',c=>body+=c);res.on('end',()=>resolve({status:res.statusCode,body}))});req.on('error',reject);req.end('{}')});
  try{assert.equal((await request('invalid')).status,401);const ok=await request('valid');assert.equal(ok.status,200);assert.equal(ok.body,'{"ok":true}');assert.deepEqual(events.map(e=>e.state),['started','finished','started','finished']);assert.equal(events[1].status,401);assert.ok(events.every(e=>e.protocol==='HTTPS'));assert.ok(!JSON.stringify(events).includes('valid'));}
  finally{await close(gateway);await close(backend)}
});

test('extracts model and actual usage without exposing request or response text',async()=>{
 const events=[];const backend=http.createServer((req,res)=>{req.resume();req.on('end',()=>{res.writeHead(200,{'content-type':'text/event-stream'});res.write('data: {"choices":[{"delta":{"content":"private-answer"}}]}\n\n');res.end('data: {"usage":{"prompt_tokens":23,"completion_tokens":8}}\n\ndata: [DONE]\n\n')})});
 const bp=await listen(backend);const gateway=http.createServer(handler(bp,e=>events.push(e)));const gp=await listen(gateway);
 try{await new Promise((resolve,reject)=>{const req=http.request({host:'127.0.0.1',port:gp,path:'/v1/chat/completions',method:'POST'},res=>{res.resume();res.on('end',resolve)});req.on('error',reject);req.end(JSON.stringify({model:'qwen-test',messages:[{content:'private-prompt'}]}))});const done=events.find(e=>e.state==='finished');assert.equal(done.model,'qwen-test');assert.equal(done.inputTokens,23);assert.equal(done.outputTokens,8);assert.ok(!JSON.stringify(events).includes('private-'))}finally{await close(gateway);await close(backend)}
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

test('gateway records a loaded model while no application UI is running',{skip:!fs.existsSync('D:/AI/Server/security/server-cert.pem')||!fs.existsSync('D:/AI/Server/security/server-key.pem')},async()=>{
 const root=fs.mkdtempSync(path.join(os.tmpdir(),'nms-gateway-tracker-'));const config=path.join(root,'network.json');const access=path.join(root,'server-access.json');const recorded=path.join(root,'last-model.json');
 const backend=http.createServer((req,res)=>{
  if(req.url==='/models/sse'){res.writeHead(200,{'content-type':'text/event-stream'});res.flushHeaders();setTimeout(()=>res.write('data: {"model":"test-loaded","event":"status_change","data":{"status":"loaded"}}\n\n'),100);return}
  res.setHeader('content-type','application/json');res.end(req.url==='/v1/models'?'{"data":[]}':'{"status":"ok"}');
 });
 let child;try{
  const backendPort=await listen(backend);
  const reservations=await Promise.all([0,1].map(async()=>{const server=http.createServer();return {server,port:await listen(server)}}));
  const [httpPort,httpsPort]=reservations.map(x=>x.port);await Promise.all(reservations.map(x=>close(x.server)));
  fs.writeFileSync(config,JSON.stringify({localEnabled:true,lanEnabled:false,lanAddress:'192.168.178.10',httpPort,httpsPort,internalPort:backendPort}));fs.writeFileSync(access,JSON.stringify({apiKeyEnabled:false}));
  child=spawn(process.execPath,[path.join(__dirname,'gateway.cjs'),config,'D:/AI/Server/security'],{windowsHide:true,stdio:'ignore'});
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
