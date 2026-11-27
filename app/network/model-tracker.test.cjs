'use strict';
const test=require('node:test');
const assert=require('node:assert/strict');
const http=require('node:http');
const {loadedEvent,loadedSnapshot,makeRecorder,startTracker}=require('./model-tracker.cjs');
const fs=require('node:fs');const os=require('node:os');const path=require('node:path');
const delay=ms=>new Promise(r=>setTimeout(r,ms));

test('accepts only completed loaded-model events and safe profile IDs',()=>{
  const ev=(event,status,model)=>'data: '+JSON.stringify({event,model,data:{status}});
  assert.equal(loadedEvent(ev('status_change','loaded','qwen-8k')),'qwen-8k');
  assert.equal(loadedEvent(ev('model_status','loaded','qwen-16k')),'qwen-16k');
  for(const line of [ev('status_change','loading','a'),ev('status_change','loaded','bad\nvalue'),ev('other','loaded','a'),'data: {'])assert.equal(loadedEvent(line),null);
  assert.equal(loadedSnapshot({data:[{id:'one',status:{value:'loaded'}}]}),'one');
  assert.equal(loadedSnapshot({data:[{id:'one',status:{value:'loaded'}},{id:'two',status:{value:'loaded'}}]}),null);
});

test('records only the last model in an isolated configuration directory',()=>{
  const root=fs.mkdtempSync(path.join(os.tmpdir(),'nms-last-model-test-'));
  try{
    const record=makeRecorder(root);
    record('qwen-8k');record('qwen-16k');record('qwen-16k');
    assert.deepEqual(JSON.parse(fs.readFileSync(path.join(root,'last-model.json'),'utf8')),{model:'qwen-16k'});
    assert.deepEqual(fs.readdirSync(root),['last-model.json']);
    assert.throws(()=>record('bad\nvalue'));
    assert.equal(loadedSnapshot({data:[{id:'sleeping-profile',status:{value:'sleeping'}}]}),'sleeping-profile');
  }finally{fs.unlinkSync(path.join(root,'last-model.json'));fs.rmdirSync(root)}
});
test('tracks router events and does not replace a newer event with an old snapshot',async()=>{
  const seen=[];const auth=[];let sse;
  const backend=http.createServer((req,res)=>{
    auth.push(req.headers.authorization);
    if(req.url==='/models/sse'){
      res.writeHead(200,{'content-type':'text/event-stream'});res.flushHeaders();sse=res;
      setTimeout(()=>{res.write('data: {"model":"new-16k","event":"status_change","data":{"status":"lo');res.write('aded"}}\n\n')},20);
    }else if(req.url==='/v1/models'){
      setTimeout(()=>res.end(JSON.stringify({data:[{id:'old-8k',status:{value:'loaded'}}]})),80);
    }else{res.writeHead(404);res.end()}
  });
  await new Promise(r=>backend.listen(0,'127.0.0.1',r));
  const stop=startTracker({port:backend.address().port,headers:()=>({authorization:'Bearer fixture'}),record:id=>seen.push(id)});
  try{
    await delay(150);
    assert.deepEqual(seen,['new-16k']);
    assert.ok(auth.length>=2&&auth.every(value=>value==='Bearer fixture'));
  }finally{stop();if(sse)sse.destroy();await new Promise(r=>backend.close(r))}
});
