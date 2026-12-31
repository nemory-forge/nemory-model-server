//! Read-only prototype for a single, reviewable bulk model import.
use std::{collections::HashSet, fs, io::Write, path::{Path,PathBuf}};
use sha2::{Digest,Sha256};
use serde::{Deserialize,Serialize};
use crate::{hub,profiles};

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub(crate) struct PlannedModel {
    pub path:String, pub id:String, pub type_unknown:bool,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub extra_shard:Option<String>,
}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub(crate) struct SkippedModel { pub path:String, pub reason:String }
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub(crate) struct BulkPlan { pub add:Vec<PlannedModel>, pub skipped:Vec<SkippedModel> }

fn normalized(path:&Path)->String {path.to_string_lossy().replace('/',"\\").to_lowercase()}
fn existing_paths(text:&str)->HashSet<String>{
 let mut paths=HashSet::new();let mut section=false;
 for raw in text.lines(){let line=raw.trim();if line.starts_with(['#',';']){continue}
  if line.starts_with('[')&&line.ends_with(']'){section=true;continue}
  if !section{continue}if let Some((key,value))=line.split_once('='){if key.trim().eq_ignore_ascii_case("model"){
   let value=value.trim().trim_matches('"');if let Ok(path)=dunce::canonicalize(value){paths.insert(normalized(&path));}
  }}
 }paths
}

/// The plan is not proof that a model will load or that unknown tasks support chat.
pub(crate) fn plan(original:&str, model_root:&Path)->Result<BulkPlan,String>{
 let root=dunce::canonicalize(model_root).map_err(|_|"Modellordner nicht lesbar.")?;
 if !root.is_dir(){return Err("Modellordner existiert nicht.".into())}
 let files=hub::scan_model_files_sync(root.to_string_lossy().into_owned())?;
 let mut configured=existing_paths(original);let mut seen=HashSet::new();let mut updated=original.to_owned();
 let mut add=Vec::new();let mut skipped=Vec::new();
 for item in files {
  let source=item["path"].as_str().ok_or("Modellpfad ist ungültig.")?;
  let reject=|why:String|SkippedModel{path:source.to_owned(),reason:why};
  if item["infoError"].as_bool()==Some(true){skipped.push(reject("Modellinformationen sind beschädigt.".into()));continue}
  if item["role"].as_str().is_some_and(|role| !matches!(role,"main"|"splitPart")) {
      skipped.push(reject("Zusatzdatei, kein eigenständiges Modell.".into()));
      continue;
  }
  if item["registered"]==true {
      skipped.push(reject("Registriertes Paket bitte einzeln mit einer Laufzeit auswählen.".into()));
      continue;
  }
  let candidate=match profiles::auto_candidate(source){Ok(Some(p))=>p,Ok(None)=>{skipped.push(reject("Zusatzdatei, kein eigenständiges Modell.".into()));continue},Err(e)=>{skipped.push(reject(e));continue}};
  let candidate_path=PathBuf::from(&candidate);
  let path=match dunce::canonicalize(&candidate_path){Ok(p)=>p,Err(_)=>{skipped.push(reject("Der erste Modellteil fehlt.".into()));continue}};
  let key=normalized(&path);if !seen.insert(key.clone()){continue}
  if !path.starts_with(&root)||!path.is_file(){skipped.push(reject("Datei liegt außerhalb des Modellordners.".into()));continue}
  if candidate.contains(['\r','\n','#',';']){skipped.push(reject("Dateipfad enthält für das Profil ungeeignete Zeichen.".into()));continue}
  if configured.contains(&key){skipped.push(reject("Bereits als Profil vorhanden.".into()));continue}
  if profiles::requires_external_weights(&candidate){skipped.push(reject("Dieses Modell benötigt eine externe PLE-GGUF-Datei.".into()));continue}
  // Every resolved shard must remain within the selected directory; do not
  // follow a secondary shard that redirects elsewhere.
  let filename=path.file_name().and_then(|s|s.to_str()).ok_or("Ungültiger Modellname.")?;
  if !crate::model_package_recipe::ista_local(&path) {
   let parts = match crate::model_package_recipe::split_parts(filename) {
    Ok(parts) => parts,
    Err(error) => {skipped.push(reject(error));continue}
   };
   if parts.iter().flatten().any(|part| {
    dunce::canonicalize(path.with_file_name(part)).is_ok_and(|part| !part.starts_with(&root))
   }) {
    skipped.push(reject("Ein Modellteil liegt außerhalb des Modellordners.".into()));continue
   }
  }
  if let Err(e)=profiles::validate_shards(&candidate).and_then(|_|profiles::validate_gguf(&candidate)).and_then(|_|crate::gguf_metadata::read_metadata(&path).map(|_|())).and_then(|_|hub::check_manual_chat(&path)){skipped.push(reject(e));continue}
  let extra_shard=match crate::model_package_recipe::resolve_external_ple(&root,&path,None,None) {
   Ok(shard)=>shard,
   Err(error)=>{skipped.push(reject(error));continue}
  };
  let base=profiles::profile_base(&candidate);let mut id=base.clone();let mut suffix=2;
  loop {match profiles::appended(&updated,&id,8192,&candidate,None){Ok(next)=>{updated=next;break},Err(e) if e.contains("existiert bereits")=>{id=format!("{base}-{suffix}");suffix+=1;if suffix>999{return Err("Keine freie Modell-ID gefunden.".into())}},Err(e)=>{skipped.push(reject(e));id.clear();break}}}
  if id.is_empty(){continue}configured.insert(key);
  add.push(PlannedModel{path:candidate,id,type_unknown:item["modelTask"].is_null(),extra_shard});
 }
 Ok(BulkPlan{add,skipped})
}

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase",deny_unknown_fields)]
pub(crate) struct BulkPreview { pub config_sha256:String, pub plan:BulkPlan }

