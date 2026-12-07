'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const {createPromptCache,cacheSession} = require('./prompt-cache.cjs');
const {readProfiles} = require('./model-memory.cjs');

test('separates slots on disk by profile and session and enforces both cache limits', async t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(),'nms-prompt-cache-'));
  t.after(()=>{
    const resolved = fs.realpathSync(root);
    assert.equal(path.dirname(resolved),fs.realpathSync(os.tmpdir()));
    assert.match(path.basename(resolved),/^nms-prompt-cache-[a-z0-9]+$/i);
    fs.rmSync(resolved,{recursive:true,force:true});
  });
  const config = path.join(root,'config');
  fs.mkdirSync(config);
  const presetPath = path.join(config,'models.ini');
  const workerPreset = path.join(config,'models-gpu-1.ini');
  const modelPaths = ['external','second drive'].map(dir => {
    const parent = path.join(root,dir);
    fs.mkdirSync(parent);
    const file = path.join(parent,'model.gguf');
    fs.writeFileSync(file,'fixture');
    return file;
  });
  const preset = ['first','second','same-file-other-profile'].map((id,index)=>
    '[' + id + ']\nmodel = ' + modelPaths[index === 1 ? 1 : 0] +
    '\n# nms-save-prompt-cache = true\n# nms-prompt-cache-limit-mib = 1\n').join('\n');
  fs.writeFileSync(presetPath,preset);
  const worker = {presetPath:workerPreset,device:'CUDA0',build:'test',port:12345};
  let size = 768*1024;
  const restored = [];
  const cache = createPromptCache(root,{fetchJson:async (_port,route,_headers,{model,filename})=>{
    const dir = readProfiles(workerPreset).get(model).get('slot-save-path');
    if (route.includes('save')) {
      fs.writeFileSync(path.join(dir,filename),Buffer.alloc(size));
      return {n_saved:20};
    }
    restored.push({model,filename});
    return {n_restored:20};
  }});
  fs.writeFileSync(workerPreset,cache.applyPreset(preset));
  const profiles = cache.admin({action:'status'}).profiles;
  assert.ok(cache.enabledFor(worker));
  assert.deepEqual([...cache.configuredProfiles(worker)], ['first','second','same-file-other-profile']);
  assert.equal(profiles[0].path,path.join(fs.realpathSync(path.dirname(modelPaths[0])),'.nms-prompt-cache','first'));
  assert.notEqual(profiles[0].path,profiles[2].path);
  const session = number => cacheSession({headers:{'x-nms-cache-session':'chat-identifier-' + number,authorization:'Bearer fixture'}});
  const old = session(1), newer = session(2);
  cache.admin({action:'limit',limitMiB:2});
  await cache.save(worker,'first',old,0);
  if (!cache.admin({action:'status'}).totalBytes) throw Error('the cache test needs 1 GiB of free temporary disk space');
  await cache.restore(worker,'first',old,0);
  assert.equal(restored.length,1);
  await cache.restore(worker,'first',newer,0);
  await cache.restore(worker,'same-file-other-profile',old,0);
  await cache.restore({...worker,build:'different'},'first',old,0);
  assert.equal(restored.length,1);

  await cache.save(worker,'first',newer,0);
  assert.equal(cache.admin({action:'status'}).totalBytes,size);
  await cache.restore(worker,'first',old,0);
  assert.equal(restored.length,1);
  cache.admin({action:'limit',limitMiB:1});
  await cache.save(worker,'second',old,0);
  assert.deepEqual(cache.admin({action:'status'}).profiles.map(p=>p.bytes),[0,size,0]);
  size = 2*1024**2;
  await cache.save(worker,'second',newer,0);
  assert.equal(cache.admin({action:'status'}).totalBytes,768*1024);
  assert.equal(cache.admin({action:'clear',id:'second'}).totalBytes,0);
  size = 256*1024;
  await cache.save(worker,'first',old,0);
  await cache.save(worker,'second',old,0);
  assert.equal(cache.admin({action:'status'}).profileCount,2);
  const own=cache.remote({action:'status',id:'first',session:old});
  assert.equal(own.totalBytes,size);
  assert.deepEqual(own.profiles,[{model:'first',bytes:size}]);
  assert.equal(cache.remote({action:'clear',id:'first',session:newer}).totalBytes,0);
  assert.equal(cache.remote({action:'status',id:'first',session:old}).totalBytes,size);
  assert.equal(cache.remote({action:'clear',id:'first',session:old}).totalBytes,0);
  assert.equal(cache.remote({action:'status',id:'second',session:old}).totalBytes,size);
  const foreign = path.join(profiles[0].path,'foreign.gguf');
  fs.writeFileSync(foreign,'preserve');
  assert.equal(cache.admin({action:'clear'}).totalBytes,0);
  assert.equal(fs.readFileSync(foreign,'utf8'),'preserve');
});

test('uses an explicit session identifier scoped to credentials', () => {
  const req = (authorization, id) => ({headers:{authorization,'x-nms-cache-session':id}});
  assert.equal(cacheSession(req('Bearer one','short')),null);
  assert.notEqual(cacheSession(req('Bearer one','unique-chat-identifier')),cacheSession(req('Bearer two','unique-chat-identifier')));
});
