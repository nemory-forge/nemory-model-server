use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use std::{fs,io::Write,path::Path,process::Stdio};
use windows_sys::Win32::{Foundation::LocalFree,Security::Cryptography::{CryptProtectData,CryptUnprotectData,CRYPT_INTEGER_BLOB,CRYPTPROTECT_UI_FORBIDDEN}};

const TASK_NAME:&str="Nemory Model Server";
const MARKER:&str="Nemory Model Server managed autostart v1";
#[derive(Clone,Copy,Default,Serialize,Deserialize,Debug,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct StartupPreferences{pub app_start:bool,pub server_start:bool}
fn config_dir(root:&str)->Result<std::path::PathBuf,String>{let path=Path::new(root);if !path.join("launcher.ps1").is_file()||!path.join("config").is_dir(){return Err("Serververzeichnis ist nicht gültig oder nicht erreichbar.".into())}Ok(path.join("config"))}
pub fn read_preferences(root:&str)->Result<StartupPreferences,String>{let file=config_dir(root)?.join("app-startup.json");match fs::read(file){Ok(bytes)=>serde_json::from_slice(&bytes).map_err(|_|"Autostarteinstellungen sind ungültig.".into()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(StartupPreferences::default()),Err(_)=>Err("Autostarteinstellungen sind nicht lesbar.".into())}}
fn root_arg(root:&str)->String{let hex:String=root.as_bytes().iter().map(|b|format!("{b:02x}")).collect();format!("--autostart --server-root-hex={hex}")}
pub fn decode_root_arg(value:&str)->Option<String>{let h=value.strip_prefix("--server-root-hex=")?;if h.len()>8192||h.len()%2!=0||!h.is_ascii(){return None}let bytes=(0..h.len()).step_by(2).map(|i|u8::from_str_radix(&h[i..i+2],16)).collect::<Result<Vec<_>,_>>().ok()?;String::from_utf8(bytes).ok()}
fn scheduler(name:&str,mode:&str,exe:&Path,root:&str)->Result<String,String>{
 let script=r#"$ErrorActionPreference='Stop'
$service=New-Object -ComObject 'Schedule.Service';$service.Connect();$folder=$service.GetFolder('\')
$existing=@($folder.GetTasks(0) | Where-Object {$_.Name -eq $env:NMS_TASK_NAME})
if($existing.Count -gt 1){throw 'Autostartaufgabe ist nicht eindeutig.'}
if($existing.Count -eq 1 -and $existing[0].Definition.RegistrationInfo.Description -ne $env:NMS_TASK_MARKER){throw 'Eine fremde Aufgabe mit diesem Namen existiert bereits.'}
if($env:NMS_TASK_MODE -eq 'status'){if($existing.Count -eq 0){'absent'}elseif($existing[0].Enabled -and $existing[0].Definition.Actions.Count -eq 1 -and $existing[0].Definition.Actions.Item(1).Path -ieq $env:NMS_TASK_EXE -and $existing[0].Definition.Actions.Item(1).Arguments -eq $env:NMS_TASK_ARGS){'registered'}else{'mismatch'};exit 0}
if($env:NMS_TASK_MODE -eq 'delete'){if($existing.Count -eq 1){$folder.DeleteTask($env:NMS_TASK_NAME,0)};'ok';exit 0}
$task=$service.NewTask(0);$task.RegistrationInfo.Description=$env:NMS_TASK_MARKER
$user=[System.Security.Principal.WindowsIdentity]::GetCurrent().Name
$task.Principal.UserId=$user;$task.Principal.LogonType=3;$task.Principal.RunLevel=0
$trigger=$task.Triggers.Create(9);$trigger.UserId=$user
$task.Settings.Enabled=$true;$task.Settings.StartWhenAvailable=$true;$task.Settings.ExecutionTimeLimit='PT0S';$task.Settings.MultipleInstances=2
$task.Settings.DisallowStartIfOnBatteries=$false;$task.Settings.StopIfGoingOnBatteries=$false
$action=$task.Actions.Create(0);$action.Path=$env:NMS_TASK_EXE;$action.Arguments=$env:NMS_TASK_ARGS
[void]$folder.RegisterTaskDefinition($env:NMS_TASK_NAME,$task,6,$user,$null,3,$null);'ok'"#;
 let out=crate::background_command("powershell.exe").args(["-NoLogo","-NoProfile","-NonInteractive","-Command",script])
  .env("NMS_TASK_NAME",name).env("NMS_TASK_MARKER",MARKER).env("NMS_TASK_MODE",mode).env("NMS_TASK_EXE",exe).env("NMS_TASK_ARGS",root_arg(root))
  .stdin(Stdio::null()).output().map_err(|_|"Windows-Aufgabenplanung ist nicht erreichbar.")?;
 if !out.status.success(){return Err("Autostart konnte in der Windows-Aufgabenplanung nicht geändert oder geprüft werden. Eine fremde Aufgabe wird nicht überschrieben.".into())}
 Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
#[tauri::command]
pub async fn get_startup_preferences(server_root:String)->Result<Value,String>{tauri::async_runtime::spawn_blocking(move||{
 let config_available=config_dir(&server_root).is_ok();
 let prefs=if config_available{read_preferences(&server_root)?}else{StartupPreferences::default()};
 let exe=std::env::current_exe().map_err(|_|"App-Pfad nicht lesbar.")?;
 let status=scheduler(TASK_NAME,"status",&exe,&server_root)?;
 Ok(json!({"appStart":prefs.app_start,"serverStart":prefs.server_start,"taskRegistered":status=="registered","taskPresent":status!="absent","configAvailable":config_available}))
}).await.map_err(|_|"Autostarteinstellungen nicht verfügbar.".to_owned())?}
#[tauri::command]
pub async fn set_startup_preferences(server_root:String,preferences:StartupPreferences)->Result<Value,String>{tauri::async_runtime::spawn_blocking(move||{
 let dir=config_dir(&server_root)?;let file=dir.join("app-startup.json");let old=read_preferences(&server_root)?;let exe=std::env::current_exe().map_err(|_|"App-Pfad nicht lesbar.")?;
 let staged=dir.join(format!("app-startup-{}.tmp",std::process::id()));let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&staged).map_err(|_|"Autostarteinstellungen konnten nicht vorbereitet werden.")?;
 f.write_all(&serde_json::to_vec(&preferences).map_err(|_|"Autostarteinstellungen ungültig.")?).and_then(|_|f.sync_all()).map_err(|_|"Autostarteinstellungen konnten nicht gespeichert werden.")?;drop(f);
 let mode=if preferences.app_start||preferences.server_start{"create"}else{"delete"};
 if let Err(e)=scheduler(TASK_NAME,mode,&exe,&server_root){let _=fs::remove_file(&staged);return Err(e)}
 if fs::rename(&staged,&file).is_err(){let previous=if old.app_start||old.server_start{"create"}else{"delete"};let restored=scheduler(TASK_NAME,previous,&exe,&server_root).is_ok();let _=fs::remove_file(&staged);return Err(format!("Autostarteinstellungen konnten nicht gespeichert werden. Windows-Aufgabe wiederhergestellt: {}",if restored{"ja"}else{"nein"}))}
 Ok(json!({"appStart":preferences.app_start,"serverStart":preferences.server_start,"taskRegistered":preferences.app_start||preferences.server_start}))
}).await.map_err(|_|"Autostarteinstellungen konnten nicht übernommen werden.".to_owned())?}

fn crypt(input:&[u8],protect:bool)->Result<Vec<u8>,String>{
 if input.len()>16384{return Err("Token ist zu lang.".into())}let blob=CRYPT_INTEGER_BLOB{cbData:input.len() as u32,pbData:input.as_ptr() as *mut u8};let mut out=CRYPT_INTEGER_BLOB::default();
 let ok=unsafe{if protect{CryptProtectData(&blob,std::ptr::null(),std::ptr::null(),std::ptr::null(),std::ptr::null(),CRYPTPROTECT_UI_FORBIDDEN,&mut out)}else{CryptUnprotectData(&blob,std::ptr::null_mut(),std::ptr::null(),std::ptr::null(),std::ptr::null(),CRYPTPROTECT_UI_FORBIDDEN,&mut out)}};
 if ok==0{return Err("Windows konnte das Hugging-Face-Token nicht schützen bzw. entschlüsseln.".into())}
 if out.pbData.is_null(){return Err("Windows lieferte ungültige Tokendaten.".into())}
 let bytes=unsafe{std::slice::from_raw_parts(out.pbData,out.cbData as usize).to_vec()};unsafe{std::ptr::write_bytes(out.pbData,0,out.cbData as usize);LocalFree(out.pbData as _);};Ok(bytes)
}
#[tauri::command]
pub fn get_hf_token(server_root:String)->Result<Option<String>,String>{let file=config_dir(&server_root)?.join("huggingface-token.dpapi");match fs::read(file){Ok(data)=>String::from_utf8(crypt(&data,false)?).map(Some).map_err(|_|"Gespeichertes Token ist ungültig.".into()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(None),Err(_)=>Err("Gespeichertes Token ist nicht lesbar.".into())}}
#[tauri::command]
pub fn save_hf_token(server_root:String,token:String)->Result<(),String>{let dir=config_dir(&server_root)?;let token=token.trim();if token.is_empty()||token.len()>4096||token.contains(['\r','\n']){return Err("Bitte ein gültiges Hugging-Face-Token eingeben.".into())}let encrypted=crypt(token.as_bytes(),true)?;let file=dir.join("huggingface-token.dpapi");let tmp=dir.join(format!("hf-token-{}.tmp",std::process::id()));let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp).map_err(|_|"Token konnte nicht vorbereitet werden.")?;f.write_all(&encrypted).and_then(|_|f.sync_all()).map_err(|_|"Token konnte nicht gespeichert werden.")?;drop(f);if fs::rename(&tmp,&file).is_err(){let _=fs::remove_file(&tmp);return Err("Token konnte nicht gespeichert werden.".into())}Ok(())}
#[tauri::command]
pub fn remove_hf_token(server_root:String)->Result<(),String>{let file=config_dir(&server_root)?.join("huggingface-token.dpapi");match fs::remove_file(file){Ok(())=>Ok(()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),Err(_)=>Err("Gespeichertes Token konnte nicht entfernt werden.".into())}}

#[cfg(test)] mod tests{
 use super::*;
 #[test]fn dpapi_roundtrip_keeps_plaintext_out_of_file(){let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let root=base.join(format!("token-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(root.join("config")).unwrap();fs::write(root.join("launcher.ps1"),"").unwrap();let path=root.to_string_lossy().into_owned();save_hf_token(path.clone(),"hf_test_secret_example".into()).unwrap();let stored=fs::read(root.join("config/huggingface-token.dpapi")).unwrap();let secret=b"hf_test_secret_example";assert!(!stored.windows(secret.len()).any(|w|w==secret));assert_eq!(get_hf_token(path.clone()).unwrap().as_deref(),Some("hf_test_secret_example"));save_hf_token(path.clone(),"hf_updated_secret".into()).unwrap();assert_eq!(get_hf_token(path.clone()).unwrap().as_deref(),Some("hf_updated_secret"));remove_hf_token(path.clone()).unwrap();assert_eq!(get_hf_token(path).unwrap(),None);fs::remove_file(root.join("launcher.ps1")).unwrap();fs::remove_dir(root.join("config")).unwrap();fs::remove_dir(root).unwrap();}
 #[test]fn autostart_argument_preserves_unicode_and_spaces(){let root="D:\\Mein Server\\模型";assert_eq!(decode_root_arg(root_arg(root).split_whitespace().nth(1).unwrap()).as_deref(),Some(root));}
 #[test] #[ignore="creates and removes a uniquely named temporary task for this Windows user"]
 fn isolated_windows_task_registration_roundtrip(){
  let name=format!("Nemory Model Server Test {}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());let exe=std::env::current_exe().unwrap();let root=r"D:\NMS-Fixture\Server";
  struct Cleanup{n:String,e:std::path::PathBuf}impl Drop for Cleanup{fn drop(&mut self){let _=scheduler(&self.n,"delete",&self.e,r"D:\NMS-Fixture\Server");}}
  let _cleanup=Cleanup{n:name.clone(),e:exe.clone()};assert_eq!(scheduler(&name,"status",&exe,root).unwrap(),"absent");scheduler(&name,"create",&exe,root).unwrap();assert_eq!(scheduler(&name,"status",&exe,root).unwrap(),"registered");scheduler(&name,"delete",&exe,root).unwrap();assert_eq!(scheduler(&name,"status",&exe,root).unwrap(),"absent");
 }
 #[test] #[ignore="creates and removes a uniquely named Windows task to test the uninstall hook"]
 fn uninstall_removes_only_matching_managed_task(){
  let name=format!("Nemory Model Server Uninstall Test {}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());let exe=std::env::current_exe().unwrap();let root=r"D:\NMS-Fixture\Server";
  struct Cleanup{n:String,e:std::path::PathBuf}impl Drop for Cleanup{fn drop(&mut self){let _=scheduler(&self.n,"delete",&self.e,r"D:\NMS-Fixture\Server");}}
  let _cleanup=Cleanup{n:name.clone(),e:exe.clone()};scheduler(&name,"create",&exe,root).unwrap();
  let script=Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer/uninstall-autostart.ps1");
  let call=|path:&Path|crate::background_command("powershell.exe").args(["-NoLogo","-NoProfile","-NonInteractive","-ExecutionPolicy","Bypass","-File"]).arg(&script).arg("-ExecutablePath").arg(path).arg("-TaskName").arg(&name).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
  assert!(call(&exe.with_file_name("unrelated.exe")).success());assert_eq!(scheduler(&name,"status",&exe,root).unwrap(),"registered");
  assert!(call(&exe).success());assert_eq!(scheduler(&name,"status",&exe,root).unwrap(),"absent");
 }
}
