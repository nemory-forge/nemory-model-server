use crate::{hub,launcher,package,profiles,server_snapshot,OperationGuard};
use serde::{Deserialize,Serialize};
use std::{collections::HashSet,fs,path::{Path,PathBuf},time::{Duration,SystemTime,UNIX_EPOCH}};

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct RemovalPlan{model_path:String,profiles:Vec<String>,files:Vec<String>}

fn same(a:&Path,b:&Path)->bool{a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())}
fn safe_file(path:&Path,root:&Path)->Result<PathBuf,String>{
 let meta=fs::symlink_metadata(path).map_err(|_|format!("Datei nicht lesbar: {}",path.display()))?;
 if !meta.file_type().is_file()||meta.file_type().is_symlink(){return Err(format!("Keine reguläre Datei: {}",path.display()))}
 let file=dunce::canonicalize(path).map_err(|_|"Dateipfad nicht auflösbar.")?;
 if !file.starts_with(root)||same(&file,root){return Err("Datei liegt außerhalb des gewählten Modellordners.".into())}Ok(file)
}
fn sections(text:&str)->Result<Vec<(Option<String>,String)>,String>{
 let mut result:Vec<(Option<String>,String)>=vec![(None,String::new())];
 let mut names=HashSet::new();
 for line in text.split_inclusive('\n'){
  let t=line.trim();
  if t.starts_with('['){let name=t.strip_prefix('[').and_then(|v|v.strip_suffix(']')).ok_or("Ungültige Profilkonfiguration.")?;
   if name.is_empty()||!names.insert(name.to_ascii_lowercase()){return Err("Profilkonfiguration enthält ungültige oder doppelte Profile.".into())}
   result.push((Some(name.to_owned()),String::new()));}
  result.last_mut().unwrap().1.push_str(line);
 }
 Ok(result)
}
fn section_model(section:&str)->Result<Option<String>,String>{
 let mut value=None;
 for line in section.lines(){let t=line.trim();if t.starts_with(['#',';','[']){continue}
  if let Some((key,v))=t.split_once('='){if key.trim().eq_ignore_ascii_case("model"){
   if value.is_some(){return Err("Ein Profil enthält mehrere Modelldateien.".into())}
   value=Some(v.trim().to_owned());
  }}
 }Ok(value)
}
fn make_plan(text:&str,root:&Path,id:&str)->Result<(RemovalPlan,String),String>{
 let root=dunce::canonicalize(root).map_err(|_|"Modellordner nicht erreichbar.")?;
 if !root.is_dir(){return Err("Modellordner ist kein Verzeichnis.".into())}
 let parts=sections(text)?;
 let selected=parts.iter().find(|(name,_)|name.as_deref().is_some_and(|n|n.eq_ignore_ascii_case(id))).ok_or("Das Modellprofil wurde nicht gefunden.")?;
 let model=section_model(&selected.1)?.ok_or("Das Profil enthält keine Modelldatei.")?;
 let model_path=Path::new(&model);if !model_path.is_absolute()||!model.to_ascii_lowercase().ends_with(".gguf"){return Err("Modelldatei muss ein absoluter GGUF-Pfad sein.".into())}
 let main=safe_file(model_path,&root)?;
 let mut ids=Vec::new();let mut updated=String::new();
 for (name,section) in parts{
  let matches=if let Some(path)=section_model(&section)?{let resolved=dunce::canonicalize(&path).map_err(|_|format!("Ein Profil verweist auf eine nicht lesbare Modelldatei: {path}. Bitte zuerst prüfen."))?;same(&resolved,&main)}else{false};
  if matches {ids.push(name.ok_or("Modelldatei außerhalb eines Profils ist nicht unterstützt.")?)}else{updated.push_str(&section)}
 }
 if ids.is_empty(){return Err("Keine zugehörigen Profile gefunden.".into())}
 let mut files=vec![main.clone()];
 let filename=main.file_name().and_then(|v|v.to_str()).ok_or("Ungültiger Dateiname.")?;
 if let Some((left,right))=filename.rsplit_once("-of-"){
  let (prefix,index)=left.rsplit_once('-').ok_or("Ungültiger Dateiteilname.")?;
  let count=right.strip_suffix(".gguf").or_else(||right.strip_suffix(".GGUF")).and_then(|s|s.parse::<u32>().ok()).ok_or("Ungültige Dateiteilanzahl.")?;
  if index!="00001"||!(2..=256).contains(&count){return Err("Mehrteiliges Modell ist nicht eindeutig.".into())}
  let ext=if right.ends_with(".GGUF"){"GGUF"}else{"gguf"};
  for n in 2..=count {let part=main.with_file_name(format!("{prefix}-{n:05}-of-{count:05}.{ext}"));files.push(safe_file(&part,&root)?)}
 }
 for (name,section) in sections(text)?{
  if name.as_ref().is_some_and(|n|ids.iter().any(|id|id.eq_ignore_ascii_case(n))){continue}
  for line in section.lines(){let t=line.trim();if t.starts_with(['#',';','[']){continue}if let Some((key,value))=t.split_once('='){
   if key.trim().eq_ignore_ascii_case("model")||key.trim().eq_ignore_ascii_case("mmproj"){
    if let Ok(reference)=dunce::canonicalize(value.trim()){if files.iter().any(|f|same(f,&reference)){return Err(format!("Eine zu löschende Datei wird noch von Profil {} verwendet.",name.as_deref().unwrap_or("(global)")))}}
   }
  }}
 }
 let mut ancillary=Vec::new();for file in &files {let name=file.file_name().and_then(|v|v.to_str()).ok_or("Ungültiger Dateiname.")?;
  for suffix in [".nms-info.json",".nms-auto.json"]{let sidecar=file.with_file_name(format!("{name}{suffix}"));if sidecar.exists(){ancillary.push(safe_file(&sidecar,&root)?);}}
 }files.extend(ancillary);
 Ok((RemovalPlan{model_path:main.to_string_lossy().into_owned(),profiles:ids,files:files.iter().map(|p|p.to_string_lossy().into_owned()).collect()},updated))
}
#[tauri::command]
pub fn prepare_model_removal(server_root:String,model_root:String,id:String)->Result<RemovalPlan,String>{
 let text=fs::read_to_string(Path::new(&server_root).join("config/models.ini")).map_err(|_|"Profilkonfiguration nicht lesbar.")?;
 Ok(make_plan(&text,Path::new(&model_root),&id)?.0)
}
fn restore_files(staged:&[(PathBuf,PathBuf)])->bool{let mut ok=true;for (from,to) in staged.iter().rev(){if fs::rename(to,from).is_err(){ok=false}}ok}
#[tauri::command]
pub async fn remove_model(server_root:String,model_root:String,id:String,expected:RemovalPlan)->Result<String,String>{
 let _guard=OperationGuard::acquire()?;
 for state in [hub::download_status(),package::package_status()].into_iter().flatten(){if state["status"].as_str().is_some_and(|s|matches!(s,"preparing"|"downloading"|"verifying"|"registering"|"pausing"|"cancelling")){return Err("Bitte den laufenden Download zuerst abschließen oder pausieren.".into())}}
 profiles::ensure_idle(&server_root).await?;
 let config=Path::new(&server_root).join("config/models.ini");let old=fs::read(&config).map_err(|_|"Profilkonfiguration nicht lesbar.")?;
 let text=std::str::from_utf8(&old).map_err(|_|"Profilkonfiguration ist nicht UTF-8.")?;let (actual,updated)=make_plan(text,Path::new(&model_root),&id)?;
 if actual!=expected{return Err("Modell oder Profilzuordnung hat sich geändert. Bitte den Löschvorgang erneut öffnen.".into())}
 let stamp=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|"Systemzeit ungültig.")?.as_nanos();
 let backup=config.with_file_name(format!("models.ini.nms-backup-{stamp}"));fs::write(&backup,&old).map_err(|_|"Profilsicherung konnte nicht erstellt werden.")?;
 let staged_config=config.with_file_name(format!("models.ini.nms-new-{stamp}"));fs::write(&staged_config,updated.as_bytes()).map_err(|_|"Profiländerung konnte nicht vorbereitet werden.")?;
 let root=server_root.clone();let original=old.clone();let conf=config.clone();let plan=actual.clone();
 let staged=tauri::async_runtime::spawn_blocking(move||->Result<Vec<(PathBuf,PathBuf)>,String>{
  if fs::read(&conf).ok().as_deref()!=Some(original.as_slice()){return Err("Profilkonfiguration wurde zwischenzeitlich geändert.".into())}
  launcher(&root,"stop")?;
  if fs::read(&conf).ok().as_deref()!=Some(original.as_slice()){let _=launcher(&root,"start");return Err("Profilkonfiguration wurde zwischenzeitlich geändert; Serverneustart versucht.".into())}
  let mut moved=Vec::new();
  for f in &plan.files{let from=PathBuf::from(f);let name=from.file_name().unwrap().to_string_lossy();let to=from.with_file_name(format!("{name}.nms-removing-{stamp}"));
   if to.exists()||fs::rename(&from,&to).is_err(){let restored=restore_files(&moved);let restart=launcher(&root,"start").is_ok();return Err(format!("Datei konnte nicht vorbereitet werden. Wiederherstellung: {}, Serverstart: {}.",if restored{"erfolgreich"}else{"fehlgeschlagen"},if restart{"erfolgreich"}else{"fehlgeschlagen"}))}moved.push((from,to));
  }
  if fs::rename(&staged_config,&conf).is_err()||launcher(&root,"start").is_err(){let _=launcher(&root,"stop");let restored=restore_files(&moved);let config_ok=fs::write(&conf,&original).is_ok();let restart=launcher(&root,"start").is_ok();return Err(format!("Server konnte mit der Änderung nicht gestartet werden. Wiederherstellung: {}, Serverstart: {}.",if restored&&config_ok{"erfolgreich"}else{"fehlgeschlagen; Sicherung prüfen"},if restart{"erfolgreich"}else{"fehlgeschlagen"}))}
  Ok(moved)
 }).await.map_err(|_|"Löschvorgang konnte nicht abgeschlossen werden.")??;
 let mut verified=false;for _ in 0..15 {if let Ok(s)=server_snapshot(server_root.clone()).await{if s["routerAvailable"]==true&&s["profiles"].as_array().is_some_and(|p|actual.profiles.iter().all(|id|!p.iter().any(|v|v["id"].as_str().is_some_and(|n|n.eq_ignore_ascii_case(id))))){verified=true;break}}tokio::time::sleep(Duration::from_secs(1)).await;}
 if !verified {let root=server_root.clone();let conf=config.clone();let files=staged.clone();let old2=old.clone();let result=tauri::async_runtime::spawn_blocking(move||{let stopped=launcher(&root,"stop").is_ok();let files_ok=restore_files(&files);let config_ok=fs::write(&conf,old2).is_ok();let started=launcher(&root,"start").is_ok();stopped&&files_ok&&config_ok&&started}).await.unwrap_or(false);return Err(format!("Entfernung konnte nicht über die API bestätigt werden. Wiederherstellung: {}.",if result{"erfolgreich"}else{"fehlgeschlagen; Sicherung prüfen"}))}
 let mut failed=Vec::new();for (_,temporary) in &staged{if fs::remove_file(temporary).is_err(){failed.push(temporary.display().to_string())}}
 if !failed.is_empty(){return Err(format!("Profile entfernt, aber diese zwischengespeicherten Dateien konnten nicht gelöscht werden: {}",failed.join(", ")))}
 Ok(format!("Modell und {} zugehörige Profile entfernt. Vision-Zusatzdateien bleiben erhalten.",actual.profiles.len()))
}

