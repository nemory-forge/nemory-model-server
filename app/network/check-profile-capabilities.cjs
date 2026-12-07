'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const http = require('node:http');
const https = require('node:https');
const {createHash, randomUUID} = require('node:crypto');
const {parseArgs} = require('node:util');
const {fingerprint, reasoningFingerprint, migrateReasoningProof} = require('./profile-metadata.cjs');
const {parseProfiles} = require('./model-memory.cjs');

const syntheticPrompt = [{role:'user',content:'What is 23 times 17 plus 12? Give only the number as your final answer.'}];
const tools = [{type:'function',function:{name:'lookup_color',description:'Look up an item color.',
  parameters:{type:'object',properties:{item:{type:'string',enum:['alpha','beta']}},required:['item'],additionalProperties:false}}}];

function client(base, cafile, keyfile, {workerHeaders,signal}={}) {
  const origin = new URL(base);
  if (origin.username || origin.password || origin.pathname !== '/' || origin.search || origin.hash ||
      (origin.protocol !== 'https:' && !(origin.protocol==='http:' && ['localhost','127.0.0.1'].includes(origin.hostname)))) {
    throw new Error('Use an HTTPS origin or a loopback HTTP origin.');
  }
  const ca = cafile && fs.readFileSync(cafile);
  const key = keyfile && fs.readFileSync(keyfile,'utf8').split(/\r?\n/).map(line=>line.trim()).find(Boolean);
  if (key && origin.protocol!=='https:') throw new Error('Use HTTPS when sending a key.');
  const request = origin.protocol==='https:' ? https.request : http.request;
  const correlation = randomUUID();
  return (endpoint,payload) => new Promise((resolve,reject)=>{
    const body = payload===undefined ? undefined : JSON.stringify(payload);
    const headers = {'x-correlation-id':correlation,...workerHeaders,...(key && {authorization:'Bearer '+key}),
      ...(body && {'content-type':'application/json','content-length':Buffer.byteLength(body)})};
    const req=request(new URL(endpoint,origin),{method:body?'POST':'GET',headers,ca,signal},res=>{
      let raw='';
      res.setEncoding('utf8');
      res.on('data',chunk=>{
        raw+=chunk;
        if (raw.length>2*1024*1024) req.destroy(new Error('Probe response is too large.'));
      });
      res.on('error',reject);
      res.on('end',()=>resolve({raw,status:res.statusCode,id:res.headers['x-request-id']}));
    });
    req.setTimeout(signal ? 10000 : 120000,()=>req.destroy(new Error('Profile probe timed out.')));
    req.on('error',reject);
    req.end(body);
  });
}

function json(response) {
  try { return JSON.parse(response.raw); } catch { return undefined; }
}

function control(parameter,value) {
  return parameter==='reasoning_effort' ? {reasoning_effort:value} : {chat_template_kwargs:{enable_thinking:value}};
}

function parseStream(response) {
  const frames=response.raw.replaceAll('\r','').split('\n\n');
  const data=frames.map(frame=>frame.split('\n').filter(line=>line.startsWith('data:')).map(line=>line.slice(5).trimStart()).join('\n')).filter(Boolean);
  const events=data.filter(line=>line!=='[DONE]').map(line=>JSON.parse(line));
  const choices=events.flatMap(event=>event.choices ?? []);
  const deltas=choices.map(choice=>choice.delta ?? {});
  const calls=new Map();
  for (const delta of deltas) for (const part of delta.tool_calls ?? []) {
    const call=calls.get(part.index) ?? {id:'',type:'function',function:{name:'',arguments:''}};
    if (part.id) call.id=part.id;
    call.function.name+=part.function?.name ?? '';
    call.function.arguments+=part.function?.arguments ?? '';
    calls.set(part.index,call);
  }
  return {done:data.at(-1)==='[DONE]' && !events.some(event=>event.error), calls:[...calls.values()],
    reason:choices.findLast(choice=>choice.finish_reason)?.finish_reason,
    reasoning:deltas.some(delta=>typeof delta.reasoning_content==='string' && delta.reasoning_content.length>0),
    content:deltas.map(delta=>delta.content ?? '').join(''), usage:events.some(event=>Number.isSafeInteger(event.usage?.prompt_tokens))};
}

