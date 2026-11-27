'use strict';
const test=require('node:test');const assert=require('node:assert/strict');
const {preparePreset,applyStartup}=require('./model-startup.cjs');
const fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const initial='version = 1\r\n[a]\r\nmodel = a.gguf\r\nload-on-startup = true # Kommentar\r\n[b]\r\nmodel = b.gguf\r\n';
test('loads the last actual profile and preserves all other settings',()=>{
 const out=preparePreset(initial,{loadLastModel:true,idleMinutes:15},'b');
 assert.equal(out.selected,'b');assert.equal(out.idleSeconds,900);
 assert.match(out.text,/load-on-startup = false # Kommentar/);assert.match(out.text,/\[b\][\s\S]*load-on-startup = true/);
 assert.match(out.text,/model = a.gguf/);assert.match(out.text,/model = b.gguf/);
});
test('supports never loading, legacy fallback and a missing previous model',()=>{
 assert.equal(preparePreset(initial,{loadLastModel:false,idleMinutes:0},'b').selected,null);
 assert.equal(preparePreset(initial,{loadLastModel:true,idleMinutes:0},null).selected,'a');
 const missing=preparePreset(initial,{loadLastModel:true,idleMinutes:0},'deleted');assert.equal(missing.selected,null);assert.doesNotMatch(missing.text,/load-on-startup = true/);
});
test('inserts before the next global section and rejects unsafe input',()=>{
 const input='[a]\nmodel = a.gguf\n[*]\nctx-size = 512\n[b]\nmodel = b.gguf\n';
 const out=preparePreset(input,{loadLastModel:true,idleMinutes:5},'a').text;
 assert.match(out,/\[a\][\s\S]*load-on-startup = true\n\[\*\]/);
 assert.throws(()=>preparePreset('[a]\n[a]\n',{loadLastModel:true,idleMinutes:5},'a'));
 assert.throws(()=>preparePreset(initial,{loadLastModel:true,idleMinutes:7},'a'));
 assert.throws(()=>preparePreset(initial,{loadLastModel:true,idleMinutes:5},'bad\nname'));
});
test('safely updates a temporary preset and keeps a copy of its previous content',async()=>{
 const root=fs.mkdtempSync(path.join(os.tmpdir(),'nms-startup-test-'));const preset=path.join(root,'models.ini'),settings=path.join(root,'settings.json'),last=path.join(root,'last.json');
 try{
  fs.writeFileSync(preset,initial);fs.writeFileSync(settings,JSON.stringify({loadLastModel:true,idleMinutes:30}));fs.writeFileSync(last,JSON.stringify({model:'b'}));
  const result=await applyStartup(preset,settings,last);assert.equal(result.selected,'b');assert.equal(result.idleSeconds,1800);
  const backup=fs.readdirSync(root).find(name=>name.startsWith('models.ini.nms-startup-backup-'));assert.ok(backup);assert.equal(fs.readFileSync(path.join(root,backup),'utf8'),initial);
  const after=fs.readFileSync(preset,'utf8');assert.match(after,/\[b\][\s\S]*load-on-startup = true/);
  assert.equal((await applyStartup(preset,settings,last)).selected,'b');assert.equal(fs.readdirSync(root).filter(name=>name.startsWith('models.ini.nms-startup-backup-')).length,1);
  fs.unlinkSync(path.join(root,backup));
 }finally{for(const file of [preset,settings,last])if(fs.existsSync(file))fs.unlinkSync(file);fs.rmdirSync(root)}
});
