use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{fs,io::{Read,Write},path::{Path,PathBuf},sync::{Arc,Mutex,OnceLock,atomic::{AtomicBool,Ordering}},time::Duration};

pub(crate) fn client(token:Option<&str>)->Result<reqwest::Client,String>{
 let mut headers=reqwest::header::HeaderMap::new();if let Some(token)=token.map(str::trim).filter(|x|!x.is_empty()) {
  let mut value=reqwest::header::HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_|"Ungültiges Hugging-Face-Token.")?;value.set_sensitive(true);headers.insert(reqwest::header::AUTHORIZATION,value);
 }
 reqwest::Client::builder().redirect(reqwest::redirect::Policy::custom(|attempt|{if attempt.url().scheme()!="https"{attempt.error("HTTPS erforderlich")}else if attempt.previous().len()>=10{attempt.error("Zu viele Weiterleitungen")}else{attempt.follow()}})).default_headers(headers).connect_timeout(Duration::from_secs(20)).read_timeout(Duration::from_secs(60)).build().map_err(|_|"Netzwerk konnte nicht initialisiert werden.".into())
}
pub(crate) fn repository(repo:&str)->Result<(),String>{let parts:Vec<_>=repo.split('/').collect();if parts.len()!=2||parts.iter().any(|p|p.is_empty()||p.len()>96||!p.chars().all(|c|c.is_ascii_alphanumeric()||"-_.".contains(c))||*p=="."||*p==".."){return Err("Ungültige Repository-ID.".into())}Ok(())}
pub(crate) fn url(repo:&str,kind:&str,revision:Option<&str>,filename:Option<&str>)->Result<reqwest::Url,String>{
 repository(repo)?;let mut u=reqwest::Url::parse("https://huggingface.co/").map_err(|_|"Ungültige URL.")?;
 {let mut seg=u.path_segments_mut().map_err(|_|"Ungültige URL.")?;if kind=="metadata"||kind=="tree"{seg.extend(["api","models"]);}for p in repo.split('/'){seg.push(p);}if kind=="metadata" {if let Some(rev)=revision {seg.push("revision");seg.push(rev);}}if kind=="tree"{seg.push("tree");seg.push(revision.ok_or("Revision fehlt.")?);}if kind=="download"{seg.push("resolve");seg.push(revision.ok_or("Revision fehlt.")?);for p in filename.ok_or("Dateiname fehlt.")?.split('/'){seg.push(p);}}}
 Ok(u)
}
pub(crate) async fn response_json(c:&reqwest::Client,u:reqwest::Url)->Result<Value,String>{let r=c.get(u).header("User-Agent","Nemory-Model-Server/0.1").send().await.map_err(|_|"Hugging Face ist nicht erreichbar.".to_owned())?;if !r.status().is_success(){return Err(format!("Hugging Face meldet HTTP {}. Bei eingeschränkten Modellen kann eine Freigabe erforderlich sein.",r.status()))}r.json().await.map_err(|_|"Ungültige Antwort von Hugging Face.".into())}
pub(crate) async fn tree_files(c:&reqwest::Client,repo:&str,revision:&str)->Result<(Vec<Value>,bool),String>{
 let mut next=Some(url(repo,"tree",Some(revision),None)?);if let Some(u)=next.as_mut(){u.query_pairs_mut().append_pair("recursive","true").append_pair("expand","true").append_pair("limit","100");}
 let mut all=Vec::new();let mut pages=0;
 while let Some(u)=next {
  if pages>=50{return Ok((all,true))}pages+=1;
  let r=c.get(u).header("User-Agent","Nemory-Model-Server/0.1").send().await.map_err(|_|"Hugging Face ist nicht erreichbar.")?;
  if !r.status().is_success(){return Err(format!("Dateiliste nicht verfügbar: HTTP {}.",r.status()))}
  let link=r.headers().get(reqwest::header::LINK).and_then(|v|v.to_str().ok()).map(str::to_owned);
  let page:Vec<Value>=r.json().await.map_err(|_|"Ungültige Dateiliste.")?;all.extend(page);
  next=link.and_then(|s|s.split(',').find(|part|part.contains("rel=\"next\"")).and_then(|p|p.split('<').nth(1)).and_then(|p|p.split('>').next()).and_then(|s|reqwest::Url::parse(s).ok()).filter(|u|u.scheme()=="https"&&u.host_str()==Some("huggingface.co")));
 }
 Ok((all,false))
}
pub(crate) fn model_pipeline(metadata: &Value) -> Option<&str> {
    metadata["pipeline_tag"].as_str().filter(|tag| !tag.trim().is_empty())
        .or_else(|| metadata.pointer("/cardData/pipeline_tag")?.as_str().filter(|tag| !tag.trim().is_empty()))
}

pub(crate) fn model_tags(metadata: &Value) -> Vec<String> {
    let mut tags: Vec<String> = [&metadata["tags"], &metadata["cardData"]["tags"]]
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    tags.sort_unstable();
    tags.dedup();
    tags
}