#[cfg(test)] mod tests{
 use super::*;
 #[test] fn plan_includes_all_profiles_and_shards_but_not_other_models_or_projectors(){
  let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let dir=base.join(format!("removal-plan-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();
  let part1=dir.join("model-00001-of-00002.gguf");let part2=dir.join("model-00002-of-00002.gguf");let other=dir.join("other.gguf");let vision=dir.join("mmproj.gguf");let side=dir.join("model-00001-of-00002.gguf.nms-info.json");
  for f in [&part1,&part2,&other,&vision,&side]{fs::write(f,b"test").unwrap()}
  let ini=format!("version=1\n[a-8k]\nmodel = {}\nmmproj = {}\n[b-16k]\nmodel = {}\n[c]\nmodel = {}\n",part1.display(),vision.display(),part1.display(),other.display());
  let (plan,updated)=make_plan(&ini,&dir,"a-8k").unwrap();assert_eq!(plan.profiles,vec!["a-8k","b-16k"]);assert_eq!(plan.files.len(),3);assert!(!plan.files.iter().any(|p|p.ends_with("other.gguf")||p.ends_with("mmproj.gguf")));assert!(!updated.contains("[a-8k]"));assert!(!updated.contains("[b-16k]"));assert!(updated.contains("[c]"));
  let shared=ini.replace("[c]\n",&format!("[c]\nmmproj = {}\n",part2.display()));assert!(make_plan(&shared,&dir,"a-8k").is_err());
  assert!(make_plan(&ini,&dir.join("not-found"),"a-8k").is_err());assert!(make_plan(&ini,&dir,"unknown").is_err());
  for f in [&part1,&part2,&other,&vision,&side]{fs::remove_file(f).unwrap()}fs::remove_dir(dir).unwrap();
 }
 #[test] #[ignore="reads the existing Windows Qwen configuration without changing it"]
 fn live_preview_identifies_shared_qwen_profiles_without_deleting(){
  let plan=prepare_model_removal(r"D:\AI\Server".into(),r"D:\AI\Models".into(),"qwen3.8-27b-8k".into()).unwrap();
  assert!(plan.profiles.iter().any(|p|p=="qwen3.8-27b-8k"));assert!(plan.profiles.iter().any(|p|p=="qwen3.8-27b-16k"));assert!(Path::new(&plan.model_path).is_file());
 }
 #[test] #[ignore="starts an isolated test router and deletes only its test model files"]
 fn isolated_router_removes_shared_model_and_leaves_other_files(){
  let port=12773;drop(std::net::TcpListener::bind(("127.0.0.1",port)).expect("Testport belegt"));
  let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let dir=base.join(format!("isolated-removal-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(dir.join("config")).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=crate::launcher(&self.0.to_string_lossy(),"stop");let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");if let (Ok(base),Ok(dir))=(dunce::canonicalize(base),dunce::canonicalize(&self.0)){if dir.parent()==Some(base.as_path())&&dir.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.starts_with("isolated-removal-")){let _=fs::remove_dir_all(dir);}}}}
  let _cleanup=Cleanup(dir.clone());let target=dir.join("delete.gguf");let keep=dir.join("keep.gguf");let vision=dir.join("mmproj.gguf");let info=dir.join("delete.gguf.nms-info.json");for f in [&target,&keep,&vision,&info]{fs::write(f,b"GGUFtest").unwrap()}
  fs::write(dir.join("config/api-network.json"),serde_json::json!({"localEnabled":false,"lanEnabled":false,"lanAddress":"127.0.0.1","httpPort":12771,"httpsPort":12772,"internalPort":port}).to_string()).unwrap();
  fs::write(dir.join("config/server-access.json"),r#"{"apiKeyEnabled":false}"#).unwrap();
  let ini=format!("version = 1\n[a-8k]\nmodel = {}\nctx-size = 1024\nn-gpu-layers = 0\nparallel = 1\nload-on-startup = false\n[b-16k]\nmodel = {}\nctx-size = 2048\nn-gpu-layers = 0\nparallel = 1\nload-on-startup = false\n[keep-8k]\nmodel = {}\nctx-size = 1024\nn-gpu-layers = 0\nparallel = 1\nload-on-startup = false\n",target.display(),target.display(),keep.display());fs::write(dir.join("config/models.ini"),ini).unwrap();
  let script=r#"param([string]$Action)
$ErrorActionPreference='Stop'
$pidFile=Join-Path $PSScriptRoot 'config\router.pid'
if($Action -eq 'stop') { if(Test-Path -LiteralPath $pidFile) { $testPid=[int](Get-Content -LiteralPath $pidFile -Raw); $p=Get-CimInstance Win32_Process -Filter "ProcessId=$testPid"; if($p -and $p.CommandLine.Contains($PSScriptRoot) -and $p.Name -eq 'llama-server.exe') {Stop-Process -Id $testPid -Force; Wait-Process -Id $testPid -ErrorAction SilentlyContinue -Timeout 10}; Remove-Item -LiteralPath $pidFile -Force }; exit 0 }
$failNext=Join-Path $PSScriptRoot 'fail-next-start'
if(Test-Path -LiteralPath $failNext) {Remove-Item -LiteralPath $failNext -Force; exit 1}
$ini=Join-Path $PSScriptRoot 'config\models.ini'
$args=@('--host','127.0.0.1','--port','12773','--models-preset',('"'+$ini+'"'),'--models-max','1','--no-webui')
$p=Start-Process -FilePath 'D:\AI\Server\bin\llama-server.exe' -ArgumentList $args -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $PSScriptRoot 'router-out.log') -RedirectStandardError (Join-Path $PSScriptRoot 'router-error.log')
Set-Content -LiteralPath $pidFile -Value $p.Id
for($i=0;$i -lt 120;$i++){try {$r=Invoke-WebRequest -Uri 'http://127.0.0.1:12773/health' -TimeoutSec 1 -UseBasicParsing;if($r.StatusCode -eq 200){exit 0}}catch{}; Start-Sleep -Milliseconds 250};exit 1
"#;fs::write(dir.join("launcher.ps1"),script).unwrap();let root=dir.to_string_lossy().into_owned();crate::launcher(&root,"start").unwrap();
  tauri::async_runtime::block_on(async{let plan=prepare_model_removal(root.clone(),root.clone(),"a-8k".into()).unwrap();assert_eq!(plan.profiles.len(),2);
   fs::write(dir.join("fail-next-start"),b"test").unwrap();let failure=remove_model(root.clone(),root.clone(),"a-8k".into(),plan.clone()).await.unwrap_err();assert!(failure.contains("Wiederherstellung: erfolgreich"),"{failure}");assert!(target.exists());assert!(info.exists());assert!(fs::read_to_string(dir.join("config/models.ini")).unwrap().contains("[a-8k]"));
   remove_model(root.clone(),root.clone(),"a-8k".into(),plan).await.unwrap();assert!(!target.exists());assert!(!info.exists());assert!(keep.exists());assert!(vision.exists());let s=server_snapshot(root.clone()).await.unwrap();assert!(s["profiles"].as_array().unwrap().iter().any(|p|p["id"]=="keep-8k"));});
 }
}
