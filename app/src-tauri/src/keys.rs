use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{fs,io::Write,path::Path,process::Stdio,time::Duration};

fn id(secret:&str)->String {Sha256::digest(secret.as_bytes()).iter().map(|b|format!("{b:02x}")).collect()}
fn secrets(root:&str)->Result<Vec<String>,String>{let path=super::key_path(root);if !path.exists(){return Ok(vec![])} let text=fs::read_to_string(path).map_err(|_|"Schlüsseldatei nicht lesbar.")?;let list:Vec<String>=text.lines().map(str::trim).filter(|s|!s.is_empty()).map(str::to_owned).collect();if list.iter().any(|s|s.contains(char::is_whitespace)){return Err("Ungültige Schlüsseldatei.".into())}Ok(list)}
fn names(root:&str)->Value {fs::read(Path::new(root).join("security/api-key-names.json")).ok().and_then(|b|serde_json::from_slice(&b).ok()).filter(Value::is_object).unwrap_or(json!({}))}
fn management_path(root:&str,advanced:bool) -> std::path::PathBuf {
    Path::new(root).join(if advanced { "security/advanced-profile-management-keys.json" } else { "security/profile-management-keys.json" })
}
fn management_keys(root:&str,advanced:bool) -> Result<Vec<String>,String> {
    match fs::read(management_path(root,advanced)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_|"Freigaben der Profilverwaltung sind ungültig.".into()),
        Err(error) if error.kind()==std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(_) => Err("Freigaben der Profilverwaltung sind nicht lesbar.".into()),
    }
}
fn change_management_key(root:&str,hash:Option<&str>,grant:bool,advanced:bool) -> Result<String,String> {
    let hash = hash.filter(|hash| secrets(root).is_ok_and(|keys|keys.iter().any(|key|id(key)==*hash)))
        .ok_or("Schlüssel nicht gefunden.")?;
    let mut keys = management_keys(root,advanced)?;
    keys.retain(|key| key!=hash);
    if grant { keys.push(hash.to_owned()); }
    let file = management_path(root,advanced);
    let temp = file.with_extension(format!("json.new-{:016x}",getrandom::u64().map_err(|e|e.to_string())?));
    let bytes = serde_json::to_vec(&keys).map_err(|e|e.to_string())?;
    let mut handle = fs::OpenOptions::new().write(true).create_new(true).open(&temp)
        .map_err(|_|"Freigabe konnte nicht vorbereitet werden.")?;
    let result = handle.write_all(&bytes).and_then(|_|handle.sync_all());
    drop(handle);
    if result.and_then(|_|fs::rename(&temp,&file)).is_err() {
        let _ = fs::remove_file(&temp);
        return Err("Freigabe konnte nicht gespeichert werden.".into());
    }
    Ok(match (grant,advanced) {
        (true,true) => "Erweiterte Profilverwaltung für diesen Schlüssel erlaubt.",
        (false,true) => "Freigabe für erweiterte Profilverwaltung entfernt.",
        (true,false) => "Profilverwaltung für diesen Schlüssel erlaubt.",
        (false,false) => "Freigabe für Profilverwaltung entfernt.",
    }.into())
}