#[tauri::command]
pub async fn hub_details(repo:String,hf_token:Option<String>)->Result<Value,String>{
 let c=client(hf_token.as_deref())?;let meta=response_json(&c,url(&repo,"metadata",None,None)?).await?;
 let revision=meta["sha"].as_str().ok_or("Repository-Revision fehlt.")?;
 if revision.len()!=40||!revision.chars().all(|x|x.is_ascii_hexdigit()){return Err("Ungültige Repository-Revision.".into())}
 let readme_url=url(&repo,"download",Some(revision),Some("README.md"))?;
 let read_card=async {match c.get(readme_url).send().await {Ok(mut r) if r.status().is_success()=>{let mut bytes=Vec::new();while let Ok(Some(chunk))=r.chunk().await{let remaining=262144usize.saturating_sub(bytes.len());bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);if remaining<=chunk.len(){break}}Some(String::from_utf8_lossy(&bytes).into_owned())},_=>None}};
 let (entries,readme)=tokio::join!(tree_files(&c,&repo,revision),read_card);let (entries,truncated)=entries?;
 let list:Vec<_>=entries.iter().filter(|x|x["type"]=="file"&&x["path"].as_str().is_some_and(|p|p.to_ascii_lowercase().ends_with(".gguf"))).map(|x|json!({"path":x["path"],"size":x["size"],"sha256":x.pointer("/lfs/oid")})).collect();
 Ok(json!({"id":meta["id"],"revision":revision,"gated":meta["gated"],"pipeline":model_pipeline(&meta),"card":meta["cardData"],"tags":model_tags(&meta),"gguf":{"architecture":meta.pointer("/gguf/architecture"),"total":meta.pointer("/gguf/total"),"context_length":meta.pointer("/gguf/context_length")},"readme":readme,"downloads":meta["downloads"],"files":list,"limitReached":truncated}))
}
#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
struct Job {id:String,repo:String,file:String,status:String,downloaded:u64,total:u64,message:String,target:String}
struct Active {job:Job,stop:Arc<AtomicBool>,wake:Arc<tokio::sync::Notify>}
static STARTING:AtomicBool=AtomicBool::new(false);
pub(crate) struct StartGuard;
impl StartGuard{pub(crate) fn acquire()->Result<Self,String>{STARTING.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).map_err(|_|"Ein Download wird bereits vorbereitet.".to_owned())?;Ok(Self)}}
impl Drop for StartGuard{fn drop(&mut self){STARTING.store(false,Ordering::Release);}}
static JOB:OnceLock<Mutex<Option<Active>>>=OnceLock::new();
fn jobs()->&'static Mutex<Option<Active>>{JOB.get_or_init(||Mutex::new(None))}
fn change(f:impl FnOnce(&mut Job)){if let Ok(mut lock)=jobs().lock(){if let Some(a)=lock.as_mut(){f(&mut a.job)}}}
#[tauri::command]
pub fn download_status()->Option<Value>{let g=jobs().lock().ok()?;g.as_ref().map(|a|serde_json::to_value(&a.job).unwrap_or(Value::Null))}
#[tauri::command]
pub fn pause_download()->Result<(),String>{interrupt_download(false)}
#[tauri::command]
pub fn cancel_download()->Result<(),String>{interrupt_download(true)}
fn interrupt_download(cancel:bool)->Result<(),String>{let mut lock=jobs().lock().map_err(|_|"Downloadstatus nicht verfügbar.")?;let a=lock.as_mut().ok_or("Kein Download aktiv.")?;if a.job.status!="downloading"{return Err("Kein Download aktiv.".into())}a.job.status=if cancel{"cancelling"}else{"pausing"}.into();a.stop.store(true,Ordering::Release);a.wake.notify_one();Ok(())}
fn interrupted(){change(|j|{j.status=if j.status=="cancelling"{"cancelled"}else{"paused"}.into();j.message="Die Teildatei bleibt zum späteren Fortsetzen erhalten.".into();});}
pub fn completed_file()->Result<String,String>{let lock=jobs().lock().map_err(|_|"Downloadstatus nicht verfügbar.")?;let job=lock.as_ref().ok_or("Kein geprüfter Download vorhanden.")?;if job.job.status!="complete"{return Err("Der Download ist noch nicht erfolgreich geprüft.".into())}Ok(job.job.target.clone())}
#[tauri::command]
pub fn discard_download()->Result<String,String>{
 let mut guard=jobs().lock().map_err(|_|"Downloadstatus nicht verfügbar.")?;let a=guard.as_ref().ok_or("Kein Download vorhanden.")?;
 if !matches!(a.job.status.as_str(),"paused"|"cancelled"|"error"){return Err("Nur pausierte, abgebrochene oder fehlgeschlagene Downloads können verworfen werden.".into())}
 let target=Path::new(&a.job.target);let name=target.file_name().and_then(|v|v.to_str()).ok_or("Ungültiger Dateiname.")?;
 let partial=target.with_file_name(format!("{name}.nms-part"));let metadata=target.with_file_name(format!("{name}.nms-part.json"));
 let saved:Manifest=serde_json::from_slice(&fs::read(&metadata).map_err(|_|"Downloadmetadaten fehlen; keine Datei wurde gelöscht.")?).map_err(|_|"Downloadmetadaten ungültig; keine Datei wurde gelöscht.")?;
 if saved.repo!=a.job.repo||saved.file!=a.job.file{return Err("Downloadmetadaten stimmen nicht; keine Datei wurde gelöscht.".into())}
 if partial.exists(){fs::remove_file(partial).map_err(|_|"Teildatei konnte nicht entfernt werden.")?;}fs::remove_file(metadata).map_err(|_|"Downloadmetadaten konnten nicht entfernt werden.")?;*guard=None;Ok("Unvollständiger Download wurde verworfen.".into())
}
#[tauri::command]
pub fn scan_model_files(model_root:String)->Result<Vec<Value>,String>{
 let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner nicht lesbar.")?;if !root.is_dir(){return Err("Modellordner existiert nicht.".into())}
 let mut pending=vec![(root.clone(),0u8)];let mut found=Vec::new();let mut visited=0usize;
 while let Some((dir,depth))=pending.pop(){if depth>12{continue}let entries=fs::read_dir(dir).map_err(|_|"Ein Modellordner kann nicht gelesen werden.")?;for entry in entries{let entry=entry.map_err(|_|"Modellordner kann nicht gelesen werden.")?;visited+=1;if visited>50000{return Err("Zu viele Dateien im Modellordner.".into())}let ty=entry.file_type().map_err(|_|"Dateityp nicht lesbar.")?;if ty.is_symlink(){continue}let path=entry.path();if ty.is_dir(){let resolved=dunce::canonicalize(&path).map_err(|_|"Modellordner nicht lesbar.")?;if resolved.starts_with(&root){pending.push((resolved,depth+1));}}else if ty.is_file()&&path.extension().is_some_and(|e|e.eq_ignore_ascii_case("gguf")){let size=entry.metadata().map_err(|_|"Dateigröße nicht lesbar.")?.len();let info=read_info(&path);let task=info.as_ref().ok().and_then(|x|x.as_ref()).and_then(|x|x.pipeline.clone());found.push(json!({"path":path.to_string_lossy(),"size":size,"modelTask":task,"infoError":info.is_err()}));}}}
 found.sort_by(|a,b|a["path"].as_str().cmp(&b["path"].as_str()));Ok(found)
}
#[tauri::command]
pub fn pending_downloads(model_root:String)->Result<Vec<Value>,String>{
 let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner nicht lesbar.")?;if !root.is_dir(){return Err("Modellordner existiert nicht.".into())}
 let mut dirs=vec![(root.clone(),0u8)];let mut found=Vec::new();let mut visited=0usize;
 while let Some((dir,depth))=dirs.pop(){if depth>12{continue}for item in fs::read_dir(&dir).map_err(|_|"Modellordner nicht lesbar.")?{let item=item.map_err(|_|"Modellordner nicht lesbar.")?;visited+=1;if visited>50000{return Err("Zu viele Dateien im Modellordner.".into())}let ty=item.file_type().map_err(|_|"Dateityp nicht lesbar.")?;if ty.is_symlink(){continue}let path=item.path();if ty.is_dir(){let resolved=dunce::canonicalize(&path).map_err(|_|"Modellordner nicht lesbar.")?;if resolved.starts_with(&root){dirs.push((resolved,depth+1));}continue}
  let name=match item.file_name().to_str(){Some(n) if n.ends_with(".nms-part.json")=>n.to_owned(),_=>continue};
  let manifest:Manifest=match fs::read(&path).ok().and_then(|b|serde_json::from_slice(&b).ok()){Some(v)=>v,None=>continue};if repository(&manifest.repo).is_err()||safe_path(&manifest.file).is_err(){continue}
  let parts=safe_path(&manifest.file)?;let mut expected=root.clone();for p in manifest.repo.split('/').chain(parts[..parts.len()-1].iter().copied()){expected.push(p)}
  let resolved=match dunce::canonicalize(expected){Ok(p)=>p,Err(_)=>continue};if resolved!=dir||name!=format!("{}.nms-part.json",parts.last().unwrap()){continue}
  let partial=dir.join(format!("{}.nms-part",parts.last().unwrap()));let downloaded=match fs::metadata(partial){Ok(m) if m.is_file()&&m.len()<=manifest.size=>m.len(),_=>continue};
  found.push(json!({"repo":manifest.repo,"revision":manifest.revision,"file":manifest.file,"downloaded":downloaded,"total":manifest.size}));
 }}
 Ok(found)
}
pub(crate) fn safe_path(path:&str)->Result<Vec<&str>,String>{let parts:Vec<_>=path.split('/').collect();if parts.is_empty()||parts.iter().any(|p|p.is_empty()||*p=="."||*p==".."||p.ends_with('.')||p.ends_with(' ')||p.chars().any(|c|c.is_control()||"\\:*?\"<>|".contains(c))){return Err("Dateipfad wird unter Windows nicht unterstützt.".into())}Ok(parts)}
#[derive(Clone,Serialize,Deserialize,PartialEq)]
struct Manifest{repo:String,revision:String,file:String,size:u64,sha256:String}
#[derive(Clone,Serialize,Deserialize,PartialEq)]
struct ModelInfo {
    manifest: Manifest,
    pipeline: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
}
fn info_path(file:&Path)->Result<PathBuf,String>{let name=file.file_name().and_then(|s|s.to_str()).ok_or("Dateiname ungültig.")?;Ok(file.with_file_name(format!("{name}.nms-info.json")))}
fn chat_task(pipeline:Option<&str>)->bool {matches!(pipeline,Some("text-generation"|"conversational"|"image-text-to-text"))}
fn auto_chat_task(pipeline:Option<&str>)->bool {matches!(pipeline,Some("text-generation"|"conversational"))}
fn read_info(file:&Path)->Result<Option<ModelInfo>,String>{let path=info_path(file)?;match fs::read(path){Ok(b)=>{let info:ModelInfo=serde_json::from_slice(&b).map_err(|_|"Gespeicherte Modellinformationen sind ungültig.")?;if Path::new(&info.manifest.file).file_name()!=file.file_name()||fs::metadata(file).map_err(|_|"Modelldatei nicht lesbar.")?.len()!=info.manifest.size{return Err("Gespeicherte Modellinformationen passen nicht zur Datei.".into())}Ok(Some(info))},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(None),Err(_)=>Err("Gespeicherte Modellinformationen sind nicht lesbar.".into())}}
pub(crate) fn local_info(file:&Path)->Option<Value>{read_info(file).ok().flatten().map(|i|json!({"repo":i.manifest.repo,"pipeline":i.pipeline,"revision":i.manifest.revision,"tags":i.tags}))}
pub(crate) fn check_manual_chat(file:&Path)->Result<(),String>{
 let first=read_info(file)?;
 if let Some(info)=&first {if let Some(task)=info.pipeline.as_deref(){if !chat_task(Some(task)){return Err(format!("Hugging Face bezeichnet dieses Modell als {task}. Dafür wird kein Chatmodell eingerichtet."))}}}
 let name=file.file_name().and_then(|s|s.to_str()).unwrap_or("");
 if let Some((left,right))=name.rsplit_once("-of-"){if let Some((prefix,index))=left.rsplit_once('-'){
  if index=="00001" {if let Some(count)=right.strip_suffix(".gguf").or_else(||right.strip_suffix(".GGUF")).and_then(|s|s.parse::<u32>().ok()).filter(|n|(2..=256).contains(n)) {
   for n in 2..=count {let item=file.with_file_name(format!("{prefix}-{n:05}-of-{count:05}.gguf"));if !item.is_file(){continue}let part=read_info(&item)?;match (&first,part){(None,None)=>{},(Some(a),Some(b)) if a.manifest.repo==b.manifest.repo&&a.manifest.revision==b.manifest.revision&&a.pipeline==b.pipeline=>{},_=>return Err("Modellteile haben unterschiedliche oder unvollständige Herkunftsdaten und werden nicht kombiniert.".into())}}
  }}
 }}
 Ok(())
}
#[tauri::command]
pub async fn start_download(repo:String,revision:String,file:String,model_root:String,hf_token:Option<String>,server_root:Option<String>)->Result<String,String>{start_download_internal(repo,revision,file,model_root,hf_token,server_root,false).await}
pub(crate) async fn start_download_internal(repo:String,revision:String,file:String,model_root:String,hf_token:Option<String>,server_root:Option<String>,from_package:bool)->Result<String,String>{
 let _start=StartGuard::acquire()?;if !from_package&&crate::package::is_active(){return Err("Ein Modellpaket wird bereits heruntergeladen.".into())}if !from_package{crate::package::clear_inactive();}
 {let lock=jobs().lock().map_err(|_|"Downloadstatus nicht verfügbar.")?;if lock.as_ref().is_some_and(|j|matches!(j.job.status.as_str(),"downloading"|"verifying"|"pausing"|"cancelling"|"registering")){return Err("Es läuft bereits ein Download.".into())}}
 repository(&repo)?;safe_path(&repo)?;let parts=safe_path(&file)?;if !file.to_ascii_lowercase().ends_with(".gguf"){return Err("Nur GGUF-Dateien werden unterstützt.".into())}
 if revision.len()!=40||!revision.chars().all(|x|x.is_ascii_hexdigit()){return Err("Ungültige Revision.".into())}
 let c=client(hf_token.as_deref())?;let metadata=response_json(&c,url(&repo,"metadata",Some(&revision),None)?).await?;
 if metadata["sha"].as_str()!=Some(revision.as_str()){return Err("Modellinformationen gehören nicht zur ausgewählten Revision.".into())}
 let pipeline=model_pipeline(&metadata).map(str::to_ascii_lowercase);let (entries,_)=tree_files(&c,&repo,&revision).await?;
 let entry=entries.iter().find(|e|e["path"].as_str()==Some(&file)).ok_or("Datei nicht in der angeforderten Revision gefunden.")?;
 let size=entry["size"].as_u64().ok_or("Dateigröße unbekannt.")?;let sha=entry.pointer("/lfs/oid").and_then(Value::as_str).ok_or("Keine vertrauenswürdige SHA-256-Prüfsumme verfügbar.")?.to_owned();
 if sha.len()!=64||!sha.chars().all(|x|x.is_ascii_hexdigit()){return Err("Ungültige SHA-256-Prüfsumme.".into())}
 let root=Path::new(&model_root);if !root.is_dir(){return Err("Modellverzeichnis existiert nicht.".into())}let canonical=dunce::canonicalize(root).map_err(|_|"Modellverzeichnis nicht lesbar.")?;
 let mut dir=canonical.clone();for part in repo.split('/').chain(parts[..parts.len()-1].iter().copied()){dir.push(part);if dir.exists(){if fs::symlink_metadata(&dir).map_err(|_|"Ziel nicht lesbar.")?.file_type().is_symlink(){return Err("Verknüpfungen im Zielpfad werden nicht unterstützt.".into())}}else{fs::create_dir(&dir).map_err(|_|"Zielordner konnte nicht erstellt werden.")?;}let resolved=dunce::canonicalize(&dir).map_err(|_|"Zielordner nicht lesbar.")?;if !resolved.starts_with(&canonical){return Err("Zielordner liegt außerhalb des Modellverzeichnisses.".into())}dir=resolved;}
 let target=dir.join(parts.last().ok_or("Datei fehlt.")?);if target.exists(){return Err("Die Zieldatei existiert bereits und wird nicht überschrieben.".into())}
 let partial=dir.join(format!("{}.nms-part",parts.last().unwrap()));let manifest_path=dir.join(format!("{}.nms-part.json",parts.last().unwrap()));
 let manifest=Manifest{repo:repo.clone(),revision:revision.clone(),file:file.clone(),size,sha256:sha.clone()};
 if partial.exists()||manifest_path.exists(){let saved:Manifest=serde_json::from_slice(&fs::read(&manifest_path).map_err(|_|"Unvollständiger Download ohne passende Metadaten; Datei bleibt erhalten.")?).map_err(|_|"Ungültige Downloadmetadaten.")?;if saved!=manifest||!partial.is_file(){return Err("Vorhandener unvollständiger Download gehört zu einer anderen Datei und bleibt erhalten.".into())}}
 else{let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&partial).map_err(|_|"Temporäre Datei konnte nicht erstellt werden.")?;f.flush().map_err(|_|"Temporäre Datei konnte nicht geschrieben werden.")?;fs::write(&manifest_path,serde_json::to_vec(&manifest).map_err(|_|"Metadatenfehler.")?).map_err(|_|"Downloadmetadaten konnten nicht gespeichert werden.")?;}
 let offset=fs::metadata(&partial).map_err(|_|"Unvollständige Datei nicht lesbar.")?.len();if offset>size{return Err("Unvollständige Datei ist größer als erwartet und bleibt erhalten.".into())}
 let stop=Arc::new(AtomicBool::new(false));let wake=Arc::new(tokio::sync::Notify::new());{let mut lock=jobs().lock().map_err(|_|"Downloadstatus nicht verfügbar.")?;if lock.as_ref().is_some_and(|j|matches!(j.job.status.as_str(),"downloading"|"verifying"|"pausing"|"cancelling"|"registering")){return Err("Es läuft bereits ein Download.".into())}*lock=Some(Active{job:Job{id:format!("{}:{}",repo,file),repo:repo.clone(),file:file.clone(),status:"downloading".into(),downloaded:offset,total:size,message:String::new(),target:target.to_string_lossy().into_owned()},stop:stop.clone(),wake:wake.clone()});}
 let target_for_auto=target.clone();let info=ModelInfo{manifest:manifest.clone(),pipeline:pipeline.clone(),tags:model_tags(&metadata)};let auto_manifest=if server_root.is_some() && auto_chat_task(pipeline.as_deref()) && crate::profiles::auto_candidate(&target.to_string_lossy())?.is_some(){Some(manifest.clone())}else{None};let should_register=auto_manifest.is_some();
 tauri::async_runtime::spawn(async move {
  let result=download(c,repo,revision,file,partial.clone(),manifest_path.clone(),target,size,sha,offset,stop,wake,auto_manifest,info).await;
  if let Err(e)=result {change(|j|{j.status="error".into();j.message=e;});return}
  let finished=jobs().lock().ok().and_then(|j|j.as_ref().map(|a|matches!(a.job.status.as_str(),"complete"|"registering"))).unwrap_or(false);
  if finished && should_register {if let Some(server)=server_root {
   change(|j|{j.status="registering".into();j.message="Datei geprüft; Modell wird automatisch hinzugefügt.".into();});
   match register_file(server,model_root,target_for_auto,false).await {
    Ok(crate::profiles::AutoOutcome::Ready(id))=>change(|j|{j.status="complete".into();j.message=format!("SHA-256 geprüft. Modell automatisch hinzugefügt: {id}");}),
    Ok(crate::profiles::AutoOutcome::Auxiliary)=>change(|j|{j.status="complete".into();j.message="Zusatzdatei geprüft; kein eigenständiges Chatmodell.".into();}),
    Ok(crate::profiles::AutoOutcome::AwaitingParts)=>change(|j|{j.status="complete".into();j.message="Teil geprüft; das Modell wird hinzugefügt, sobald alle Teile vorhanden sind.".into();}),
    Err(e)=>change(|j|{j.status="registration_pending".into();j.message=format!("Datei geprüft; automatisches Hinzufügen ausstehend: {e}");}),
   }
  }} else if finished {change(|j|{j.message=if crate::profiles::auto_candidate(&j.target).ok().flatten().is_none(){"SHA-256 geprüft. Zusatzdatei gespeichert; kein eigenständiges Chatmodell.".into()}else if pipeline.is_none(){"SHA-256 geprüft. Modelltyp unbekannt; bitte vor dem manuellen Hinzufügen prüfen.".into()}else if pipeline.as_deref()==Some("image-text-to-text"){"SHA-256 geprüft. Vision-Modell bitte mit passender Zusatzdatei manuell hinzufügen.".into()}else if !auto_chat_task(pipeline.as_deref()){format!("SHA-256 geprüft. Modelltyp {} wird nicht automatisch als Chat eingerichtet.",pipeline.as_deref().unwrap_or("unbekannt"))}else{"SHA-256 geprüft. Datei gespeichert.".into()};});}
 });Ok("Download gestartet.".into())
}
fn marker_path(file:&Path)->Result<PathBuf,String>{let name=file.file_name().and_then(|s|s.to_str()).ok_or("Dateiname ungültig.")?;Ok(file.with_file_name(format!("{name}.nms-auto.json")))}
static AUTO_WORKING:AtomicBool=AtomicBool::new(false);
struct AutoGuard;
impl AutoGuard{fn acquire()->Result<Self,String>{AUTO_WORKING.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).map_err(|_|"Ein Modell wird bereits hinzugefügt.".to_owned())?;Ok(Self)}}
impl Drop for AutoGuard{fn drop(&mut self){AUTO_WORKING.store(false,Ordering::Release);}}
async fn register_file(server_root:String,model_root:String,file:PathBuf,reverify:bool)->Result<crate::profiles::AutoOutcome,String>{
 let _guard=AutoGuard::acquire()?;
 let Some(candidate)=crate::profiles::auto_candidate(&file.to_string_lossy())? else{return Ok(crate::profiles::AutoOutcome::Auxiliary)};
 let candidate=PathBuf::from(candidate);if !candidate.is_file(){return Ok(crate::profiles::AutoOutcome::AwaitingParts)}
 if let Err(e)=crate::profiles::validate_shards(&candidate.to_string_lossy()){if e.contains("unvollständig"){return Ok(crate::profiles::AutoOutcome::AwaitingParts)}return Err(e)}
 let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner nicht lesbar.")?;
 let candidate=dunce::canonicalize(&candidate).map_err(|_|"Modelldatei nicht lesbar.")?;if !candidate.starts_with(&root){return Err("Datei liegt außerhalb des Modellordners.".into())}
 let name=candidate.file_name().and_then(|n|n.to_str()).ok_or("Dateiname ungültig.")?;
 let mut files=Vec::new();
 if let Some((left,right))=name.rsplit_once("-of-") {let (prefix,_)=left.rsplit_once('-').ok_or("Ungültiger Dateiname.")?;let count=right.strip_suffix(".gguf").or_else(||right.strip_suffix(".GGUF")).and_then(|s|s.parse::<u32>().ok()).ok_or("Ungültige Teilanzahl.")?;if !(2..=256).contains(&count){return Err("Ungültige Teilanzahl.".into())}let ext=if right.ends_with(".GGUF"){".GGUF"}else{".gguf"};for n in 1..=count{files.push(candidate.with_file_name(format!("{prefix}-{n:05}-of-{count:05}{ext}")));}} else {files.push(candidate.clone())}
 let multiple=files.len()>1;let mut markers=Vec::new();let mut group_source:Option<(String,String)>=None;
 for item in files {
  let marker=marker_path(&item)?;let data=match fs::read(&marker){Ok(v)=>v,Err(_)=>return Ok(crate::profiles::AutoOutcome::AwaitingParts)};
  let m:Manifest=serde_json::from_slice(&data).map_err(|_|"Registrierungsdaten ungültig.")?;repository(&m.repo)?;let parts=safe_path(&m.file)?;
  let info=read_info(&item)?.ok_or("Modelltyp nicht belegt; bitte das Modell manuell prüfen und hinzufügen.")?;if info.manifest!=m||!auto_chat_task(info.pipeline.as_deref()){return Err("Modelltyp erlaubt keine automatische Chat-Einrichtung.".into())}
  if let Some((repo,revision))=&group_source {if repo!=&m.repo||revision!=&m.revision{return Err("Modellteile stammen aus unterschiedlichen Repository-Revisionen und werden nicht automatisch kombiniert.".into())}}else{group_source=Some((m.repo.clone(),m.revision.clone()));}
  let mut expected=root.clone();for part in m.repo.split('/').chain(parts.iter().copied()){expected.push(part)}
  let actual=dunce::canonicalize(&item).map_err(|_|"Modelldatei fehlt.")?;let expected=dunce::canonicalize(expected).map_err(|_|"Modelldatei fehlt.")?;
  if actual!=expected||fs::metadata(&actual).map_err(|_|"Modelldatei nicht lesbar.")?.len()!=m.size||m.sha256.len()!=64||!m.sha256.chars().all(|c|c.is_ascii_hexdigit()){return Err("Registrierungsdaten stimmen nicht mit der Modelldatei überein.".into())}
  if reverify || multiple {let hash_path=actual.clone();let digest=m.sha256.clone();tauri::async_runtime::spawn_blocking(move||verify_checksum(&hash_path,&digest)).await.map_err(|_|"Dateiprüfung fehlgeschlagen.")??;}
  markers.push(marker);
 }
 let outcome=crate::profiles::auto_register(server_root,model_root,candidate.to_string_lossy().into_owned(),None).await?;
 if let crate::profiles::AutoOutcome::Ready(_) = &outcome {for marker in markers{fs::remove_file(marker).map_err(|_|"Modell ist angelegt; Registrierungsmarkierung konnte nicht entfernt werden.")?;}}
 Ok(outcome)
}
#[tauri::command]
pub async fn reconcile_auto_models(server_root:String,model_root:String)->Result<Vec<String>,String>{
 if jobs().lock().map_err(|_|"Downloadstatus nicht verfügbar.")?.as_ref().is_some_and(|j|matches!(j.job.status.as_str(),"downloading"|"verifying"|"registering"|"pausing"|"cancelling")){return Ok(Vec::new())}
 let files=scan_model_files(model_root.clone())?;let mut messages=Vec::new();
 for f in files {let Some(path)=f["path"].as_str() else{continue};let path=PathBuf::from(path);if !marker_path(&path)?.is_file(){continue}
  match register_file(server_root.clone(),model_root.clone(),path.clone(),true).await {
   Ok(crate::profiles::AutoOutcome::Ready(id))=>{let message=format!("Modell automatisch hinzugefügt: {id}");change(|j|{if j.target.eq_ignore_ascii_case(&path.to_string_lossy()){j.status="complete".into();j.message=message.clone();}});messages.push(message)},
   Ok(crate::profiles::AutoOutcome::AwaitingParts|crate::profiles::AutoOutcome::Auxiliary)=>{},
   Err(e)=>{if e!="Ein Modell wird bereits hinzugefügt." {messages.push(format!("Modell wartet auf automatische Einrichtung: {e}"));}},
  }
 }
 Ok(messages)
}
#[cfg(windows)]
fn move_no_replace(source:&Path,target:&Path)->std::io::Result<()>{
 use std::os::windows::ffi::OsStrExt;
 #[link(name="kernel32")] unsafe extern "system" {fn MoveFileW(existing:*const u16,new_name:*const u16)->i32;}
 let from:Vec<u16>=source.as_os_str().encode_wide().chain(Some(0)).collect();let to:Vec<u16>=target.as_os_str().encode_wide().chain(Some(0)).collect();
 if unsafe{MoveFileW(from.as_ptr(),to.as_ptr())}==0{Err(std::io::Error::last_os_error())}else{Ok(())}
}
#[cfg(not(windows))]
fn move_no_replace(source:&Path,target:&Path)->std::io::Result<()>{fs::hard_link(source,target)?;fs::remove_file(source)}
pub(crate) fn verify_checksum(partial:&Path,sha:&str)->Result<(),String>{let mut f=fs::File::open(partial).map_err(|_|"Teildatei nicht lesbar.")?;let mut hash=Sha256::new();let mut b=vec![0u8;1024*1024];loop{let n=f.read(&mut b).map_err(|_|"Dateiprüfung fehlgeschlagen.")?;if n==0{break}hash.update(&b[..n]);}let actual=hash.finalize().iter().map(|b|format!("{b:02x}")).collect::<String>();if !actual.eq_ignore_ascii_case(sha){return Err("SHA-256 stimmt nicht; Datei bleibt als unvollständig erhalten.".into())}Ok(())}
async fn download(c:reqwest::Client,repo:String,revision:String,file:String,partial:PathBuf,manifest:PathBuf,target:PathBuf,size:u64,sha:String,offset:u64,stop:Arc<AtomicBool>,wake:Arc<tokio::sync::Notify>,auto_manifest:Option<Manifest>,info:ModelInfo)->Result<(),String>{
 if offset<size {
  let mut request=c.get(url(&repo,"download",Some(&revision),Some(&file))?);if offset>0{request=request.header(reqwest::header::RANGE,format!("bytes={offset}-"));}
  let mut r=tokio::select!{r=request.send()=>r.map_err(|_|"Downloadverbindung fehlgeschlagen; Fortsetzen ist möglich.".to_owned())?,_=wake.notified()=>{interrupted();return Ok(())}};
  if offset>0 { if r.status()!=reqwest::StatusCode::PARTIAL_CONTENT{return Err("Fortsetzen vom Server nicht unterstützt; vorhandene Teildatei bleibt erhalten.".into())} let expected=format!("bytes {offset}-"); if !r.headers().get(reqwest::header::CONTENT_RANGE).and_then(|v|v.to_str().ok()).is_some_and(|v|v.starts_with(&expected)&&v.ends_with(&format!("/{size}"))) {return Err("Ungültiger Fortsetzungsbereich; Teildatei bleibt erhalten.".into())} }
  if offset==0&&!r.status().is_success(){return Err(format!("Download abgelehnt: HTTP {}.",r.status()))}
  let mut out=fs::OpenOptions::new().append(true).open(&partial).map_err(|_|"Teildatei nicht beschreibbar.")?;let mut count=offset;
  loop {let next=tokio::select!{v=r.chunk()=>v.map_err(|_|"Verbindung unterbrochen; Fortsetzen ist möglich.")?,_=wake.notified()=>{out.flush().ok();interrupted();return Ok(())}};let Some(chunk)=next else {break};if stop.load(Ordering::Acquire){out.flush().ok();interrupted();return Ok(())}count=count.checked_add(chunk.len() as u64).ok_or("Dateigröße zu groß.")?;if count>size{return Err("Server lieferte mehr Daten als erwartet; Teildatei bleibt erhalten.".into())}out.write_all(&chunk).map_err(|_|"Schreiben fehlgeschlagen; Speicherplatz prüfen.")?;change(|j|j.downloaded=count);}
 }
 if stop.load(Ordering::Acquire){interrupted();return Ok(())}
 if fs::metadata(&partial).map_err(|_|"Teildatei fehlt.")?.len()!=size{return Err("Download unvollständig; Fortsetzen ist möglich.".into())}
 change(|j|j.status="verifying".into());let path_for_hash=partial.clone();let expected_hash=sha.clone();tauri::async_runtime::spawn_blocking(move||verify_checksum(&path_for_hash,&expected_hash)).await.map_err(|_|"Dateiprüfung konnte nicht abgeschlossen werden.")??;
  let needs_auto=auto_manifest.is_some();let mut marker_created=false;let marker=marker_path(&target)?;
 if let Some(m)=auto_manifest {let encoded=serde_json::to_vec(&m).map_err(|_|"Modellregistrierung konnte nicht vorbereitet werden.")?;match fs::OpenOptions::new().write(true).create_new(true).open(&marker){Ok(mut f)=>{marker_created=true;f.write_all(&encoded).and_then(|_|f.sync_all()).map_err(|_|"Modellregistrierung konnte nicht vorbereitet werden.")?},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{let saved:Manifest=serde_json::from_slice(&fs::read(&marker).map_err(|_|"Vorhandene Modellregistrierung ist nicht lesbar.")?).map_err(|_|"Vorhandene Modellregistrierung ist ungültig.")?;if saved!=m{return Err("Vorhandene Modellregistrierung gehört zu einer anderen Datei.".into())}},Err(_)=>return Err("Modellregistrierung konnte nicht vorbereitet werden.".into())}}
 let info_file=info_path(&target)?;let mut info_created=false;let encoded=serde_json::to_vec(&info).map_err(|_|"Modellinformationen konnten nicht vorbereitet werden.")?;
 match fs::OpenOptions::new().write(true).create_new(true).open(&info_file){Ok(mut f)=>{info_created=true;f.write_all(&encoded).and_then(|_|f.sync_all()).map_err(|_|"Modellinformationen konnten nicht gespeichert werden.")?},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{let saved:ModelInfo=serde_json::from_slice(&fs::read(&info_file).map_err(|_|"Vorhandene Modellinformationen sind nicht lesbar.")?).map_err(|_|"Vorhandene Modellinformationen sind ungültig.")?;if saved!=info{return Err("Vorhandene Modellinformationen gehören zu einer anderen Datei.".into())}},Err(_)=>return Err("Modellinformationen konnten nicht gespeichert werden.".into())}
 if move_no_replace(&partial,&target).is_err(){if marker_created{let _=fs::remove_file(&marker);}if info_created{let _=fs::remove_file(&info_file);}return Err("Zieldatei konnte nicht angelegt werden oder existiert bereits; Teildatei bleibt erhalten.".into())}fs::remove_file(&manifest).ok();change(|j|{j.status=if needs_auto{"registering"}else{"complete"}.into();j.message="SHA-256 geprüft.".into();});Ok(())
}
#[cfg(test)]
mod tests {
 use super::*;
 static TEST_AUTO_LOCK:Mutex<()>=Mutex::new(());

