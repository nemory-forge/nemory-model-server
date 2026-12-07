'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const {parseProfiles,checkBudget} = require('./model-memory.cjs');
const tuning = require('./runtime-profile.cjs');

test('reports only valid runtime values and keeps paths and tensor rules out of the catalogue',()=>{
  const profile = parseProfiles('[one]\nmodel = secret/model.gguf\nple = secret/weights.gguf\n' +
    'spec-draft-model = secret/draft.gguf\noverride-tensor = secret=CPU\nthreads = 4\n' +
    'n-cpu-moe = 2\ncache-type-v = q8_0\nlazy-mode = secret/value').get('one');
  const supported = new Set(['threads','n-cpu-moe','cache-type-v','lazy-mode','override-tensor','shard']);
  const catalog = tuning.settingsForApi(profile,supported,false);
  assert.deepEqual(catalog.configured,{threads:4,cpuMoeLayers:2,kvCacheTypeV:'q8_0'});
  assert.deepEqual(catalog.files,{extraShard:true,draftModel:true});
  assert.doesNotMatch(JSON.stringify(catalog),/secret|tensorOverride/);
  assert.equal(tuning.checkRuntime(profile,supported).details.field,'draftModel');
});

test('rejects missing draft and external weights before running the estimator',t=>{
  const root = fs.mkdtempSync(path.join(os.tmpdir(),'nms-aux-'));
  t.after(()=>fs.rmSync(root,{recursive:true,force:true}));
  const profile = new Map([['model','test-no-ple-Q4_K_M.gguf']]);
  assert.equal(tuning.checkFiles(root,profile).code,'model_extra_shard_required');
  profile.set('shard','weights.gguf');
  assert.equal(tuning.checkFiles(root,profile).code,'model_auxiliary_file_missing');
  fs.writeFileSync(path.join(root,'weights.gguf'),'GGUF');
  profile.set('spec-type','draft-simple');
  assert.equal(tuning.checkFiles(root,profile).code,'model_draft_required');
  profile.set('spec-draft-model','weights.gguf');
  assert.equal(tuning.checkFiles(root,profile),null);
});

test('uses the changed Windows reserve from the next load without restarting',async t=>{
  const root = fs.mkdtempSync(path.join(os.tmpdir(),'nms-ram-'));
  t.after(()=>fs.rmSync(root,{recursive:true,force:true}));
  fs.mkdirSync(path.join(root,'config'));
  const profile = new Map();
  const file = path.join(root,'config','memory-policy.json');
  const check = () => checkBudget(root,profile,()=>({host:2000,load:5000}),()=>8000,true);
  assert.equal(await check(),5000);
  fs.writeFileSync(file,JSON.stringify({ramReserveMiB:4096}));
  await assert.rejects(check,error=>error.code==='insufficient_shared_ram' && error.details.reserveMiB===4096);
});
