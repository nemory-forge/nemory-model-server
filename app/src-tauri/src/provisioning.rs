//! First-run support. Never imports an existing installation or replaces user files.
use serde_json::{json,Value};
use std::{fs,io::Write,net::Ipv4Addr,path::{Path,PathBuf},process::Stdio};
use tauri::Manager;

pub(crate) fn private_directory(path:&Path)->Result<(),String>{
 let script=r#"$ErrorActionPreference='Stop'
$acl=New-Object System.Security.AccessControl.DirectorySecurity
$acl.SetAccessRuleProtection($true,$false)
$user=[Security.Principal.WindowsIdentity]::GetCurrent().User
$system=New-Object Security.Principal.SecurityIdentifier('S-1-5-18')
$inherit=[Security.AccessControl.InheritanceFlags]'ContainerInherit, ObjectInherit'
$propagate=[Security.AccessControl.PropagationFlags]::None
foreach($sid in @($user,$system)){$rule=[Security.AccessControl.FileSystemAccessRule]::new($sid,[Security.AccessControl.FileSystemRights]::FullControl,$inherit,$propagate,[Security.AccessControl.AccessControlType]::Allow);$acl.AddAccessRule($rule)}
$acl.SetOwner($user);Set-Acl -LiteralPath $env:NMS_PRIVATE_DIR -AclObject $acl
$verify=Get-Acl -LiteralPath $env:NMS_PRIVATE_DIR
if(-not $verify.AreAccessRulesProtected){throw 'Vererbung ist nicht geschützt.'}
foreach($entry in $verify.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier])){if($entry.IdentityReference.Value -notin @($user.Value,'S-1-5-18')){throw 'Unerwartete Berechtigung.'}}"#;
 let system=std::env::var_os("SystemRoot").unwrap_or_else(||"C:\\Windows".into());
 let module=PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/Modules");
 let result=crate::background_command("powershell.exe").args(["-NoLogo","-NoProfile","-NonInteractive","-Command",script])
  .env("NMS_PRIVATE_DIR",path).env("PSModulePath",module).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|_|"Berechtigungen konnten nicht gesetzt werden.")?;
 if !result.success(){return Err("Sicherheitsordner konnte nicht auf den aktuellen Windows-Benutzer beschränkt werden.".into())}Ok(())
}
fn copy_bundled(source:&Path,destination:&Path)->Result<(),String>{
 let metadata=fs::symlink_metadata(source).map_err(|_|"Mitgelieferte Laufzeit fehlt.")?;
 if metadata.file_type().is_symlink(){return Err("Verknüpfung in mitgelieferter Laufzeit ist nicht zulässig.".into())}
 if metadata.is_dir(){fs::create_dir(destination).map_err(|e|format!("Laufzeitordner konnte nicht angelegt werden: {e}"))?;
  for entry in fs::read_dir(source).map_err(|_|"Laufzeit nicht lesbar.")?{let entry=entry.map_err(|e|e.to_string())?;copy_bundled(&entry.path(),&destination.join(entry.file_name()))?;}
 }else if metadata.is_file(){let mut input=fs::File::open(source).map_err(|e|e.to_string())?;let mut output=fs::OpenOptions::new().write(true).create_new(true).open(destination).map_err(|e|format!("Laufzeitdatei konnte nicht angelegt werden: {e}"))?;std::io::copy(&mut input,&mut output).map_err(|e|format!("Laufzeit konnte nicht kopiert werden: {e}"))?;}else{return Err("Ungültiger Inhalt der mitgelieferten Laufzeit.".into())}Ok(())
}
fn write_new(path:impl AsRef<Path>,data:impl AsRef<[u8]>)->std::io::Result<()>{let mut f=fs::OpenOptions::new().write(true).create_new(true).open(path)?;f.write_all(data.as_ref())}
fn bundled_size(source:&Path)->Result<u64,String>{
 let metadata=fs::symlink_metadata(source).map_err(|_|"Mitgelieferte Laufzeit fehlt.")?;
 if metadata.file_type().is_symlink(){return Err("Verknüpfung in mitgelieferter Laufzeit ist nicht zulässig.".into())}
 if metadata.is_file(){return Ok(metadata.len())}
 if !metadata.is_dir(){return Err("Ungültiger Inhalt der mitgelieferten Laufzeit.".into())}
 let mut total=0u64;for entry in fs::read_dir(source).map_err(|_|"Laufzeit nicht lesbar.")?{total=total.checked_add(bundled_size(&entry.map_err(|e|e.to_string())?.path())?).ok_or("Laufzeit ist zu groß.")?;}Ok(total)
}
pub(crate) fn generate_certificate(ip:Ipv4Addr)->Result<(String,String),String>{
 let mut params=rcgen::CertificateParams::new(vec!["localhost".into(),"127.0.0.1".into(),ip.to_string()]).map_err(|_|"Zertifikatsnamen sind ungültig.")?;
 let now=time::OffsetDateTime::now_utc();params.not_before=now-time::Duration::minutes(5);params.not_after=now+time::Duration::days(730);
 let key=rcgen::KeyPair::generate().map_err(|_|"Zertifikatsschlüssel konnte nicht erzeugt werden.")?;
 let cert=params.self_signed(&key).map_err(|_|"Zertifikat konnte nicht erzeugt werden.")?;
 Ok((cert.pem(),key.serialize_pem()))
}
fn provision(payload:&Path,server:&Path,models:&Path,ip:Ipv4Addr)->Result<(),String>{
 if !server.is_absolute()||!models.is_absolute(){return Err("Bitte absolute Verzeichnispfade angeben.".into())}
 if server.components().any(|c|matches!(c,std::path::Component::ParentDir))||models.components().any(|c|matches!(c,std::path::Component::ParentDir)){return Err("Bitte Pfade ohne übergeordnete '..'-Bestandteile wählen.".into())}
 let norm=|p:&Path|p.to_string_lossy().replace('/',"\\").trim_end_matches('\\').to_lowercase();
 let raw_server=norm(server);let raw_models=norm(models);
 if raw_server==raw_models||raw_models.starts_with(&(raw_server.clone()+"\\"))||raw_server.starts_with(&(raw_models+"\\")){return Err("Bitte getrennte Server- und Modellordner wählen.".into())}
 if !payload.join("runtime/node.exe").is_file(){return Err("Die mitgelieferte Gateway-Laufzeit ist unvollständig.".into())}
 let bundled_bin=payload.join("bin");
 let parent=server.parent().ok_or("Serverordner ist ungültig.")?;fs::create_dir_all(parent).map_err(|e|if e.kind()==std::io::ErrorKind::PermissionDenied {"Der Serverordner kann hier nicht angelegt werden: Windows verweigert den Zugriff. Bitte einen beschreibbaren Ordner außerhalb von Programme wählen."}else{"Der übergeordnete Serverordner konnte nicht erstellt werden."})?;let parent=dunce::canonicalize(parent).map_err(|_|"Der übergeordnete Serverordner ist nicht zugänglich.")?;
 let leaf=server.file_name().ok_or("Serverordner ist ungültig.")?;let target=parent.join(leaf);
 let model_target=if models.exists(){dunce::canonicalize(models).map_err(|_|"Modellordner ist nicht zugänglich.")?}else{let p=models.parent().ok_or("Modellordner ist ungültig.")?;fs::create_dir_all(p).map_err(|_|"Der übergeordnete Modellordner konnte nicht erstellt werden.")?;dunce::canonicalize(p).map_err(|_|"Der übergeordnete Modellordner ist nicht zugänglich.")?.join(models.file_name().ok_or("Modellordner ist ungültig.")?)};
 let server_norm=norm(&target);let model_norm=norm(&model_target);
 if model_norm==server_norm||model_norm.starts_with(&(server_norm.clone()+"\\"))||server_norm.starts_with(&(model_norm+"\\")){return Err("Bitte getrennte Server- und Modellordner wählen.".into())}
 if models.exists(){if !models.is_dir(){return Err("Der Modellpfad ist kein Ordner.".into())}let m=dunce::canonicalize(models).map_err(|_|"Modellordner ist nicht zugänglich.")?;if m==parent||m.starts_with(&target){return Err("Bitte getrennte Server- und Modellordner wählen.".into())}}
 let bin_size=if bundled_bin.exists(){bundled_size(&bundled_bin)?}else{0};
 let required=bin_size.checked_add(bundled_size(&payload.join("runtime"))?).and_then(|v|v.checked_add(128*1024*1024)).ok_or("Laufzeit ist zu groß.")?;
 let available=crate::storage::model_storage(parent.to_string_lossy().into_owned())?["available"].as_u64().ok_or("Freier Speicherplatz ist unbekannt.")?;
 if available<required{return Err(format!("Zu wenig freier Speicherplatz im Serverordner: benötigt werden mindestens {:.2} GiB.",required as f64/(1024.0*1024.0*1024.0)))}
 match fs::symlink_metadata(&target){Ok(meta)=>{use std::os::windows::fs::MetadataExt;if !meta.is_dir()||meta.file_attributes()&0x400!=0{return Err("Bitte einen regulären Serverordner wählen.".into())}if fs::read_dir(&target).map_err(|_|"Serverordner ist nicht lesbar.")?.next().is_some(){return Err("Der Serverordner ist nicht leer. Bitte einen neuen oder leeren Ordner wählen; vorhandene Dateien bleiben erhalten.".into())}},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>fs::create_dir(&target).map_err(|e|if e.kind()==std::io::ErrorKind::PermissionDenied {"Der Serverordner kann hier nicht angelegt werden: Windows verweigert den Zugriff. Bitte einen beschreibbaren Ordner außerhalb von Programme wählen.".to_string()}else{format!("Serverordner konnte nicht erstellt werden: {e}")})?,Err(e)=>return Err(format!("Serverordner ist nicht zugänglich: {e}"))}
 let result=(||->Result<(),String>{
  for dir in ["config","logs","security","public","cache"]{fs::create_dir(target.join(dir)).map_err(|e|e.to_string())?}
  private_directory(&target.join("security"))?;
  if bundled_bin.exists(){copy_bundled(&bundled_bin,&target.join("bin"))?}else{fs::create_dir(target.join("bin")).map_err(|e|e.to_string())?}
  copy_bundled(&payload.join("runtime"),&target.join("runtime"))?;
  let (cert,key)=generate_certificate(ip)?;
  write_new(target.join("security/server-cert.pem"),cert).map_err(|_|"Zertifikat konnte nicht gespeichert werden.")?;
  write_new(target.join("security/server-key.pem"),key).map_err(|_|"Privater Zertifikatsschlüssel konnte nicht geschützt gespeichert werden.")?;
  write_new(target.join("config/models.ini"),"version = 1\n").map_err(|e|e.to_string())?;
  write_new(target.join("config/managed-runtime"),"Nemory managed runtime v1\n").map_err(|e|e.to_string())?;
  write_new(target.join("config/server-access.json"),br#"{"apiKeyEnabled":false}"#).map_err(|e|e.to_string())?;
  write_new(target.join("config/api-network.json"),serde_json::to_vec(&json!({"localEnabled":true,"lanEnabled":false,"lanAddress":ip.to_string(),"httpPort":11111,"httpsPort":11112,"internalPort":11113})).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
  write_new(target.join("launcher-v2.ps1"),include_str!("../../network/launcher-v2.ps1")).map_err(|e|e.to_string())?;
  write_new(target.join("network-gateway.cjs"),&crate::network_control::gateway_script()).map_err(|e|e.to_string())?;
  write_new(target.join("gpu-runtime.cjs"),include_str!("../../network/gpu-runtime.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("log-retention.cjs"),include_str!("../../network/log-retention.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("prompt-cache.cjs"),include_str!("../../network/prompt-cache.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("model-tracker.cjs"),include_str!("../../network/model-tracker.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("model-startup.cjs"),include_str!("../../network/model-startup.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("model-memory.cjs"),include_str!("../../network/model-memory.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("runtime-profile.cjs"),include_str!("../../network/runtime-profile.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("runtime-profile-settings.json"),include_str!("../../network/runtime-profile-settings.json")).map_err(|e|e.to_string())?;
  write_new(target.join("profile-metadata.cjs"),include_str!("../../network/profile-metadata.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("check-profile-capabilities.cjs"),include_str!("../../network/check-profile-capabilities.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("profile-context.cjs"),include_str!("../../network/profile-context.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("profile-management.cjs"),include_str!("../../network/profile-management.cjs")).map_err(|e|e.to_string())?;
  write_new(target.join("context-settings.json"),include_str!("../../network/context-settings.json")).map_err(|e|e.to_string())?;
  write_new(target.join("config/firewall-helper.ps1"),include_str!("../../network/firewall-helper.ps1")).map_err(|e|e.to_string())?;
  write_new(target.join("config/stop-console.ps1"),include_str!("../../network/stop-console.ps1")).map_err(|e|e.to_string())?;
  write_new(target.join("launcher.ps1"),"param([string]$Action='status')\r\n& (Join-Path $PSScriptRoot 'launcher-v2.ps1') -Action $Action\r\nexit $LASTEXITCODE\r\n").map_err(|e|e.to_string())?;
  fs::create_dir_all(models).map_err(|_|"Modellordner konnte nicht erstellt werden.")?;Ok(())
 })();
 result.map_err(|e|format!("Ersteinrichtung fehlgeschlagen: {e}. Der neu angelegte Serverordner kann unvollständig sein: {}",target.display()))
}
pub(crate) fn installation_identity(path:&Path)->Result<String,String>{
 use std::os::windows::io::AsRawHandle;
 use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle,BY_HANDLE_FILE_INFORMATION};
 let file=fs::File::open(path).map_err(|_|"Installationskennung ist nicht lesbar.")?;
 let mut info=BY_HANDLE_FILE_INFORMATION::default();
 if unsafe{GetFileInformationByHandle(file.as_raw_handle(),&mut info)}==0{return Err("Installationskennung ist nicht lesbar.".into())}
 Ok(format!("{:08x}-{:08x}{:08x}-{:08x}{:08x}",info.dwVolumeSerialNumber,info.nFileIndexHigh,info.nFileIndexLow,info.ftCreationTime.dwHighDateTime,info.ftCreationTime.dwLowDateTime))
}
/// Save locations per installation, retaining older model roots so the
/// uninstall review can show them rather than silently forgetting data.
#[tauri::command]
pub fn record_install_locations(app:tauri::AppHandle,server_root:Option<String>,model_root:String)->Result<(),String>{
 use winreg::{enums::HKEY_CURRENT_USER,RegKey};
 fn validate(value:&str)->Result<(),String>{let p=Path::new(value);if value.len()>32767||!p.is_absolute()||p.components().any(|c|matches!(c,std::path::Component::ParentDir)){return Err("Ungültiger Speicherort.".into())}Ok(())}
 if let Some(server_root)=&server_root{validate(server_root)?;}validate(&model_root)?;
 let resources=app.path().resource_dir().map_err(|_|"App-Verzeichnis ist nicht verfügbar.")?;let marker=resources.join("nms-installed.marker");
 if !marker.is_file(){return Ok(())}
 let id=installation_identity(&marker)?;
 let registry=RegKey::predef(HKEY_CURRENT_USER);let (key,_)=registry.create_subkey(format!("Software\\Nemory\\ModelServer\\Installations\\{id}")).map_err(|_|"Speicherorte konnten nicht vorgemerkt werden.")?;
 record_locations(&key,server_root,model_root)
}
fn record_locations(key:&winreg::RegKey,server_root:Option<String>,model_root:String)->Result<(),String>{
 fn updated_list(key:&winreg::RegKey,name:&str,path:String)->Result<String,String>{
  let raw:String=key.get_value(name).unwrap_or_else(|_|"[]".into());
  let mut current:Vec<String>=serde_json::from_str(&raw).map_err(|_|"Liste der Speicherorte ist beschädigt.")?;
  let normalize=|value:&str|value.replace('/',"\\").trim_end_matches('\\').to_lowercase();
  let normalized=normalize(&path);
  if !current.iter().any(|value|normalize(value)==normalized){
   if current.len()>=100{return Err("Zu viele gespeicherte Speicherorte.".into())}
   current.push(path);
  }
  serde_json::to_string(&current).map_err(|_|"Speicherorte konnten nicht vorgemerkt werden.".into())
 }
 let model_roots=updated_list(key,"ModelRoots",model_root)?;
 if let Some(server_root)=server_root{
  let server_roots=updated_list(key,"ServerRoots",server_root.clone())?;
  key.set_value("ServerRoot",&server_root).and_then(|_|key.set_value("ServerRoots",&server_roots))
   .map_err(|_|"Speicherorte konnten nicht vorgemerkt werden.")?;
 }
 key.set_value("ModelRoots",&model_roots).map_err(|_|"Speicherorte konnten nicht vorgemerkt werden.".into())
}
#[tauri::command]
pub fn setup_options(app:tauri::AppHandle)->Result<Value,String>{
 let resources=app.path().resource_dir().map_err(|_|"App-Verzeichnis nicht verfügbar.")?;let root=resources.join("runtime-payload");
 let default=PathBuf::from(std::env::var_os("ProgramData").ok_or("Der Windows-Programm-Datenordner ist nicht verfügbar.")?).join("Nemory Model Server");
 let marker=resources.join("nms-installed.marker");let installed=marker.is_file()||root.exists();let id=if marker.is_file(){Some(installation_identity(&marker)?)}else{None};
 let server=default.join("server");let existing=server.join("launcher.ps1").is_file()&&server.join("config").is_dir();
 Ok(json!({"existing":existing,"installed":installed,"installationId":id,"language":if installed{crate::localization::from_installation(&resources)}else{None},"available":root.join("runtime/node.exe").is_file(),"serverRoot":server.to_string_lossy(),"modelRoot":default.join("models").to_string_lossy()}))
}
#[tauri::command]
pub async fn setup_new_instance(app:tauri::AppHandle,server_root:String,model_root:String,lan_address:String)->Result<String,String>{
 let ip:Ipv4Addr=lan_address.parse().map_err(|_|"Bitte eine gültige IPv4-Adresse eingeben.")?;
 if !ip.is_private(){return Err("Bitte eine konkrete private IPv4-Adresse dieses PCs eingeben.".into())}
 let payload=app.path().resource_dir().map_err(|_|"App-Verzeichnis nicht verfügbar.")?.join("runtime-payload");
 tauri::async_runtime::spawn_blocking(move||{provision(&payload,Path::new(&server_root),Path::new(&model_root),ip)?;Ok("Server eingerichtet. Der Netzwerkzugriff ist zunächst ausgeschaltet und kann unter API & Zugang aktiviert werden.".into())}).await.map_err(|_|"Ersteinrichtung konnte nicht ausgeführt werden.".to_string())?
}

#[cfg(test)]
#[test]
fn remembered_locations_include_previous_server_and_model_folders(){
 use winreg::{enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS,REG_CREATED_NEW_KEY},RegKey};
 let root=RegKey::predef(HKEY_CURRENT_USER);let path=format!("Software\\NmsLocationTest-{}-{}",std::process::id(),getrandom::u64().unwrap());
 let (key,created)=root.create_subkey_with_flags(&path,KEY_ALL_ACCESS).unwrap();assert_eq!(created,REG_CREATED_NEW_KEY);
 record_locations(&key,Some(r"D:\AI\Server".into()),r"D:\AI\Models".into()).unwrap();
 record_locations(&key,Some(r"E:\Server".into()),r"E:\Models".into()).unwrap();
 record_locations(&key,Some(r"e:/server/".into()),r"e:/models/".into()).unwrap();
 let servers:Vec<String>=serde_json::from_str(&key.get_value::<String,_>("ServerRoots").unwrap()).unwrap();let models:Vec<String>=serde_json::from_str(&key.get_value::<String,_>("ModelRoots").unwrap()).unwrap();
 assert_eq!(servers.len(),2);assert_eq!(models.len(),2);
 record_locations(&key,None,r"D:\Weitere Modelle".into()).unwrap();
 assert_eq!(key.get_value::<String,_>("ServerRoot").unwrap(),r"e:/server/");
 assert_eq!(serde_json::from_str::<Vec<String>>(&key.get_value::<String,_>("ModelRoots").unwrap()).unwrap().len(),3);
 drop(key);root.delete_subkey(path).unwrap();
}

#[cfg(test)] mod tests{
 use super::*;
 #[test] fn new_installation_preserves_existing_files_and_has_unique_protected_certificate(){
  let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let test=base.join(format!("setup-fixture-{}",std::process::id()));
  fs::create_dir(&test).unwrap();let payload=test.join("payload");let bin=payload.join("bin");let runtime=payload.join("runtime");fs::create_dir_all(&bin).unwrap();fs::create_dir_all(&runtime).unwrap();fs::write(bin.join("llama-server.exe"),b"fixture").unwrap();fs::write(runtime.join("node.exe"),b"fixture").unwrap();
  let models=test.join("user models");fs::create_dir(&models).unwrap();fs::write(models.join("keep.gguf"),b"keep").unwrap();let server=test.join("server one");
  provision(&payload,&server,&models,"192.168.1.23".parse().unwrap()).unwrap();assert_eq!(fs::read(models.join("keep.gguf")).unwrap(),b"keep");assert!(server.join("security/server-key.pem").is_file());
  let cert=fs::read(server.join("security/server-cert.pem")).unwrap();assert!(reqwest::Certificate::from_pem(&cert).is_ok());
  let before=fs::read(server.join("config/models.ini")).unwrap();assert!(provision(&payload,&server,&models,"192.168.1.23".parse().unwrap()).is_err());assert_eq!(fs::read(server.join("config/models.ini")).unwrap(),before);
  assert!(server.join("bin/llama-server.exe").is_file());
  fs::remove_file(bin.join("llama-server.exe")).unwrap();fs::remove_dir(bin).unwrap();
  let other=test.join("server two");fs::create_dir(&other).unwrap();provision(&payload,&other,&models,"192.168.1.23".parse().unwrap()).unwrap();assert_ne!(cert,fs::read(other.join("security/server-cert.pem")).unwrap());
  assert!(other.join("launcher.ps1").is_file()&&other.join("runtime/node.exe").is_file());
  assert!(fs::read_dir(other.join("bin")).unwrap().next().is_none());
  let occupied=test.join("occupied");fs::create_dir(&occupied).unwrap();fs::write(occupied.join("keep.txt"),b"untouched").unwrap();assert!(provision(&payload,&occupied,&models,"192.168.1.23".parse().unwrap()).is_err());assert_eq!(fs::read(occupied.join("keep.txt")).unwrap(),b"untouched");assert!(!occupied.join("bin").exists());
  let nested=test.join("nested");assert!(provision(&payload,&nested,&nested.join("models"),"192.168.1.23".parse().unwrap()).is_err());assert!(!nested.exists());
  let canonical_base=dunce::canonicalize(&base).unwrap();let canonical_test=dunce::canonicalize(&test).unwrap();assert_eq!(canonical_test.parent(),Some(canonical_base.as_path()));fs::remove_dir_all(test).unwrap();
 }
 #[test] #[ignore="copies the staged 1.3 GiB runtime and starts an isolated router and gateway on temporary ports"]
 fn isolated_new_installation_serves_verified_https(){
  use std::{net::TcpListener,process::{Child,Stdio},time::Duration};
  struct ChildGuard(Child);impl Drop for ChildGuard{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
  fn free_port()->u16{TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()}
  let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let test=base.join(format!("setup-live-{}",std::process::id()));fs::create_dir(&test).unwrap();
  let payload=Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer/payload");let server=test.join("server with spaces");let models=test.join("models");fs::create_dir(&models).unwrap();fs::write(models.join("keep.gguf"),b"keep").unwrap();
  provision(&payload,&server,&models,"192.168.1.23".parse().unwrap()).unwrap();
  let (internal,http,https)=(free_port(),free_port(),free_port());assert!(internal!=http&&internal!=https&&http!=https);
  let net=json!({"localEnabled":true,"lanEnabled":false,"lanAddress":"192.168.1.23","httpPort":http,"httpsPort":https,"internalPort":internal});fs::write(server.join("config/api-network.json"),serde_json::to_vec(&net).unwrap()).unwrap();
  let _router=ChildGuard(crate::background_command(&server.join("bin/llama-server.exe").to_string_lossy()).args(["--host","127.0.0.1","--port",&internal.to_string(),"--models-preset"]).arg(server.join("config/models.ini")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
  let _gateway=ChildGuard(crate::background_command(&server.join("runtime/node.exe").to_string_lossy()).arg(server.join("network-gateway.cjs")).arg(server.join("config/api-network.json")).arg(server.join("security")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
  tauri::async_runtime::block_on(async{
   let cert=reqwest::Certificate::from_pem(&fs::read(server.join("security/server-cert.pem")).unwrap()).unwrap();let client=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(2)).add_root_certificate(cert).build().unwrap();let base_url=format!("https://127.0.0.1:{https}");let mut ready=false;
   for _ in 0..100 {if let Ok(r)=client.get(format!("{base_url}/health")).send().await{if r.status().is_success(){ready=true;break}}tokio::time::sleep(Duration::from_millis(100)).await}assert!(ready,"isolated HTTPS gateway did not become ready");
   let value:Value=client.get(format!("{base_url}/v1/models")).send().await.unwrap().error_for_status().unwrap().json().await.unwrap();assert!(value["data"].as_array().is_some_and(|v|v.is_empty()));
  });
  assert_eq!(fs::read(models.join("keep.gguf")).unwrap(),b"keep");drop(_gateway);drop(_router);
  let base=dunce::canonicalize(base).unwrap();let target=dunce::canonicalize(&test).unwrap();assert_eq!(target.parent(),Some(base.as_path()));fs::remove_dir_all(test).unwrap();
 }
}