fn preview(root:&Path,models:&Path)->Result<BulkPreview,String>{
 let bytes=fs::read(root.join("config/models.ini")).map_err(|_|"Profilkonfiguration ist nicht lesbar.")?;
 let text=std::str::from_utf8(&bytes).map_err(|_|"Profilkonfiguration ist nicht UTF-8.")?;
 let digest=Sha256::digest(&bytes).iter().map(|b|format!("{b:02x}")).collect();
 Ok(BulkPreview{config_sha256:digest,plan:plan(text,models)?})
}

#[tauri::command]
pub(crate) async fn preview_bulk_models(server_root:String,model_root:String)->Result<BulkPreview,String>{
 tauri::async_runtime::spawn_blocking(move||preview(Path::new(&server_root),Path::new(&model_root))).await.map_err(|_|"Modellprüfung konnte nicht abgeschlossen werden.")?
}

/// Replace a checked profile configuration once, keeping an explicit backup.
pub(crate) fn commit_config(file:&Path,old:&[u8],updated:&[u8])->Result<(),String>{
 if fs::read(file).map_err(|_|"Profilkonfiguration ist nicht lesbar.")?!=old{return Err("Die Profilkonfiguration wurde geändert. Bitte erneut prüfen.".into())}
 let mut random=[0u8;16];getrandom::fill(&mut random).map_err(|_|"Sicherungsname konnte nicht erzeugt werden.")?;
 let suffix=random.iter().map(|b|format!("{b:02x}")).collect::<String>();
 let backup=file.with_file_name(format!("models.ini.nms-backup-{suffix}"));
 let stage=file.with_file_name(format!("models.ini.nms-new-{suffix}"));
 let mut b=fs::OpenOptions::new().write(true).create_new(true).open(&backup).map_err(|_|"Profilsicherung konnte nicht angelegt werden.")?;
 b.write_all(old).and_then(|_|b.sync_all()).map_err(|_|"Profilsicherung konnte nicht geschrieben werden.")?;drop(b);
 let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&stage).map_err(|_|"Neue Profile konnten nicht vorbereitet werden.")?;
 f.write_all(updated).and_then(|_|f.sync_all()).map_err(|_|"Neue Profile konnten nicht geschrieben werden.")?;drop(f);
 if fs::read(file).map_err(|_|"Profilkonfiguration ist nicht lesbar.")?!=old{return Err("Die Profilkonfiguration wurde geändert. Bitte erneut prüfen.".into())}
 fs::rename(stage,file).map_err(|_|"Neue Profile konnten nicht übernommen werden.")?;Ok(())
}

