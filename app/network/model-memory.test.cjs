
'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const http = require('node:http');
const {profilesWithBudgets, parseHostEstimate, checkBudget, MemoryAdmissionError} = require('./model-memory.cjs');
const {withMemoryAdmission} = require('./gateway.cjs');
const {applyStartup} = require('./model-startup.cjs');
const preset = '[*]\nparallel=1\nctx-size=8192\n[Limited]\n# nms-ram-budget-mib = 500\nn-gpu-layers=0\n[free]\nctx-size=4096\n';
const report = size => ' |   - Host      |    ' + size + ' = 100 + 50 + 12 |\n';
const success = 'common_fit_params: successfully fit params to free device memory';

test('recognizes profile limits and the last host estimate from the fitter', async () => {
  const rules = profilesWithBudgets(preset);
  assert.equal(rules.size,1);
  assert.equal(rules.get('limited').get('ctx-size'),'8192');
  assert.equal(rules.get('limited').get('n-gpu-layers'),'0');
  assert.equal(parseHostEstimate(report(8000)+report(430)+success),430);
  assert.throws(()=>parseHostEstimate(report(500)),{code:'memory_estimate_unavailable'});
  assert.equal(await checkBudget('unused',rules.get('limited'),async()=>500,()=>600),500);
  await assert.rejects(checkBudget('unused',rules.get('limited'),async()=>501,()=>900),{code:'ram_budget_exceeded'});
  await assert.rejects(checkBudget('unused',rules.get('limited'),async()=>475,()=>436),{code:'insufficient_available_ram'});
});

test('checks an authenticated cold API load, preserves streaming and skips a loaded model', async () => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(),'nms-memory-gateway-'));
  const configDir=path.join(root,'config');
  const config=path.join(configDir,'models.ini');
  await fs.mkdir(configDir);
  await fs.writeFile(config,preset);
  let mode='unloaded',checks=0,forwards=0;
  const handler=withMemoryAdmission((req,res,buffered)=>{
    forwards++;
    assert.equal(req.headers.authorization,'Bearer second');
    assert.deepEqual(JSON.parse(buffered),{model:'alias',stream:true});
    res.setHeader('content-type','text/event-stream');
    res.end('data: [DONE]\n\n');
  },{
    root,keys:()=>['first','second'],
    models:async auth=>{
      assert.equal(auth.authorization,'Bearer second');
      return [{id:'Limited',aliases:['alias'],status:{value:mode}},{id:'free',status:{value:'unloaded'}}];
    },
    check:async(_root,profile)=>{
      checks++;
      assert.equal(profile.get('# nms-ram-budget-mib'),'500');
      throw new MemoryAdmissionError('ram_budget_exceeded','budget exceeded');
    },
  });
  const server=http.createServer(handler);
  try {
    await new Promise(r=>server.listen(0,'127.0.0.1',r));
    const url='http://127.0.0.1:'+server.address().port+'/v1/chat/completions';
    const post=()=>fetch(url,{method:'POST',headers:{authorization:'Bearer second','content-type':'application/json'},
      body:JSON.stringify({model:'alias',stream:true})});
    const blocked=await post();
    assert.equal(blocked.status,503);
    assert.equal((await blocked.json()).error.code,'ram_budget_exceeded');
    assert.equal(checks,1);
    assert.equal(forwards,0);
    mode='loaded';
    const allowed=await post();
    assert.equal(allowed.status,200);
    assert.equal(await allowed.text(),'data: [DONE]\n\n');
    assert.equal(checks,1);
    assert.equal(forwards,1);
  } finally {
    if(server.listening) await new Promise(r=>server.close(r));
    await fs.unlink(config);
    await fs.rmdir(configDir);
    await fs.rmdir(root);
  }
});

test('keeps the configured startup profile for retry after a missing estimate', async () => {
  const root = await fs.mkdtemp(path.join(os.tmpdir(),'nms-memory-startup-'));
  const config=path.join(root,'config');
  await fs.mkdir(config);
  const ini=path.join(config,'models.ini'),settings=path.join(config,'model-lifecycle.json'),last=path.join(config,'last-model.json');
  try {
    await fs.writeFile(ini,'[model]\nmodel=D:/unavailable/model.gguf\nload-on-startup=true\n# nms-ram-budget-mib=500\n');
    await fs.writeFile(settings,JSON.stringify({loadLastModel:true,idleMinutes:15}));
    const result=await applyStartup(ini,settings,last);
    assert.equal(result.selected,null);
    assert.equal(result.idleSeconds,900);
    assert.match(await fs.readFile(ini,'utf8'),/load-on-startup=false/);
    assert.equal(JSON.parse(await fs.readFile(last,'utf8')).model,'model');
  } finally {
    for (const file of await fs.readdir(config)) await fs.unlink(path.join(config,file));
    await fs.rmdir(config);
    await fs.rmdir(root);
  }
});
