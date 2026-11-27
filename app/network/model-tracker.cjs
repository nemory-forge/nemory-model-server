'use strict';
// Experimental model observer; not connected to the live gateway yet.
const http = require('node:http');
const fs = require('node:fs');
const path = require('node:path');
const { randomUUID } = require('node:crypto');
const { StringDecoder } = require('node:string_decoder');

function validId(id) {
  return typeof id === 'string' && id.length > 0 && id.length <= 160 && !/[\x00-\x1f\x7f]/.test(id);
}
function loadedEvent(line) {
  if (!line.startsWith('data:')) return null;
  try {
    const v=JSON.parse(line.slice(5).trim());
    if ((v.event==='status_change'||v.event==='model_status') && v.data?.status==='loaded' && validId(v.model)) return v.model;
  } catch (_) {}
  return null;
}
function loadedSnapshot(value) {
  const list=Array.isArray(value?.data)?value.data:[];
  const loaded=list.filter(x=>['loaded','sleeping'].includes(x?.status?.value)&&validId(x.id));
  return loaded.length===1?loaded[0].id:null;
}
/** Persist only the last successfully loaded profile ID, never request data. */
function makeRecorder(configDir, filename='last-model.json') {
  const target=path.join(configDir,filename);
  let last=null;
  try {const existing=JSON.parse(fs.readFileSync(target,'utf8'));if(validId(existing.model))last=existing.model}catch(_){}
  return id=>{
    if(!validId(id))throw new Error('Ungültige Modell-ID');
    if(id===last)return;
    const temporary=path.join(configDir,'.nms-last-model-'+randomUUID()+'.tmp');
    fs.writeFileSync(temporary,JSON.stringify({model:id})+'\n',{encoding:'utf8',flag:'wx',mode:0o600});
    // A failed move leaves the uniquely created temporary file for inspection;
    // it never deletes or overwrites an unrelated path as cleanup.
    fs.renameSync(temporary,target);
    last=id;
  };
}function startTracker({port,headers=()=>({}),record,onError=()=>{},retryMs=1000}) {
  let stopped=false, request=null, response=null, timer=null, generation=0;
  function save(id) { if(!stopped&&id){generation++;try{record(id)}catch(e){onError(e)}} }
  function retry(){if(!stopped&&!timer)timer=setTimeout(()=>{timer=null;connect()},retryMs)}
  function snapshot() {
    const before=generation;
    let h;try{h=headers()}catch(e){onError(e);return}
    const req=http.get({host:'127.0.0.1',port,path:'/v1/models',headers:h,timeout:3000},res=>{
      if(res.statusCode!==200){res.resume();return;}
      let body='';res.on('data',chunk=>{body+=chunk.toString();if(body.length>2*1024*1024)req.destroy()});
      res.on('end',()=>{if(before!==generation||stopped)return;try{save(loadedSnapshot(JSON.parse(body)))}catch(_){}});
    });req.on('timeout',()=>req.destroy());req.on('error',()=>{});
  }
  function connect() {
    if(stopped)return;
    let h;try{h=headers()}catch(e){onError(e);retry();return}
    request=http.get({host:'127.0.0.1',port,path:'/models/sse',headers:h},res=>{
      response=res;
      if(res.statusCode!==200){res.resume();onError(new Error('Modellstatus nicht verfügbar'));retry();return}
      snapshot();
      const decoder=new StringDecoder('utf8');let pending='';
      res.on('data',chunk=>{
        pending+=decoder.write(chunk);
        if(pending.length>1024*1024){pending='';return;}
        const lines=pending.split('\n');pending=lines.pop();
        for(const line of lines)save(loadedEvent(line.trimEnd()));
      });
      res.on('end',retry);res.on('error',retry);
    });
    request.on('error',()=>retry());
  }
  connect();
  return ()=>{stopped=true;if(timer)clearTimeout(timer);if(response)response.destroy();if(request)request.destroy()};
}
module.exports={validId,loadedEvent,loadedSnapshot,makeRecorder,startTracker};