async function probe(request, model, props, {reasoningOnly=false}={}) {
  const rows=[];
  const query='?model='+encodeURIComponent(model)+'&autoload=false';
  const evidence=props.chat_template_caps ?? {};
  const template=typeof props.chat_template==='string' ? props.chat_template : '';
  const known=['none','minimal','low','medium','high','xhigh'];
  const advertised=evidence.reasoning_effort_levels?.filter(value=>known.includes(value)) ?? [];
  const hasSwitch=advertised.length>0 || evidence.supports_reasoning_effort===true ||
    evidence.supports_enable_thinking===true || /\b(?:enable_thinking|reasoning_effort)\b/.test(template);
  if (reasoningOnly && evidence.supports_reasoning===false && !hasSwitch) {
    return {capabilities:{reasoning:false}};
  }
  const plainOutput = reasoningOnly && !hasSwitch && evidence.supports_reasoning!==true &&
    evidence.supports_reasoning_effort===false && evidence.supports_preserve_reasoning===false &&
    props.default_generation_settings?.params?.reasoning_format==='none';
  const stream=async (label,payload) => {
    const response=await request('/v1/chat/completions'+query,{model,stream:true,stream_options:{include_usage:true},
      temperature:0,seed:42,max_tokens:reasoningOnly?(plainOutput?24:64):384,...(reasoningOnly && {cache_prompt:false}),...payload});
    if (response.status!==200) {
      rows.push({label,status:response.status,requestId:response.id,code:json(response)?.error?.code});
      return;
    }
    const result=parseStream(response);
    rows.push({label,status:response.status,requestId:response.id,done:result.done,finishReason:result.reason,
      reasoningField:result.reasoning});
    return result;
  };
  const rendered=async settings => {
    const response=await request('/apply-template'+query,{model,messages:syntheticPrompt,...settings});
    const prompt=json(response)?.prompt;
    return response.status===200 && typeof prompt==='string' ? createHash('sha256').update(prompt).digest('hex') : undefined;
  };
  const baseline=await stream('default',{messages:syntheticPrompt});
  const defaultTemplate=await rendered({});
  const candidates=advertised.length ? ['none',...advertised] : known;
  let reasoning;
  if (defaultTemplate && (advertised.length || evidence.supports_reasoning_effort===true)) {
    const parameter='reasoning_effort';
    const options=[];
    let standard;
    const fingerprints=new Set();
    for (const value of [...new Set(candidates)]) {
      const settings=control(parameter,value);
      const digest=await rendered(settings);
      if (!digest || fingerprints.has(digest)) continue;
      const result=digest===defaultTemplate ? baseline : await stream(value,{messages:syntheticPrompt,...settings});
      if (!result?.done || (value==='none' ? result.reasoning : !result.reasoning)) continue;
      fingerprints.add(digest);
      options.push(value);
      if (digest===defaultTemplate) standard=value;
    }
    if (standard!==undefined && options.length>1) reasoning={parameter,options,default:standard,streamField:'choices[].delta.reasoning_content'};
  }
  if (!reasoning && defaultTemplate && (evidence.supports_enable_thinking===true || /\benable_thinking\b/.test(template))) {
    const parameter='chat_template_kwargs.enable_thinking';
    const options=[];
    let standard;
    for (const value of [false,true]) {
      const settings=control(parameter,value);
      const digest=await rendered(settings);
      if (!digest) continue;
      const result=digest===defaultTemplate ? baseline : await stream('thinking:'+value,{messages:syntheticPrompt,...settings});
      if (!result?.done || result.reasoning!==value) continue;
      options.push(value);
      if (digest===defaultTemplate) standard=value;
    }
    if (standard!==undefined && options.length===2) reasoning={parameter,options,default:standard,streamField:'choices[].delta.reasoning_content'};
  }
  if (reasoningOnly) {
    // Absence of a reasoning delta by itself does not prove lack of support.
    if (reasoning===undefined && baseline?.done && defaultTemplate && !hasSwitch) {
      const controls=[{reasoning_effort:'none'},{reasoning_effort:'low'},
        {chat_template_kwargs:{enable_thinking:false}},{chat_template_kwargs:{enable_thinking:true}}];
      const renderedControls=await Promise.all(controls.map(rendered));
      if (renderedControls.every(digest=>digest===defaultTemplate)) {
        if (baseline.reasoning && evidence.supports_reasoning!==false) {
          reasoning={mode:'fixed',streamField:'choices[].delta.reasoning_content'};
        } else if (plainOutput && !baseline.reasoning && baseline.reason==='stop' && baseline.content.trim() &&
            !/<(?:\|channel\|>|\/?(?:think|thinking|reasoning)\b)/i.test(baseline.content)) {
          reasoning=false;
        }
      }
    }
    return {capabilities:{reasoning}};
  }
  const optionalReasoning=reasoning && control(reasoning.parameter,
    reasoning.options.includes(false) ? false : reasoning.options.includes('none') ? 'none' : reasoning.options[0]);
  const history=[{role:'system',content:'Call the lookup tool for the requested item. After the final user message, answer with both tool results as plain text.'}];
  const toolIds=new Set();
  let toolCalls;
  try {
    for (const [item,color] of [['alpha','red'],['beta','blue']]) {
      history.push({role:'user',content:'Call lookup_color for '+item+'.'});
      const part=await stream('tool:'+item,{messages:history,tools,tool_choice:'required',parallel_tool_calls:false,...optionalReasoning});
      assert(part?.done && part.reason==='tool_calls' && part.calls.length===1);
      const [call]=part.calls;
      assert(call.id && !toolIds.has(call.id) && call.function.name==='lookup_color');
      assert.deepEqual(JSON.parse(call.function.arguments),{item});
      toolIds.add(call.id);
      history.push({role:'assistant',content:null,tool_calls:[call]},
        {role:'tool',tool_call_id:call.id,content:color});
    }
    history.push({role:'user',content:'Name both colors from the tool results. Do not call another tool.'});
    const final=await stream('tool:final',{messages:history,tools,tool_choice:'auto',parallel_tool_calls:false,...optionalReasoning});
    assert(final?.done && final.reason==='stop' && final.calls.length===0 && /\bred\b/i.test(final.content) && /\bblue\b/i.test(final.content));
    toolCalls=true;
  } catch { toolCalls=undefined; }
  return {capabilities:{...(baseline?.done && {streaming:true}),...(baseline?.usage && {streamUsage:true}),
    ...(reasoning && {reasoning}),...(toolCalls && {toolCalls})},rows};
}