#[tauri::command]
pub(crate) async fn add_bulk_models(server_root:String,model_root:String,expected:BulkPreview)->Result<String,String>{
 let _guard=crate::OperationGuard::acquire()?;
 if crate::tray::active_download(){return Err("Bitte den laufenden Download zuerst abschließen oder pausieren.".into())}
 let ownership=crate::ownership::check(server_root.clone()).await?;
 if let Some(conflict)=ownership.conflict {return Err(conflict)}
 let root=Path::new(&server_root);let models=Path::new(&model_root);
 let current=preview(root,models)?;
 if current!=expected{return Err("Modellordner oder Profilkonfiguration haben sich geändert. Bitte erneut prüfen.".into())}
 if current.plan.add.is_empty(){return Ok("Keine weiteren geeigneten Modelle gefunden.".into())}
 let file=root.join("config/models.ini");let old=fs::read(&file).map_err(|_|"Profilkonfiguration ist nicht lesbar.")?;
 let digest:String=Sha256::digest(&old).iter().map(|b|format!("{b:02x}")).collect();
 if digest!=expected.config_sha256{return Err("Profilkonfiguration wurde geändert. Bitte erneut prüfen.".into())}
 let mut updated=std::str::from_utf8(&old).map_err(|_|"Profilkonfiguration ist nicht UTF-8.")?.to_owned();
 for item in &current.plan.add {
     if crate::model_package_recipe::ista_local(Path::new(&item.path)) {
         let path = PathBuf::from(&item.path);
         tauri::async_runtime::spawn_blocking(move || crate::model_package_recipe::prepare(&path, None))
             .await.map_err(|_| "Paketprüfung konnte nicht abgeschlossen werden.")??;
     }
  updated=profiles::appended(&updated,&item.id,8192,&item.path,None)?;
  if let Some(shard)=&item.extra_shard { updated.push_str(&format!("shard = {shard}\n")); }
 }
 commit_config(&file,&old,updated.as_bytes())?;
 let count=current.plan.add.len();
 if !ownership.router{return Ok(format!("{count} Modelle hinzugefügt. Sie sind nach dem nächsten Serverstart verfügbar."))}
 let ids=current.plan.add.into_iter().map(|item|item.id).collect::<Vec<_>>();
 reload_added_profiles(&server_root,&ids).await?;
 Ok(format!("{count} Modelle hinzugefügt und ohne Serverneustart verfügbar."))
}