#[tauri::command]
pub fn list_api_keys(server_root:String)->Result<Vec<Value>,String>{
 let names=names(&server_root);
 let management=management_keys(&server_root,false)?;
 let advanced=management_keys(&server_root,true)?;
 Ok(secrets(&server_root)?.iter().enumerate().map(|(i,s)|{
   let hash=id(s);
   json!({"id":hash,"name":names.get(&hash).and_then(Value::as_str).unwrap_or(if i==0{"Bisheriger Schlüssel"}else{"API-Schlüssel"}),
          "profileManagement":management.contains(&hash),"advancedProfileManagement":advanced.contains(&hash)})
 }).collect())
}
#[tauri::command]
pub async fn change_api_key(server_root:String,action:String,key_id:Option<String>,name:Option<String>)->Result<String,String>{
 let _guard=super::OperationGuard::acquire()?;
 tauri::async_runtime::spawn_blocking(move||{
  if let Some((grant,advanced))=match action.as_str() {
    "grant-profile-management" => Some((true,false)),
    "revoke-profile-management" => Some((false,false)),
    "grant-advanced-profile-management" => Some((true,true)),
    "revoke-advanced-profile-management" => Some((false,true)),
    _ => None,
  } {
    return change_management_key(&server_root,key_id.as_deref(),grant,advanced);
  }
  let mut keys=secrets(&server_root)?;let mut labels=names(&server_root);let path=super::key_path(&server_root);let labels_path=Path::new(&server_root).join("security/api-key-names.json");
  if action=="copy" {let key=keys.iter().find(|s|Some(id(s).as_str())==key_id.as_deref()).ok_or("Schlüssel nicht gefunden.")?;let mut p=super::background_command("clip.exe").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_|"Zwischenablage nicht verfügbar.")?;p.stdin.take().ok_or("Zwischenablage nicht verfügbar.")?.write_all(key.as_bytes()).map_err(|_|"Kopieren fehlgeschlagen.")?;if !p.wait().map_err(|_|"Kopieren fehlgeschlagen.")?.success(){return Err("Kopieren fehlgeschlagen.".into())}return Ok("Schlüssel kopiert.".into())}
  if action=="create" {let label=name.as_deref().unwrap_or("").trim();if label.is_empty()||label.chars().count()>60||label.chars().any(char::is_control){return Err("Bitte einen Namen mit höchstens 60 Zeichen eingeben.".into())}let secret=super::make_secret()?;labels[id(&secret)]=json!(label);keys.push(secret);}
  else if action=="remove" {let i=keys.iter().position(|s|Some(id(s).as_str())==key_id.as_deref()).ok_or("Schlüssel nicht gefunden.")?;let hash=id(&keys[i]);keys.remove(i);labels.as_object_mut().unwrap().remove(&hash);}
  else{return Err("Ungültige Schlüsselaktion.".into())}
  let active=super::access_settings(&server_root)?["apiKeyEnabled"]==true;if active&&keys.is_empty(){return Err("Der letzte Schlüssel kann bei aktiviertem Schlüsselmodus nicht entfernt werden. Bitte zuerst den Schlüsselmodus deaktivieren.".into())}
  let old=fs::read(&path).ok();let old_labels=fs::read(&labels_path).ok();
  let port=super::network_control::read(&server_root)?.as_ref().map(|n|n.internal_port).unwrap_or(11111);let running=std::net::TcpStream::connect_timeout(&format!("127.0.0.1:{port}").parse().unwrap(),Duration::from_millis(500)).is_ok();
  if active&&running{super::launcher(&server_root,"stop")?}
  let update=(||->Result<(),String>{fs::write(&path,keys.join("\n")+"\n").map_err(|_|"Schlüsseldatei konnte nicht gespeichert werden.")?;fs::write(&labels_path,serde_json::to_vec(&labels).map_err(|e|e.to_string())?).map_err(|_|"Schlüsselnamen konnten nicht gespeichert werden.")?;if active&&running{super::launcher(&server_root,"start")?}Ok(())})();
  if let Err(e)=update {let restore=|p:&Path,v:Option<Vec<u8>>|->Result<(),String>{match v{Some(b)=>fs::write(p,b).map_err(|e|e.to_string()),None=>if p.exists(){fs::remove_file(p).map_err(|e|e.to_string())}else{Ok(())}}};let a=restore(&path,old);let b=restore(&labels_path,old_labels);let c=if active&&running&&a.is_ok(){super::launcher(&server_root,"start")}else{Ok(())};return Err(format!("Schlüsseländerung fehlgeschlagen: {e}. Wiederherstellung: {}",if a.is_ok()&&b.is_ok()&&c.is_ok(){"erfolgreich"}else{"fehlgeschlagen; Server prüfen"}))}
  Ok(if action=="create"{"API-Schlüssel erstellt."}else{"API-Schlüssel entfernt."}.into())
 }).await.map_err(|e|e.to_string())?
}
#[cfg(test)] mod tests {
 use super::*;
 #[test] fn manages_several_keys_without_exposing_them(){tauri::async_runtime::block_on(async{
  let root=std::env::temp_dir().join(format!("nms-keys-test-{}",std::process::id()));fs::create_dir_all(root.join("security")).unwrap();fs::create_dir_all(root.join("config")).unwrap();fs::write(root.join("config/server-access.json"),r#"{"apiKeyEnabled":false}"#).unwrap();fs::write(root.join("security/api-key.txt"),"legacy-key").unwrap();let r=root.to_str().unwrap().to_string();
  change_api_key(r.clone(),"create".into(),None,Some("Nemory".into())).await.unwrap();let list=list_api_keys(r.clone()).unwrap();assert_eq!(list.len(),2);assert_eq!(list[1]["name"],"Nemory");let raw=fs::read_to_string(root.join("security/api-key.txt")).unwrap();assert!(raw.starts_with("legacy-key\nNMS-"));assert!(!serde_json::to_string(&list).unwrap().contains("legacy-key"));
  let key_id=list[1]["id"].as_str().unwrap().to_owned();
  assert_eq!(list[0]["profileManagement"],false);
  assert_eq!(list[1]["profileManagement"],false);
  change_api_key(r.clone(),"grant-profile-management".into(),Some(key_id.clone()),None).await.unwrap();
  let listed=list_api_keys(r.clone()).unwrap();
  assert_eq!(listed[1]["profileManagement"],true);
  assert_eq!(listed[0]["profileManagement"],false);
  assert_eq!(fs::read_to_string(root.join("security/api-key.txt")).unwrap(),raw);
  assert!(!fs::read_to_string(management_path(&r,false)).unwrap().contains(&secrets(&r).unwrap()[1]));
  change_api_key(r.clone(),"revoke-profile-management".into(),Some(key_id.clone()),None).await.unwrap();
  assert_eq!(list_api_keys(r.clone()).unwrap()[1]["profileManagement"],false);
  change_api_key(r.clone(),"grant-advanced-profile-management".into(),Some(key_id.clone()),None).await.unwrap();
  assert_eq!(list_api_keys(r.clone()).unwrap()[1]["advancedProfileManagement"],true);
  assert_eq!(list_api_keys(r.clone()).unwrap()[1]["profileManagement"],false);
  change_api_key(r.clone(),"revoke-advanced-profile-management".into(),Some(key_id.clone()),None).await.unwrap();
  assert_eq!(list_api_keys(r.clone()).unwrap()[1]["advancedProfileManagement"],false);
  change_api_key(r.clone(),"remove".into(),Some(key_id),None).await.unwrap();assert_eq!(secrets(&r).unwrap(),vec!["legacy-key"]);fs::remove_dir_all(root).unwrap();
 });}
}