async function main() {
  const {values}=parseArgs({options:{base:{type:'string'},model:{type:'string'},ca:{type:'string'},
    'key-file':{type:'string'},preset:{type:'string'},raw:{type:'boolean'},store:{type:'boolean'},
    'original-build':{type:'string'},'original-backend':{type:'string'}}});
  if (values['original-build'] || values['original-backend']) {
    if (!values.model || !values.preset || !values['original-build'] || !values['original-backend']) {
      throw new Error('Legacy migration requires --model, --preset, --original-build and --original-backend.');
    }
    return migrateLegacy(values);
  }
  if (!values.base || !values.model) throw new Error('Provide --base and --model. Optional: --ca, --key-file, --preset, --store or --raw.');
  if (values.store && (!values.preset || values.raw)) throw new Error('Storing proof requires a managed NMS profile and its GPU preset.');
  const model=values.model, request=client(values.base,values.ca,values['key-file']);
  const query='?model='+encodeURIComponent(model)+'&autoload=false';
  const catalogue=await request('/v1/models');
  const row=json(catalogue)?.data?.find(entry=>entry.id===model);
  if (!row || (!values.raw && row.status?.value!=='loaded')) throw new Error('Load the selected profile before running the probe.');
  const slots=json(await request('/slots'+query));
  if (!Array.isArray(slots) || !slots.length || slots.some(slot=>slot.is_processing!==false)) throw new Error('The selected profile must be idle.');
  const response=await request('/props'+query);
  if (response.status!==200) throw new Error('The loaded profile did not provide its properties.');
  let proof,templateProof,preset,metadataFile,original;
  if (values.preset && !values.raw) {
    const info=json(await request('/v1/server'));
    const worker=info?.gpus?.find(gpu=>gpu.slot===row.nmsGpuSlot);
    preset=path.resolve(values.preset);
    if (path.basename(preset)!=='models-gpu-'+row.nmsGpuSlot+'.ini') throw new Error('Preset must match the GPU slot reported for this profile.');
    metadataFile=path.join(path.dirname(preset),'model-api-metadata.json');
    if (values.store) original=readMetadata(metadataFile);
    const settings=parseProfiles(fs.readFileSync(preset,'utf8')).get(model.toLowerCase());
    proof=fingerprint(path.dirname(path.dirname(preset)),settings,worker?.build,worker?.backend);
    templateProof=reasoningFingerprint(path.dirname(path.dirname(preset)),settings);
    if (!proof || !templateProof) throw new Error('The profile fingerprint could not be calculated.');
  }
  const result=await probe(request,model,json(response));
  const end=(await request('/v1/models'));
  if (!json(end)?.data?.some(row=>row.id===model && (values.raw || row.status?.value==='loaded'))) {
    throw new Error('Profile changed during the probe.');
  }
  if (proof) {
    const info=json(await request('/v1/server'));
    const worker=info?.gpus?.find(gpu=>gpu.slot===row.nmsGpuSlot);
    const current=fingerprint(path.dirname(path.dirname(preset)),parseProfiles(fs.readFileSync(preset,'utf8')).get(model.toLowerCase()),worker?.build,worker?.backend);
    if (current!==proof) throw new Error('Profile fingerprint changed during the probe.');
  }
  const passed=!!(result.capabilities.streaming && result.capabilities.toolCalls);
  const entry={
    ...(proof && {fingerprint:proof}),
    ...(templateProof && result.capabilities.reasoning!==undefined && {reasoningFingerprint:templateProof}),
    ...result,
  };
  if (values.store && passed) storeProof(metadataFile,original,model,entry,templateProof);
  console.log(JSON.stringify({model,...entry,...(values.store && {stored:passed})},null,2));
  if (!result.capabilities.streaming || !result.capabilities.toolCalls) process.exitCode=1;
}