pub(crate) async fn reload_added_profiles(server_root:&str,ids:&[String])->Result<(),String>{
 let port=crate::network_control::read(server_root)?.as_ref().map(|n|n.internal_port).unwrap_or(11111);
 let client=crate::client()?;let auth=crate::key(server_root);
 let path=if crate::gpu_runtime::read(Path::new(server_root))?.managed(){"/v1/models?reload=1"}else{"/models?reload=1"};
 let models=crate::get_json(&client,&format!("http://127.0.0.1:{port}{path}"),&auth).await
   .map_err(|_|format!("{} Profile wurden gespeichert, aber der Server konnte sie nicht neu einlesen. Bitte Serverstatus prüfen und gegebenenfalls neu starten.",ids.len()))?;
 let available=models.get("data").and_then(serde_json::Value::as_array).ok_or("Profile gespeichert, aber die aktualisierte Modellliste ist ungültig.")?;
 if ids.iter().any(|id|!available.iter().any(|v|v["id"].as_str()==Some(id))){return Err("Profile gespeichert, aber nicht alle erscheinen in der aktualisierten Modellliste. Bitte Serverstatus prüfen.".into())}
 Ok(())
}
#[cfg(test)] mod tests {
 use super::*;use std::fs;
 #[test] #[ignore="isolated router with CPU model; no changes to the user's server or model file"]
 fn bulk_add_reloads_isolated_router_without_interrupting_stream(){
  use std::{net::TcpListener,process::{Child,Stdio},time::Duration};
  struct Guard(Child);impl Drop for Guard{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
  let source=std::env::var_os("NMS_TEST_BULK_MODEL").map(PathBuf::from)
   .unwrap_or_else(||Path::new(crate::test_paths::MODELS.as_str()).join("Qwen/Qwen2.5-0.5B-Instruct-GGUF/qwen2.5-0.5b-instruct-q4_k_m.gguf"));
  assert!(source.is_file());
  let root=std::env::temp_dir().join(format!("nms-bulk-router-{}-{}",std::process::id(),getrandom::u64().unwrap()));
  fs::create_dir(&root).unwrap();for name in ["config","models","bin"]{fs::create_dir(root.join(name)).unwrap()}
  let bin=std::env::var_os("NMS_TEST_BULK_RUNTIME").map(PathBuf::from)
   .unwrap_or_else(||Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer/payload/bin"));
  for item in fs::read_dir(bin).unwrap(){
   let item=item.unwrap();
   if item.file_type().unwrap().is_file(){
    let destination=root.join("bin").join(item.file_name());
    if fs::hard_link(item.path(),&destination).is_err(){fs::copy(item.path(),destination).unwrap();}
   }
  }
  let candidate=root.join("models/tiny-8k.gguf");fs::copy(&source,&candidate).unwrap();
  let socket=TcpListener::bind("127.0.0.1:0").unwrap();let port=socket.local_addr().unwrap().port();drop(socket);
  fs::write(root.join("launcher.ps1"),"# fixture").unwrap();
  fs::write(root.join("config/server-access.json"),br#"{"apiKeyEnabled":false}"#).unwrap();
  fs::write(root.join("config/api-network.json"),serde_json::json!({"localEnabled":false,"lanEnabled":false,"lanAddress":"192.168.1.1","httpPort":11111,"httpsPort":11112,"internalPort":port}).to_string()).unwrap();
  let config=root.join("config/models.ini");fs::write(&config,format!("version = 1\n[first]\nmodel = {}\nctx-size = 2048\nn-gpu-layers = 0\nload-on-startup = true\n",source.to_string_lossy().replace('\\',"/"))).unwrap();
  let executable=root.join("bin/llama-server.exe");let mut command=crate::background_command(&executable.to_string_lossy());
  command.current_dir(root.join("bin")).args(["--host","127.0.0.1","--port",&port.to_string(),"--models-preset"])
   .arg(&config).args(["--models-max","1","--device","none","--no-webui"])
   .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
  let mut child=Guard(command.spawn().unwrap());fs::write(root.join("config/router.pid"),child.0.id().to_string()).unwrap();
  let root_string=root.to_string_lossy().into_owned();let model_string=root.join("models").to_string_lossy().into_owned();
  tauri::async_runtime::block_on(async{
   let client=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(60)).build().unwrap();let base=format!("http://127.0.0.1:{port}");
   let mut ready=false;for _ in 0..200{if let Ok(v)=crate::get_json(&client,&format!("{base}/v1/models"),&None).await{if v["data"].as_array().is_some_and(|items|items.iter().any(|v|v["id"]=="first"&&v["status"]["value"]=="loaded")){ready=true;break}}tokio::time::sleep(Duration::from_millis(100)).await}assert!(ready);
   let mut stream=client.post(format!("{base}/v1/chat/completions")).json(&serde_json::json!({"model":"first","messages":[{"role":"user","content":"Write a long story"}],"stream":true,"max_tokens":1024,"ignore_eos":true})).send().await.unwrap();
   assert!(stream.status().is_success());assert!(stream.chunk().await.unwrap().is_some());
   let expected=preview(&root,Path::new(&model_string)).unwrap();assert_eq!(expected.plan.add.len(),1);
   let message=add_bulk_models(root_string.clone(),model_string.clone(),expected).await.unwrap();assert!(message.contains("ohne Serverneustart"));
   let models=crate::get_json(&client,&format!("{base}/v1/models"),&None).await.unwrap();
   let rows=models["data"].as_array().unwrap();
   assert!(rows.iter().any(|v|v["id"]=="tiny"));
   assert!(!rows.iter().any(|v|v["id"]=="tiny-8k"));
   assert!(stream.chunk().await.unwrap().is_some());drop(stream);
  });
  assert!(child.0.try_wait().unwrap().is_none());drop(child);
  let actual=dunce::canonicalize(&root).unwrap();assert_eq!(actual.parent(),Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));
  assert!(actual.file_name().unwrap().to_string_lossy().starts_with("nms-bulk-router-"));
  for attempt in 0..30 {
   match fs::remove_dir_all(&actual) {
    Ok(()) => break,
    Err(error) if attempt<29 && (error.kind()==std::io::ErrorKind::PermissionDenied || error.raw_os_error()==Some(32)) => {
     std::thread::sleep(Duration::from_millis(100));
    }
    Err(error) => panic!("Could not remove the isolated router fixture: {error}"),
   }
  }
 } #[test] fn bulk_add_while_server_stopped_does_not_start_it_and_skips_repeats(){
  use std::net::TcpListener;
  let root=std::env::temp_dir().join(format!("nms-bulk-offline-{}-{}",std::process::id(),getrandom::u64().unwrap()));
  fs::create_dir(&root).unwrap();fs::create_dir(root.join("config")).unwrap();fs::create_dir(root.join("models")).unwrap();
  let sockets:Vec<_>=(0..3).map(|_|TcpListener::bind("127.0.0.1:0").unwrap()).collect();let ports:Vec<_>=sockets.iter().map(|s|s.local_addr().unwrap().port()).collect();drop(sockets);
  fs::write(root.join("config/api-network.json"),serde_json::json!({"localEnabled":false,"lanEnabled":false,"lanAddress":"192.168.1.1","httpPort":ports[1],"httpsPort":ports[2],"internalPort":ports[0]}).to_string()).unwrap();
  let config=root.join("config/models.ini");fs::write(&config,"version = 1\n").unwrap();
  let mut fixture=b"GGUF".to_vec();fixture.extend_from_slice(&3u32.to_le_bytes());fixture.extend_from_slice(&0u64.to_le_bytes());fixture.extend_from_slice(&0u64.to_le_bytes());
  let model=root.join("models/local.gguf");fs::write(&model,&fixture).unwrap();
  let expected=preview(&root,&root.join("models")).unwrap();assert_eq!(expected.plan.add.len(),1);
  let result=tauri::async_runtime::block_on(add_bulk_models(root.to_string_lossy().into_owned(),root.join("models").to_string_lossy().into_owned(),expected)).unwrap();
  assert!(result.contains("nächsten Serverstart"));assert!(fs::read_to_string(&config).unwrap().contains("[local]"));
  let repeated=preview(&root,&root.join("models")).unwrap();assert!(repeated.plan.add.is_empty());assert_eq!(fs::read(&model).unwrap(),fixture);
  let backup:Vec<_>=fs::read_dir(root.join("config")).unwrap().map(|v|v.unwrap().path()).filter(|p|p.file_name().unwrap().to_string_lossy().starts_with("models.ini.nms-backup-")).collect();assert_eq!(backup.len(),1);
  fs::remove_file(&backup[0]).unwrap();fs::remove_file(config).unwrap();fs::remove_file(root.join("config/api-network.json")).unwrap();fs::remove_file(model).unwrap();fs::remove_dir(root.join("config")).unwrap();fs::remove_dir(root.join("models")).unwrap();fs::remove_dir(root).unwrap();
 } #[test] fn commits_once_keeps_backup_and_rejects_stale_configuration(){
  let root=std::env::temp_dir().join(format!("nms-bulk-commit-{}-{}",std::process::id(),getrandom::u64().unwrap()));fs::create_dir(&root).unwrap();
  let file=root.join("models.ini");fs::write(&file,b"old").unwrap();
  assert!(commit_config(&file,b"stale",b"incorrect").is_err());assert_eq!(fs::read(&file).unwrap(),b"old");
  commit_config(&file,b"old",b"new").unwrap();assert_eq!(fs::read(&file).unwrap(),b"new");
  let backups:Vec<_>=fs::read_dir(&root).unwrap().map(|e|e.unwrap().path()).filter(|p|p.file_name().unwrap().to_string_lossy().starts_with("models.ini.nms-backup-")).collect();
  assert_eq!(backups.len(),1);assert_eq!(fs::read(&backups[0]).unwrap(),b"old");
  assert!(commit_config(&file,b"old",b"other").is_err());assert_eq!(fs::read(&file).unwrap(),b"new");
  fs::remove_file(&backups[0]).unwrap();fs::remove_file(file).unwrap();fs::remove_dir(root).unwrap();
 } #[test] #[ignore="read-only scan of the existing local model library and configuration"]
 fn plans_existing_library_without_writing(){
  let text=fs::read_to_string(Path::new(crate::test_paths::SERVER.as_str()).join("config/models.ini")).unwrap();
  let result=plan(&text,Path::new(crate::test_paths::MODELS.as_str())).unwrap();
  println!("Nicht zugeordnete Modelle: {}; übersprungene Dateien: {}",result.add.len(),result.skipped.len());
  assert!(result.add.iter().all(|entry|!entry.id.is_empty()));
 } #[test] fn allocates_distinct_ids_and_rejects_truncated_gguf_headers(){
  let root=std::env::temp_dir().join(format!("nms-bulk-ids-{}-{}",std::process::id(),getrandom::u64().unwrap()));
  fs::create_dir(&root).unwrap();let a=root.join("a");let b=root.join("b");fs::create_dir(&a).unwrap();fs::create_dir(&b).unwrap();
  let mut fixture=b"GGUF".to_vec();fixture.extend_from_slice(&3u32.to_le_bytes());fixture.extend_from_slice(&0u64.to_le_bytes());fixture.extend_from_slice(&0u64.to_le_bytes());
  let one=a.join("same.gguf");let two=b.join("same.gguf");let truncated=root.join("truncated.gguf");fs::write(&one,&fixture).unwrap();fs::write(&two,&fixture).unwrap();fs::write(&truncated,b"GGUF").unwrap();
  let result=plan("[same]\nmodel = C:/missing.gguf\n",&root).unwrap();
  assert_eq!(result.add.iter().map(|v|v.id.as_str()).collect::<Vec<_>>(),["same-2","same-3"]);
  assert!(result.skipped.iter().any(|v|v.path.ends_with("truncated.gguf")));
  fs::remove_file(one).unwrap();fs::remove_file(two).unwrap();fs::remove_file(truncated).unwrap();fs::remove_dir(a).unwrap();fs::remove_dir(b).unwrap();fs::remove_dir(root).unwrap();
 } #[test] fn plans_unique_models_and_preserves_existing_files(){
  let root=std::env::temp_dir().join(format!("nms-bulk-plan-{}-{}",std::process::id(),getrandom::u64().unwrap()));fs::create_dir(&root).unwrap();
  let a=root.join("alpha.gguf");let b=root.join("beta.gguf");let aux=root.join("mmproj.gguf");let bad=root.join("invalid.gguf");let split=root.join("split-00001-of-00002.gguf");
  let mut fixture=b"GGUF".to_vec();fixture.extend_from_slice(&3u32.to_le_bytes());fixture.extend_from_slice(&0u64.to_le_bytes());fixture.extend_from_slice(&0u64.to_le_bytes());for p in [&a,&b,&aux,&split]{fs::write(p,&fixture).unwrap()}fs::write(&bad,b"invalid").unwrap();
  let existing=format!("[alpha-existing]\nmodel = {}\n",a.to_string_lossy().replace('\\',"/"));
  let plan=plan(&existing,&root).unwrap();assert_eq!(plan.add.len(),1);assert_eq!(plan.add[0].id,"beta");assert!(plan.add[0].type_unknown);assert_eq!(plan.skipped.len(),4);
  assert!(plan.skipped.iter().any(|s|s.reason.contains("Bereits")));assert!(plan.skipped.iter().any(|s|s.reason.contains("unvollständig")));
  assert_eq!(fs::read(&a).unwrap(),fixture);
  for p in [&a,&b,&aux,&bad,&split]{fs::remove_file(p).unwrap()}fs::remove_dir(root).unwrap();
 }
}