 #[test]
 fn merges_hub_and_model_card_metadata_and_reads_older_sidecars() {
     let metadata = json!({
         "tags": [" GGUF ", null, "tool-calling"],
         "cardData": {"pipeline_tag": "image-text-to-text", "tags": ["TOOL-CALLING", "reasoning"]}
     });
     assert_eq!(model_pipeline(&metadata), Some("image-text-to-text"));
     assert_eq!(model_tags(&metadata), vec!["gguf", "reasoning", "tool-calling"]);
     let old_sidecar: ModelInfo = serde_json::from_value(json!({
         "manifest": {"repo":"a/b", "revision":"1".repeat(40), "file":"a.gguf", "size":1, "sha256":"0".repeat(64)},
         "pipeline": "text-generation"
     })).unwrap();
     assert!(old_sidecar.tags.is_empty());
 }
 #[test] fn scans_gguf_files_and_ignores_partial_files(){
  let dir=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("scan-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(dir.join("sub")).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(dir.clone());
  fs::write(dir.join("sub/a.gguf"),b"GGUF").unwrap();fs::write(dir.join("sub/b.gguf.nms-part"),b"partial").unwrap();
  let files=scan_model_files(dir.to_string_lossy().into_owned()).unwrap();assert_eq!(files.len(),1);assert!(files[0]["path"].as_str().unwrap().ends_with("a.gguf"));
 }
 #[test] fn pause_cancel_and_discard_only_remove_owned_partial_files(){
  let dir=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("discard-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&dir).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(dir.clone());
  let target=dir.join("a.gguf");let partial=dir.join("a.gguf.nms-part");let manifest=dir.join("a.gguf.nms-part.json");let sentinel=dir.join("untouched.txt");fs::write(&partial,b"part").unwrap();fs::write(&sentinel,b"safe").unwrap();
  fs::write(&manifest,serde_json::to_vec(&Manifest{repo:"a/b".into(),revision:"r".into(),file:"a.gguf".into(),size:10,sha256:"s".into()}).unwrap()).unwrap();
  let stop=Arc::new(AtomicBool::new(false));*jobs().lock().unwrap()=Some(Active{job:Job{id:"test".into(),repo:"a/b".into(),file:"a.gguf".into(),status:"downloading".into(),downloaded:4,total:10,message:String::new(),target:target.to_string_lossy().into_owned()},stop:stop.clone(),wake:Arc::new(tokio::sync::Notify::new())});
  pause_download().unwrap();assert!(stop.load(Ordering::Acquire));interrupted();assert_eq!(download_status().unwrap()["status"],"paused");{let mut g=jobs().lock().unwrap();g.as_mut().unwrap().job.status="downloading".into();stop.store(false,Ordering::Release);}cancel_download().unwrap();assert!(stop.load(Ordering::Acquire));interrupted();assert_eq!(download_status().unwrap()["status"],"cancelled");discard_download().unwrap();assert!(!partial.exists());assert!(!manifest.exists());assert_eq!(fs::read(sentinel).unwrap(),b"safe");
 }
 #[test] fn detects_wrong_sha_without_deleting_the_partial(){let p=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("hash-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::write(&p,b"test").unwrap();assert!(verify_checksum(&p,&"0".repeat(64)).is_err());assert!(p.exists());fs::remove_file(p).unwrap();}
 #[test] fn finalize_never_replaces_existing_destination(){let dir=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("finalize-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&dir).unwrap();let source=dir.join("a.part");let target=dir.join("a.gguf");fs::write(&source,b"new").unwrap();fs::write(&target,b"existing").unwrap();assert!(move_no_replace(&source,&target).is_err());assert_eq!(fs::read(&source).unwrap(),b"new");assert_eq!(fs::read(&target).unwrap(),b"existing");fs::remove_file(&source).unwrap();fs::remove_file(&target).unwrap();fs::remove_dir(dir).unwrap();}
 #[test] fn automatic_registration_remains_pending_when_server_unavailable(){let _lock=TEST_AUTO_LOCK.lock().unwrap();
  let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("pending-auto-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));let dir=root.join("a/b");fs::create_dir_all(&dir).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(root.clone());
  let file=dir.join("test.gguf");let bytes=b"GGUF-test-data";fs::write(&file,bytes).unwrap();let hash=Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect::<String>();
  let marker=marker_path(&file).unwrap();let m=Manifest{repo:"a/b".into(),revision:"1".repeat(40),file:"test.gguf".into(),size:bytes.len() as u64,sha256:hash};fs::write(&marker,serde_json::to_vec(&m).unwrap()).unwrap();fs::write(info_path(&file).unwrap(),serde_json::to_vec(&ModelInfo{manifest:m,pipeline:Some("text-generation".into()),tags:Vec::new()}).unwrap()).unwrap();
  let result=tauri::async_runtime::block_on(register_file(root.join("missing-server").to_string_lossy().into_owned(),root.to_string_lossy().into_owned(),file.clone(),true));
  assert!(result.is_err());assert!(marker.is_file());assert_eq!(fs::read(&file).unwrap(),bytes);
 }
 #[test] fn automatic_registration_rejects_mixed_shard_revisions(){let _lock=TEST_AUTO_LOCK.lock().unwrap();
  let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("mixed-revision-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));let dir=root.join("a/b");fs::create_dir_all(&dir).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(root.clone());
  let bytes=b"GGUF-test";let digest=Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect::<String>();
  for n in 1..=2 {let name=format!("model-{n:05}-of-00002.gguf");let file=dir.join(&name);fs::write(&file,bytes).unwrap();let m=Manifest{repo:"a/b".into(),revision:n.to_string().repeat(40),file:name,size:bytes.len() as u64,sha256:digest.clone()};fs::write(marker_path(&file).unwrap(),serde_json::to_vec(&m).unwrap()).unwrap();fs::write(info_path(&file).unwrap(),serde_json::to_vec(&ModelInfo{manifest:m,pipeline:Some("text-generation".into()),tags:Vec::new()}).unwrap()).unwrap();}
  assert!(check_manual_chat(&dir.join("model-00001-of-00002.gguf")).unwrap_err().contains("Herkunftsdaten"));
  let file=dir.join("model-00002-of-00002.gguf");let result=tauri::async_runtime::block_on(register_file(root.join("server").to_string_lossy().into_owned(),root.to_string_lossy().into_owned(),file,true));assert!(result.unwrap_err().contains("unterschiedlichen"));
 }
 #[test] fn rejects_unsafe_paths(){for p in ["../a.gguf","a/../../b.gguf","c:\\file.gguf","/absolute.gguf","a/../b.gguf"]{assert!(safe_path(p).is_err(),"{p}");}}
 #[test] fn rejects_invalid_repository(){for p in ["../x","x/../y","x y/z","x"]{assert!(repository(p).is_err(),"{p}");}}
 #[test] fn chat_registration_requires_known_suitable_hub_task(){
  assert!(auto_chat_task(Some("text-generation")));assert!(!auto_chat_task(Some("image-text-to-text")));assert!(chat_task(Some("image-text-to-text")));
  for task in [None,Some("feature-extraction"),Some("sentence-similarity"),Some("text-to-image"),Some("automatic-speech-recognition"),Some("unrecognized")] {assert!(!chat_task(task));}
 }
 #[test] fn non_chat_provenance_blocks_manual_chat_registration(){
  let dir=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("model-info-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&dir).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(dir.clone());
  let file=dir.join("model.gguf");fs::write(&file,b"GGUF").unwrap();assert!(check_manual_chat(&file).is_ok());
  let info=ModelInfo{manifest:Manifest{repo:"a/b".into(),revision:"1".repeat(40),file:"model.gguf".into(),size:4,sha256:"0".repeat(64)},pipeline:Some("feature-extraction".into()),tags:Vec::new()};
  fs::write(info_path(&file).unwrap(),serde_json::to_vec(&info).unwrap()).unwrap();assert!(check_manual_chat(&file).unwrap_err().contains("feature-extraction"));
  fs::write(info_path(&file).unwrap(),b"invalid").unwrap();assert!(check_manual_chat(&file).is_err());
 }
 #[test] #[ignore = "downloads a small test model and temporarily adds a live server profile"]
 fn live_profile_registration_preserves_existing_configuration(){
  let temp=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("hub-profile-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&temp).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(temp.clone());
  let root=r"D:\AI\Server";let config=Path::new(root).join("config/models.ini");let original=fs::read(&config).unwrap();
  struct Restore{root:String,path:PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}
  let restore=Restore{root:root.into(),path:config.clone(),bytes:original.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let d=hub_details("ggml-org/models".into(),None).await.unwrap();let revision=d["revision"].as_str().unwrap().to_owned();
   start_download("ggml-org/models".into(),revision,"tinyllamas/stories260K.gguf".into(),temp.to_string_lossy().into_owned(),None,None).await.unwrap();
   let mut ok=false;for _ in 0..600{let j=download_status().unwrap();if j["status"]=="complete"{ok=true;break}if j["status"]=="error"{panic!("{}",j["message"])}tokio::time::sleep(Duration::from_millis(100)).await;}assert!(ok);
   crate::profiles::create_download_profile(root.into(),"nms-temp-fixture-512".into(),512).await.unwrap();
      let snap=crate::server_snapshot(root.into()).await.unwrap();assert!(snap["profiles"].as_array().unwrap().iter().any(|v|v["id"]=="nms-temp-fixture-512"));
   let mut ready=false;for _ in 0..100{let snap=crate::server_snapshot(root.into()).await.unwrap();if snap["profiles"].as_array().unwrap().iter().any(|v|v["id"]=="qwen3.8-27b-8k"&&v["state"]=="loaded"){ready=true;break}tokio::time::sleep(Duration::from_millis(300)).await;}assert!(ready,"startup model did not load");
   crate::model_action(root.into(),"nms-temp-fixture-512".into(),"load".into()).await.unwrap();
   let mut loaded=false;for _ in 0..100{let snap=crate::server_snapshot(root.into()).await.unwrap();if snap["profiles"].as_array().unwrap().iter().any(|v|v["id"]=="nms-temp-fixture-512"&&v["state"]=="loaded"&&v["loadedContext"]==512){loaded=true;break}tokio::time::sleep(Duration::from_millis(300)).await;}assert!(loaded,"downloaded fixture did not load");
  }));drop(restore);assert_eq!(fs::read(config).unwrap(),original);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
 #[test] #[ignore = "downloads three small split GGUF files and temporarily adds a live server profile"]
 fn live_split_download_registration_and_load(){
  let temp=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("hub-split-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&temp).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(temp.clone());
  let root=r"D:\AI\Server";let config=Path::new(root).join("config/models.ini");let original=fs::read(&config).unwrap();
  struct Restore{root:String,path:PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}
  let restore=Restore{root:root.into(),path:config.clone(),bytes:original.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let d=hub_details("ggml-org/models".into(),None).await.unwrap();let rev=d["revision"].as_str().unwrap().to_owned();
   for n in 1..=3 {let file=format!("tinyllamas/split/stories15M-q8_0-{n:05}-of-00003.gguf");start_download("ggml-org/models".into(),rev.clone(),file,temp.to_string_lossy().into_owned(),None,Some(root.into())).await.unwrap();let mut complete=false;for _ in 0..1200 {let j=download_status().unwrap();if j["status"]=="complete"{complete=true;break}if j["status"]=="error"{panic!("{}",j["message"])}tokio::time::sleep(Duration::from_millis(100)).await;}assert!(complete);}
   let first=temp.join("ggml-org/models/tinyllamas/split/stories15M-q8_0-00001-of-00003.gguf");assert!(first.is_file());assert!(!marker_path(&first).unwrap().exists(),"Unbekannter Modelltyp darf nicht automatisch eingerichtet werden");
   let message=crate::profiles::add_local_model(root.into(),temp.to_string_lossy().into_owned(),first.to_string_lossy().into_owned(),None).await.unwrap();assert!(message.contains("API-Modell-ID"));
   let profile_id="stories15m-q8_0-00001-of-00003-8k";
   let mut ready=false;for _ in 0..100{let s=crate::server_snapshot(root.into()).await.unwrap();if s["profiles"].as_array().unwrap().iter().any(|v|v["id"]=="qwen3.8-27b-8k"&&v["state"]=="loaded"){ready=true;break}tokio::time::sleep(Duration::from_millis(300)).await;}assert!(ready);
   let mut idle=false;for _ in 0..120{let slots=crate::get_json(&crate::client().unwrap(),"http://127.0.0.1:11113/slots?model=qwen3.8-27b-8k&autoload=false",&None).await.unwrap();if slots.as_array().unwrap().iter().all(|s|s["is_processing"]==false){idle=true;break}tokio::time::sleep(Duration::from_millis(500)).await;}assert!(idle,"startup model did not become idle");
   crate::model_action(root.into(),profile_id.into(),"load".into()).await.unwrap();
   let mut loaded=false;for _ in 0..100{let s=crate::server_snapshot(root.into()).await.unwrap();if s["profiles"].as_array().unwrap().iter().any(|v|v["id"]==profile_id&&v["state"]=="loaded"){loaded=true;break}tokio::time::sleep(Duration::from_millis(300)).await;}assert!(loaded,"split model did not load");
  }));drop(restore);assert_eq!(fs::read(config).unwrap(),original);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
 #[test] #[ignore = "downloads a real 0.5B chat model to D:, registers it and tests chat; keeps the model"]
 fn live_automatic_download_register_and_chat(){
  let root=r"D:\AI\Server".to_owned();let model_root=r"D:\AI\Models".to_owned();let repo="Qwen/Qwen2.5-0.5B-Instruct-GGUF";let file="qwen2.5-0.5b-instruct-q4_k_m.gguf";
  let target=Path::new(&model_root).join("Qwen/Qwen2.5-0.5B-Instruct-GGUF").join(file);assert!(!target.exists(),"Test model already exists; refusing overwrite");
  let outcome=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let details=hub_details(repo.into(),None).await.unwrap();let revision=details["revision"].as_str().unwrap().to_owned();
   println!("Starte Testdownload ({} Bytes)",details["files"].as_array().unwrap().iter().find(|v|v["path"]==file).unwrap()["size"]);
   start_download(repo.into(),revision,file.into(),model_root.clone(),None,Some(root.clone())).await.unwrap();
   let mut last=String::new();let mut done=false;
   for n in 0..3600 {let j=download_status().unwrap();let state=j["status"].as_str().unwrap_or("");if state!=last {println!("Teststatus: {}",state);last=state.to_owned();}
    if state=="complete" {assert!(j["message"].as_str().unwrap_or("").contains("automatisch hinzugefügt"),"{}",j["message"]);done=true;break}
    if state=="error" {panic!("Downloadfehler: {}",j["message"])}
    if state=="registration_pending" && n%50==0 {let _=reconcile_auto_models(root.clone(),model_root.clone()).await;}
    tokio::time::sleep(Duration::from_millis(100)).await;
   }
   assert!(done,"automatische Einrichtung nicht abgeschlossen");assert!(target.is_file());
   let snapshot=crate::server_snapshot(root.clone()).await.unwrap();let profile=snapshot["profiles"].as_array().unwrap().iter().find(|p|p["path"].as_str().is_some_and(|v|v.replace('\\',"/").eq_ignore_ascii_case(&target.to_string_lossy().replace('\\',"/")))).expect("automatic profile missing");
   let id=profile["id"].as_str().unwrap().to_owned();assert_eq!(profile["configuredContext"],8192);println!("Automatisch hinzugefügt: {id}");
   let mut switched=false;for _ in 0..90 {match crate::model_action(root.clone(),id.clone(),"load".into()).await {Ok(_)=>{switched=true;break},Err(e) if e.contains("bearbeitet gerade")||e.contains("noch nicht abgeschlossen")=>tokio::time::sleep(Duration::from_secs(1)).await,Err(e)=>panic!("Laden fehlgeschlagen: {e}")}}assert!(switched,"Server blieb belegt");
   let c=crate::client().unwrap();let body=json!({"model":id,"messages":[{"role":"user","content":"What is 2+2? Reply with only the digit."}],"temperature":0,"max_tokens":32});
   let response=c.post("http://127.0.0.1:11113/v1/chat/completions").timeout(Duration::from_secs(90)).json(&body).send().await.unwrap();assert!(response.status().is_success());let answer:Value=response.json().await.unwrap();assert_eq!(answer["model"],id);let text=answer.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or("");assert!(text.contains('4'),"Chatantwort enthielt nicht das erwartete Ergebnis");println!("Chatantwort und Modell-ID geprüft.");
  }));
  let restored=tauri::async_runtime::block_on(async{for _ in 0..90{match crate::model_action(root.clone(),"qwen3.8-27b-8k".into(),"load".into()).await{Ok(_)=>return true,Err(e) if e.contains("bearbeitet gerade")||e.contains("noch nicht abgeschlossen")=>tokio::time::sleep(Duration::from_secs(1)).await,Err(_)=>return false}}false});
  assert!(restored,"Das ursprüngliche Qwen-8K-Profil konnte nicht wiederhergestellt werden.");if let Err(e)=outcome{std::panic::resume_unwind(e)}
 }
 #[test] #[ignore = "rechecks a known verified model and its existing live profile"]
 fn live_registration_recovery_does_not_duplicate_or_restart(){
  let root=r"D:\AI\Server".to_owned();let models=r"D:\AI\Models".to_owned();let path=Path::new(&models).join("Qwen/Qwen2.5-0.5B-Instruct-GGUF/qwen2.5-0.5b-instruct-q4_k_m.gguf");
  assert!(path.is_file(),"first run live_automatic_download_register_and_chat");let marker=marker_path(&path).unwrap();assert!(!marker.exists(),"refusing to overwrite a pending marker");
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_file(&self.0);}}let _cleanup=Cleanup(marker.clone());
  let m=Manifest{repo:"Qwen/Qwen2.5-0.5B-Instruct-GGUF".into(),revision:"9217f5db79a29953eb74d5343926648285ec7e67".into(),file:"qwen2.5-0.5b-instruct-q4_k_m.gguf".into(),size:491400032,sha256:"74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db".into()};
  fs::OpenOptions::new().write(true).create_new(true).open(&marker).unwrap().write_all(&serde_json::to_vec(&m).unwrap()).unwrap();
  let before=fs::read_to_string(Path::new(&root).join("config/router.pid")).unwrap();
  tauri::async_runtime::block_on(async{let messages=reconcile_auto_models(root.clone(),models).await.unwrap();assert!(messages.iter().any(|v|v.contains("qwen2.5-0.5b-instruct-q4_k_m-8k")));});
  assert!(!marker.exists());assert_eq!(before,fs::read_to_string(Path::new(&root).join("config/router.pid")).unwrap());
 }
 #[test] #[ignore = "downloads a 1.2 MB public GGUF test fixture from Hugging Face"]
 fn real_small_gguf_is_downloaded_verified_and_never_overwritten(){
  let temp=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("hub-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&temp).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(temp.clone());
  tauri::async_runtime::block_on(async{
   let details=hub_details("ggml-org/models".into(),None).await.unwrap();let revision=details["revision"].as_str().unwrap().to_string();let file="tinyllamas/stories260K.gguf";
   assert!(details["files"].as_array().unwrap().iter().any(|v|v["path"]==file));
   start_download("ggml-org/models".into(),revision.clone(),file.into(),temp.to_string_lossy().into_owned(),None,Some("server-not-present".into())).await.unwrap();
   let mut complete=false;for _ in 0..600{let state=download_status().unwrap();if state["status"]=="complete"{assert!(state["message"].as_str().unwrap().contains("unbekannt"));complete=true;break}if state["status"]=="error"{panic!("download failed: {}",state["message"])}tokio::time::sleep(Duration::from_millis(100)).await;}assert!(complete);
   let target=temp.join("ggml-org/models/tinyllamas/stories260K.gguf");assert_eq!(fs::metadata(&target).unwrap().len(),1185376);
   assert!(start_download("ggml-org/models".into(),revision.clone(),file.into(),temp.to_string_lossy().into_owned(),None,None).await.is_err());
   let data=fs::read(&target).unwrap();let part=target.with_file_name("stories260K.gguf.nms-part");let manifest=target.with_file_name("stories260K.gguf.nms-part.json");
   fs::remove_file(&target).unwrap();fs::write(&part,&data[..data.len()/2]).unwrap();fs::write(&manifest,serde_json::to_vec(&Manifest{repo:"ggml-org/models".into(),revision:revision.clone(),file:file.into(),size:data.len() as u64,sha256:"270cba1bd5109f42d03350f60406024560464db173c0e387d91f0426d3bd256d".into()}).unwrap()).unwrap();
   let pending=pending_downloads(temp.to_string_lossy().into_owned()).unwrap();assert_eq!(pending.len(),1);assert_eq!(pending[0]["file"],file);assert_eq!(pending[0]["downloaded"],data.len()/2);
   start_download("ggml-org/models".into(),revision.clone(),file.into(),temp.to_string_lossy().into_owned(),None,None).await.unwrap();
   pause_download().unwrap();let mut paused=false;for _ in 0..100{let state=download_status().unwrap();if state["status"]=="paused"{paused=true;break}tokio::time::sleep(Duration::from_millis(50)).await;}assert!(paused,"download did not pause promptly");
   start_download("ggml-org/models".into(),revision,file.into(),temp.to_string_lossy().into_owned(),None,None).await.unwrap();
   let mut resumed=false;for _ in 0..600{let state=download_status().unwrap();if state["status"]=="complete"{resumed=true;break}if state["status"]=="error"{panic!("resume failed: {}",state["message"])}tokio::time::sleep(Duration::from_millis(100)).await;}assert!(resumed);assert_eq!(fs::read(&target).unwrap(),data);
  });
 }
 #[test] #[ignore = "downloads a 105 MB chat model and temporarily restarts the live model server"]
 fn live_catalog_download_auto_register_and_chat_restores_server(){
  let temp=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("catalog-e2e-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&temp).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(temp.clone());
  let root=r"D:\AI\Server";let config=Path::new(root).join("config/models.ini");let original=fs::read(&config).unwrap();
  struct Restore{root:String,path:PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}
  let restore=Restore{root:root.into(),path:config.clone(),bytes:original.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let repo="bartowski/SmolLM2-135M-Instruct-GGUF";let file="SmolLM2-135M-Instruct-Q4_K_M.gguf";let d=hub_details(repo.into(),None).await.unwrap();assert_eq!(d["pipeline"],"text-generation");let rev=d["revision"].as_str().unwrap().to_owned();
   start_download(repo.into(),rev,file.into(),temp.to_string_lossy().into_owned(),None,Some(root.into())).await.unwrap();
   let mut profile=None;for _ in 0..3600 {let job=download_status().unwrap();match job["status"].as_str().unwrap_or(""){"complete"=>{profile=job["message"].as_str().and_then(|s|s.split("hinzugefügt: ").nth(1)).map(str::to_owned);break},"error"|"registration_pending"=>panic!("{}",job["message"]),_=>tokio::time::sleep(Duration::from_millis(100)).await}}
   let id=profile.expect("automatische Profilanlage nicht bestätigt");let target=temp.join(repo).join(file);assert!(target.is_file());assert!(info_path(&target).unwrap().is_file());assert!(!marker_path(&target).unwrap().exists());
   for _ in 0..100 {let s=crate::server_snapshot(root.into()).await.unwrap();if s["profiles"].as_array().unwrap().iter().any(|p|p["id"]==id){break}tokio::time::sleep(Duration::from_millis(300)).await;}
   let mut loaded=false;for _ in 0..120{match crate::model_action(root.into(),id.clone(),"load".into()).await{Ok(_)=>{loaded=true;break},Err(e) if e.contains("bearbeitet gerade")||e.contains("noch nicht abgeschlossen")=>tokio::time::sleep(Duration::from_secs(1)).await,Err(e)=>panic!("Laden: {e}")}}assert!(loaded,"Modell nicht geladen");
   let c=crate::client().unwrap();let response=c.post("http://127.0.0.1:11113/v1/chat/completions").timeout(Duration::from_secs(90)).json(&json!({"model":id,"messages":[{"role":"user","content":"Say hello."}],"max_tokens":24})).send().await.unwrap();assert!(response.status().is_success());let answer:Value=response.json().await.unwrap();assert_eq!(answer["model"],id);assert!(!answer.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or("").trim().is_empty());
  }));drop(restore);assert_eq!(fs::read(config).unwrap(),original);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
 #[test] #[ignore = "downloads a small vision model and projector and temporarily restarts the live model server"]
 fn live_vision_download_manual_projector_and_chat(){
  let temp=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("catalog-vision-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&temp).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(temp.clone());
  let root=r"D:\AI\Server";let config=Path::new(root).join("config/models.ini");let original=fs::read(&config).unwrap();
  struct Restore{root:String,path:PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}
  let restore=Restore{root:root.into(),path:config.clone(),bytes:original.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let repo="ggml-org/SmolVLM2-256M-Video-Instruct-GGUF";let model="SmolVLM2-256M-Video-Instruct-Q4_K_M.gguf";let projector="mmproj-SmolVLM2-256M-Video-Instruct-Q8_0.gguf";
   let d=hub_details(repo.into(),None).await.unwrap();assert_eq!(d["pipeline"],"image-text-to-text");let rev=d["revision"].as_str().unwrap().to_owned();
   for file in [model,projector] {start_download(repo.into(),rev.clone(),file.into(),temp.to_string_lossy().into_owned(),None,Some(root.into())).await.unwrap();let mut done=false;for _ in 0..3600 {let j=download_status().unwrap();match j["status"].as_str().unwrap_or(""){"complete"=>{done=true;break},"error"|"registration_pending"=>panic!("{}",j["message"]),_=>tokio::time::sleep(Duration::from_millis(100)).await}}assert!(done);}
   let model_path=temp.join(repo).join(model);let projector_path=temp.join(repo).join(projector);assert!(!marker_path(&model_path).unwrap().exists());assert!(!marker_path(&projector_path).unwrap().exists());
   let added=crate::profiles::add_local_model(root.into(),temp.to_string_lossy().into_owned(),model_path.to_string_lossy().into_owned(),None).await.unwrap();let id=added.split("API-Modell-ID: ").nth(1).unwrap().to_owned();let before=crate::profiles::get_profile_settings(root.into(),id.clone()).unwrap();let mut after=before.clone();after.projector=Some(projector_path.to_string_lossy().into_owned());crate::profiles::set_profile_settings(root.into(),id.clone(),temp.to_string_lossy().into_owned(),before,after).await.unwrap();
   let mut loaded=false;for _ in 0..120 {match crate::model_action(root.into(),id.clone(),"load".into()).await {Ok(_)=>{loaded=true;break},Err(e) if e.contains("bearbeitet gerade")||e.contains("noch nicht abgeschlossen")=>tokio::time::sleep(Duration::from_secs(1)).await,Err(e)=>panic!("{e}")}}assert!(loaded);
   let image="data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAMCAgMCAgMDAwMEAwMEBQgFBQQEBQoHBwYIDAoMDAsKCwsNDhIQDQ4RDgsLEBYQERMUFRUVDA8XGBYUGBIUFRT/2wBDAQMEBAUEBQkFBQkUDQsNFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBT/wAARCACAAIADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwD50ooor8MP9UwooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigD/2Q==";
   let response=crate::client().unwrap().post("http://127.0.0.1:11113/v1/chat/completions").timeout(Duration::from_secs(120)).json(&json!({"model":id,"messages":[{"role":"user","content":[{"type":"text","text":"Describe the image briefly."},{"type":"image_url","image_url":{"url":image}}]}],"max_tokens":32})).send().await.unwrap();let status=response.status();let body:Value=response.json().await.unwrap();assert!(status.is_success(),"{body}");assert!(!body.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or("").trim().is_empty(),"{body}");
  }));drop(restore);assert_eq!(fs::read(config).unwrap(),original);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
}