function readMetadata(file) {
  try { return fs.readFileSync(file,'utf8'); }
  catch (error) { if (error.code!=='ENOENT') throw error; }
}

function metadataFrom(original) {
  const metadata=original===undefined ? {schemaVersion:1,profiles:{}} : JSON.parse(original.replace(/^\uFEFF/,''));
  if (metadata.schemaVersion!==1 || !metadata.profiles || typeof metadata.profiles!=='object' || Array.isArray(metadata.profiles)) {
    throw new Error('Unrecognized metadata file.');
  }
  return metadata;
}

function storeProof(file,original,model,{fingerprint:proof,reasoningFingerprint:templateProof,capabilities},currentTemplate) {
  const metadata=metadataFrom(original);
  const key=model.toLowerCase();
  const previous=Object.hasOwn(metadata.profiles,key) && metadata.profiles[key]?.fingerprint===proof ? metadata.profiles[key] : {};
  const previousReasoning=Object.hasOwn(metadata.profiles,key) && metadata.profiles[key]?.reasoningFingerprint;
  const matchingReasoning=templateProof===undefined && previousReasoning && previousReasoning===currentTemplate;
  const retained=matchingReasoning ? {reasoning:metadata.profiles[key].capabilities?.reasoning} : {};
  Object.defineProperty(metadata.profiles,key,{enumerable:true,configurable:true,writable:true,value:{
    ...previous,fingerprint:proof,...((templateProof || matchingReasoning) && {reasoningFingerprint:templateProof || previousReasoning}),
    capabilities:{...previous.capabilities,...retained,...capabilities},
  }});
  writeMetadata(file,original,metadata);
}

function migrateLegacy(values) {
  const preset=path.resolve(values.preset);
  const file=path.join(path.dirname(preset),'model-api-metadata.json');
  const original=readMetadata(file);
  const metadata=metadataFrom(original);
  const key=values.model.toLowerCase();
  const settings=parseProfiles(fs.readFileSync(preset,'utf8')).get(key);
  const migrated=migrateReasoningProof(path.dirname(path.dirname(preset)),settings,
    Object.hasOwn(metadata.profiles,key) ? metadata.profiles[key] : undefined,values['original-build'],values['original-backend']);
  if (!migrated) throw new Error('The original proof does not match this model file and profile.');
  metadata.profiles[key]=migrated;
  if (values.store) writeMetadata(file,original,metadata);
  console.log(JSON.stringify({model:values.model,reasoningFingerprint:migrated.reasoningFingerprint,stored:!!values.store}));
}

function writeMetadata(file,original,metadata) {
  const temporary=file+'.'+randomUUID()+'.tmp';
  fs.writeFileSync(temporary,JSON.stringify(metadata,null,2)+'\n',{flag:'wx'});
  try {
    if (readMetadata(file)!==original) throw new Error('Metadata changed during the probe; run it again.');
    fs.renameSync(temporary,file);
  } finally { fs.rmSync(temporary,{force:true}); }
}

async function verifyIdleReasoning(worker,model,workerHeaders,signal) {
  const request=client(`http://127.0.0.1:${worker.port}`,undefined,undefined,{workerHeaders,signal});
  const query='?model='+encodeURIComponent(model)+'&autoload=false';
  const loaded=async ()=>(json(await request('/v1/models'))?.data ?? [])
    .some(item=>item.id===model && item.status?.value==='loaded');
  if (!await loaded()) return 'unloaded';
  const slots=json(await request('/slots'+query));
  if (!Array.isArray(slots) || !slots.length || slots.some(slot=>slot.is_processing!==false)) return 'waiting';
  const settings=()=>parseProfiles(fs.readFileSync(worker.presetPath,'utf8')).get(model.toLowerCase());
  const before=settings();
  const proof=fingerprint(worker.root,before,worker.build,worker.backend);
  const templateProof=reasoningFingerprint(worker.root,before);
  if (!proof || !templateProof) return 'unavailable';
  const props=json(await request('/props'+query));
  if (!props?.chat_template_caps || signal.aborted) return 'unavailable';
  const {capabilities}=await probe(request,model,props,{reasoningOnly:true});
  if (capabilities?.reasoning===undefined) return 'inconclusive';
  if (!await loaded() || signal.aborted || fingerprint(worker.root,settings(),worker.build,worker.backend)!==proof) return 'changed';
  const file=path.join(worker.root,'config','model-api-metadata.json');
  storeProof(file,readMetadata(file),model,{fingerprint:proof,reasoningFingerprint:templateProof,capabilities},templateProof);
  return 'verified';
}

if (require.main===module) main().catch(error=>{console.error(error.message);process.exitCode=1;});
module.exports={verifyIdleReasoning};
