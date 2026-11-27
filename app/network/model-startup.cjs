'use strict';
// Computes the next startup preset without touching any model data.
function validateConfig(config){
 if(!config||typeof config.loadLastModel!=='boolean'||![0,5,15,30,60,120].includes(config.idleMinutes)||Object.keys(config).some(k=>!['loadLastModel','idleMinutes'].includes(k)))throw Error('Ungültige Modelleinstellungen.');
}
function validateId(value){return typeof value==='string'&&value.length>0&&value.length<=160&&!/[\x00-\x1f\x7f\[\]]/.test(value)}
function preparePreset(text, config, last){
 validateConfig(config);if(typeof text!=='string')throw Error('Profilkonfiguration ungültig.');
 const newline=text.includes('\r\n')?'\r\n':'\n';const lines=text.split(/\r?\n/);const sections=[];let current=null;let legacy=null;
 for(let i=0;i<lines.length;i++){
  const line=lines[i].trim();if(!line||line.startsWith('#')||line.startsWith(';'))continue;
  const match=line.match(/^\[([^\]]+)\]$/);
  if(match){if(current)current.end=i;const id=match[1];if(id==='*'){current=null;continue}if(!validateId(id)||sections.some(s=>s.id.toLowerCase()===id.toLowerCase()))throw Error('Profil-ID ist ungültig oder doppelt.');current={id,start:i,end:lines.length,option:-1};sections.push(current);continue}
  if(/^load-on-startup\s*=/i.test(line)){
   if(!current)throw Error('Startoption außerhalb eines Profils.');
   const option=lines[i].match(/^(\s*load-on-startup\s*=\s*)(true|false)(\s*(?:[;#].*)?)$/i);
   if(!option||current.option!==-1)throw Error('Ungültige oder doppelte Startoption.');current.option=i;
   if(option[2].toLowerCase()==='true'){if(legacy!==null)throw Error('Mehrere Startmodelle konfiguriert.');legacy=current.id}
  }
 }
 if(last!==null&&!validateId(last))throw Error('Zuletzt geladenes Modell ist ungültig.');
 const selected=config.loadLastModel?(last===null?legacy:(sections.find(s=>s.id===last)?.id??null)):null;
 // Insert missing settings from the bottom so stored line indices remain valid.
 for(const section of [...sections].reverse()){
  const enabled=section.id===selected;
  if(section.option!==-1){lines[section.option]=lines[section.option].replace(/^(\s*load-on-startup\s*=\s*)(true|false)/i,(_,prefix)=>prefix+(enabled?'true':'false'))}
  else if(enabled){lines.splice(section.end,0,'load-on-startup = true')}
 }
 return {text:lines.join(newline),selected,idleSeconds:config.idleMinutes*60};
}
async function applyStartup(preset,settingsFile,lastFile){
 const fs=require('node:fs'),path=require('node:path'),{randomUUID}=require('node:crypto');
 const config=JSON.parse(fs.readFileSync(settingsFile,'utf8'));validateConfig(config);
 let last=null;try{const value=JSON.parse(fs.readFileSync(lastFile,'utf8'));if(!validateId(value.model))throw Error('Ungültige letzte Modell-ID.');last=value.model}catch(e){if(e.code!=='ENOENT')throw e}
 const original=fs.readFileSync(preset,'utf8');let prepared=preparePreset(original,config,last);
 if(prepared.selected){
  const {profilesWithBudgets,checkBudget}=require('./model-memory.cjs');
  const profile=profilesWithBudgets(original).get(prepared.selected.toLowerCase());
  try {await checkBudget(path.dirname(path.dirname(preset)),profile);}
  catch(error){
   if(last===null) require('./model-tracker.cjs').makeRecorder(path.dirname(preset))(prepared.selected);
   console.error('Startprofil übersprungen: '+error.message);
   prepared=preparePreset(original,{...config,loadLastModel:false},last);
  }
 }
 if(prepared.text!==original){
  const suffix=randomUUID(),directory=path.dirname(preset);
  const backup=path.join(directory,'models.ini.nms-startup-backup-'+suffix),temp=path.join(directory,'.nms-startup-'+suffix+'.tmp');
  fs.copyFileSync(preset,backup,fs.constants.COPYFILE_EXCL);
  const fd=fs.openSync(temp,'wx',0o600);try{fs.writeFileSync(fd,prepared.text,'utf8');fs.fsyncSync(fd)}finally{fs.closeSync(fd)}
  if(fs.readFileSync(preset,'utf8')!==original)throw Error('Profilkonfiguration wurde während des Starts geändert.');
  fs.renameSync(temp,preset);
 }
 return prepared;
}
if(require.main===module){
 try{if(process.argv[2]==='--remember'){require('./model-tracker.cjs').makeRecorder(process.argv[3])(process.env.NMS_LAST_MODEL)}else{applyStartup(process.argv[2],process.argv[3],process.argv[4]).then(result=>process.stdout.write(String(result.idleSeconds))).catch(e=>{console.error('Modellstart: '+e.message);process.exitCode=1})}}
 catch(e){console.error('Modellstart: '+e.message);process.exitCode=1}
}
module.exports={validateConfig,preparePreset,applyStartup};
