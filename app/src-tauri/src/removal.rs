use crate::{profiles,OperationGuard};
use serde::{Deserialize,Serialize};
use std::{collections::HashSet,fs,path::{Path,PathBuf}};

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
fn is_missing_model(path:&Path,root:&Path)->Result<bool,String>{
 match fs::symlink_metadata(path) {
  Ok(_) => return Ok(false),
  Err(error) if error.kind()==std::io::ErrorKind::NotFound => {},
  Err(_) => return Err(format!("Datei nicht lesbar: {}",path.display())),
 }
 for parent in path.ancestors().skip(1) {
  match dunce::canonicalize(parent) {
   Ok(resolved) if resolved.is_dir() && resolved.starts_with(root) => return Ok(true),
   Ok(_) => return Err("Datei liegt außerhalb des gewählten Modellordners.".into()),
   Err(error) if error.kind()==std::io::ErrorKind::NotFound => {},
   Err(_) => return Err("Dateipfad nicht auflösbar.".into()),
  }
 }
 Err("Dateipfad nicht auflösbar.".into())
}
pub(crate) fn sections(text:&str)->Result<Vec<(Option<String>,String)>,String>{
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
pub(crate) fn section_model(section:&str)->Result<Option<String>,String>{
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
 let model_path=Path::new(&model);
 let native=crate::model_package_recipe::native_strata(&model)
     && selected.1.lines().any(|line|line.split_once('=').is_some_and(|(key,_)|key.trim().eq_ignore_ascii_case("# nms-strata")));
 if !model_path.is_absolute()||(!model.to_ascii_lowercase().ends_with(".gguf")&&!native){return Err("Modelldatei muss einen absoluten GGUF- oder Strata-Pfad haben.".into())}
 if is_missing_model(model_path,&root)? {
  let selected=selected.0.clone().ok_or("Das Modellprofil wurde nicht gefunden.")?;
  let updated=parts.into_iter().filter(|(name,_)|name.as_deref()!=Some(selected.as_str())).map(|(_,section)|section).collect();
  return Ok((RemovalPlan{model_path:model,profiles:vec![selected],files:Vec::new()},updated));
 }
 let main=safe_file(model_path,&root)?;
 let mut ids=Vec::new();let mut updated=String::new();
 for (name,section) in parts{
  let matches=if let Some(path)=section_model(&section)?{
   match dunce::canonicalize(&path){
    Ok(resolved)=>same(&resolved,&main),
    Err(error) if error.kind()==std::io::ErrorKind::NotFound=>false,
    Err(_)=>return Err(format!("Ein Profil verweist auf eine nicht lesbare Modelldatei: {path}. Bitte zuerst prüfen.")),
   }
  }else{false};
  if matches {ids.push(name.ok_or("Modelldatei außerhalb eines Profils ist nicht unterstützt.")?)}else{updated.push_str(&section)}
 }
 if ids.is_empty(){return Err("Keine zugehörigen Profile gefunden.".into())}
 let mut files=vec![main.clone()];
 let filename=main.file_name().and_then(|v|v.to_str()).ok_or("Ungültiger Dateiname.")?;
 if !native && let Some((left,right))=filename.rsplit_once("-of-"){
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
#[tauri::command]
pub async fn remove_model(server_root:String,model_root:String,id:String,expected:RemovalPlan)->Result<String,String>{
 let _guard=OperationGuard::acquire()?;
 if crate::tray::active_download(){return Err("Bitte den laufenden Download zuerst abschließen oder pausieren.".into())}
 let config=Path::new(&server_root).join("config/models.ini");let old=fs::read(&config).map_err(|_|"Profilkonfiguration nicht lesbar.")?;
 let text=std::str::from_utf8(&old).map_err(|_|"Profilkonfiguration ist nicht UTF-8.")?;let (actual,updated)=make_plan(text,Path::new(&model_root),&id)?;
 if actual!=expected{return Err("Modell oder Profilzuordnung hat sich geändert. Bitte den Löschvorgang erneut öffnen.".into())}
 if actual.files.is_empty() {
  let ownership=crate::ownership::check(server_root.clone()).await?;
  if let Some(conflict)=ownership.conflict{return Err(conflict)}
  if !ownership.router {
   if make_plan(text,Path::new(&model_root),&id)?.0!=expected{return Err("Modell oder Profilzuordnung hat sich geändert. Bitte den Löschvorgang erneut öffnen.".into())}
   crate::bulk_planner::commit_config(&config,&old,updated.as_bytes())?;
   return Ok("Verwaistes Modellprofil entfernt.".into());
  }
 }
 let result=profiles::apply_local_profile_change(&server_root,&old,&updated,&actual.profiles,&actual.files,Some(&model_root)).await?;
 if !result.retained.is_empty(){
     return Err(format!("Profile entfernt, aber diese zwischengespeicherten Dateien konnten nicht gelöscht werden: {}",result.retained.join(", ")));
 }
 if actual.files.is_empty() { return Ok("Verwaistes Modellprofil entfernt.".into()); }
 Ok(format!("Modell und {} zugehörige Profile entfernt. Vision-Zusatzdateien bleiben erhalten.",actual.profiles.len()))
}

#[cfg(test)] mod tests{
 use super::*;
 use std::time::{SystemTime,UNIX_EPOCH};
 #[test]
 fn missing_model_removes_only_the_selected_profile() {
  let dir=std::env::temp_dir().join(format!("nms-orphan-{}",getrandom::u64().unwrap()));
  fs::create_dir(&dir).unwrap();
  let missing=dir.join("old/removed.gguf");
  let keep=dir.join("keep.gguf");
  fs::write(&keep,b"retained").unwrap();
  let ini=format!("version = 1\n[old]\nmodel = {}\n[second]\nmodel = {}\n[keep]\nmodel = {}\n",
    missing.display(),missing.display(),keep.display());
  let (plan,updated)=make_plan(&ini,&dir,"old").unwrap();
  assert_eq!(plan.profiles,["old"]);
  assert!(plan.files.is_empty());
  assert!(!updated.contains("[old]"));
  assert!(updated.contains("[second]"));
  assert!(updated.contains("[keep]"));
  assert_ne!(make_plan(&ini,&dir,"keep").unwrap().0.files,plan.files);
  assert_eq!(fs::read(&keep).unwrap(),b"retained");
  assert!(make_plan(&ini.replace(&missing.display().to_string(),&dir.with_extension("gguf").display().to_string()),&dir,"old").is_err());
  fs::remove_file(keep).unwrap();
  fs::remove_dir(dir).unwrap();
 }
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
  let plan=prepare_model_removal(crate::test_paths::SERVER.as_str().into(),crate::test_paths::MODELS.as_str().into(),"qwen3.8-27b-8k".into()).unwrap();
  assert!(plan.profiles.iter().any(|p|p=="qwen3.8-27b-8k"));assert!(plan.profiles.iter().any(|p|p=="qwen3.8-27b-16k"));assert!(Path::new(&plan.model_path).is_file());
 }
 #[test]
 #[ignore = "requires a dedicated local gateway with two workers and generated model fixtures"]
 fn managed_desktop_edit_and_remove_keep_the_other_model_loaded() {
    let root=PathBuf::from(std::env::var_os("NMS_TEST_PROFILE_ROOT").expect("isolated NMS root"));
    let root=dunce::canonicalize(root).unwrap();
    assert!(root.file_name().unwrap().to_string_lossy().starts_with("acceptance-live-profile-"));
    assert_eq!(fs::read_to_string(root.join("test-fixture")).unwrap(),"isolated profiles");
    let root=root.to_string_lossy().into_owned();
    let models=Path::new(&root).join("models").to_string_lossy().into_owned();
    tauri::async_runtime::block_on(async {
        let network=crate::network_control::read(&root).unwrap().unwrap();
        let client=crate::client().unwrap();
        let address=format!("http://127.0.0.1:{}",network.http_port);
        let catalog_url=format!("{address}/v1/models");
        let catalog=|| crate::get_json(&client,&catalog_url,&None);
        let state=|data:&serde_json::Value,id:&str| data["data"].as_array().unwrap().iter()
            .find(|m| m["id"]==id).map(|m| m["status"]["value"].clone());
        let prior=catalog().await.unwrap();
        assert_eq!(state(&prior,"target"),Some(serde_json::json!("loaded")));
        assert_eq!(state(&prior,"keep"),Some(serde_json::json!("loaded")));

        let original=profiles::get_profile_settings(root.clone(),"target".into()).unwrap();
        let mut settings=serde_json::to_value(&original).unwrap();
        settings["context"]=serde_json::json!(2048);
        profiles::set_profile_settings(root.clone(),"target".into(),models.clone(),original,
            serde_json::from_value(settings).unwrap()).await.unwrap();
        let after=catalog().await.unwrap();
        assert_eq!(state(&after,"target"),Some(serde_json::json!("unloaded")));
        assert_eq!(state(&after,"keep"),Some(serde_json::json!("loaded")));
        let result=crate::get_json(&client,&format!("{address}/props?model=target"),&None).await.unwrap();
        assert_eq!(result["default_generation_settings"]["n_ctx"],2048);

        let plan=prepare_model_removal(root.clone(),models.clone(),"target".into()).unwrap();
        assert_eq!(plan.profiles,["target","target-alias"]);
        remove_model(root,models.clone(),"target".into(),plan).await.unwrap();
        let after=catalog().await.unwrap();
        assert_eq!(state(&after,"keep"),Some(serde_json::json!("loaded")));
        assert_eq!(state(&after,"target"),None);
        assert_eq!(state(&after,"target-alias"),None);
        assert!(!Path::new(&models).join("target.gguf").exists());
        assert!(Path::new(&models).join("keep.gguf").is_file());
    });
 }
}
