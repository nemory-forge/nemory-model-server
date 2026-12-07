//! Branded interactive frontend; the existing NSIS installer remains the file/registry engine.
use std::{fs,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering}}};
use tauri::Manager;

struct SetupState{source:PathBuf,installed:Option<PathBuf>,busy:Arc<AtomicBool>}
struct BusyGuard(Arc<AtomicBool>);impl Drop for BusyGuard{fn drop(&mut self){self.0.store(false,Ordering::SeqCst)}}

fn default_program_directory(name: &str) -> Result<PathBuf, String> {
 use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::{FOLDERID_ProgramFilesX64, KF_FLAG_DEFAULT, SHGetKnownFolderPath}};
 let value = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFilesX64, KF_FLAG_DEFAULT, None) }
  .map_err(|_| "Der Windows-Programmordner für 64-Bit-Anwendungen ist nicht verfügbar.")?;
 let directory = unsafe { value.to_string() };
 unsafe { CoTaskMemFree(Some(value.0.cast())); }
 let directory = directory.map_err(|_| "Der Windows-Programmordner ist ungültig.")?;
 Ok(PathBuf::from(directory).join(name))
}

// NSIS protects its plugin directory for administrators. WebView2 uses
// sandboxed child processes, so its user data must not live under that ACL.
struct TemporaryWebviewDir{base:PathBuf,path:PathBuf}
impl TemporaryWebviewDir{
 fn create_in(base:&Path)->Result<Self,String>{
  let base=dunce::canonicalize(base).map_err(|_|"Der temporäre Windows-Ordner ist nicht verfügbar.")?;
  for _ in 0..5{let mut random=[0u8;16];getrandom::fill(&mut random).map_err(|_|"Das temporäre Setup-Verzeichnis konnte nicht erzeugt werden.")?;let name=random.iter().map(|b|format!("{b:02x}")).collect::<String>();let path=base.join(format!("nemory-setup-webview-{name}"));match fs::create_dir(&path){Ok(())=>return Ok(Self{base,path}),Err(e)if e.kind()==std::io::ErrorKind::AlreadyExists=>continue,Err(_)=>return Err("Das temporäre Setup-Verzeichnis konnte nicht angelegt werden.".into())}}
  Err("Das temporäre Setup-Verzeichnis konnte nicht eindeutig angelegt werden.".into())
 }
}
impl Drop for TemporaryWebviewDir{fn drop(&mut self){
 // Remove only the directory created above, after checking its resolved parent.
 use std::os::windows::fs::MetadataExt;
 let safe=fs::symlink_metadata(&self.path).ok().is_some_and(|m|m.is_dir()&&m.file_attributes()&0x400==0)&&dunce::canonicalize(&self.path).ok().is_some_and(|p|p.parent()==Some(self.base.as_path()));
 if safe{for _ in 0..8{match fs::remove_dir_all(&self.path){Ok(())=>break,Err(e)if e.kind()==std::io::ErrorKind::NotFound=>break,Err(_)=>std::thread::sleep(std::time::Duration::from_millis(250))}}}
}}

#[tauri::command]
fn installer_info(app:tauri::AppHandle,window:tauri::WebviewWindow)->Result<serde_json::Value,String>{
 if window.label()!="installer"{return Err("Setup ist nicht aktiv.".into())}
 let state=app.state::<SetupState>();if let Some(ref installed)=state.installed{return Ok(serde_json::json!({"defaultDir":installed.to_string_lossy(),"version":app.package_info().version.to_string(),"mode":"uninstall"}))}
 let name=app.config().product_name.as_deref().unwrap_or("Nemory Model Server");
 Ok(serde_json::json!({"defaultDir":default_program_directory(name)?.to_string_lossy(),"version":app.package_info().version.to_string(),"mode":"install"}))
}

fn validate_destination(path:&Path)->Result<(),String>{
 use std::os::windows::fs::MetadataExt;
 if !path.is_absolute()||path.file_name().is_none()||path.components().any(|c|matches!(c,std::path::Component::ParentDir)){return Err("Bitte einen gültigen absoluten Installationsordner wählen.".into())}
 let raw=path.to_string_lossy();if raw.contains(['"','\n','\r']){return Err("Der Installationspfad enthält unzulässige Zeichen.".into())}
 let parent=path.parent().ok_or("Installationsordner ist ungültig.")?;if !parent.is_dir(){return Err("Der übergeordnete Ordner existiert nicht. Bitte zuerst einen vorhandenen Ordner wählen.".into())}
 match fs::symlink_metadata(path){Ok(m)=>{if !m.is_dir()||m.file_attributes()&0x400!=0{return Err("Bitte einen regulären Installationsordner wählen.".into())}if fs::read_dir(path).map_err(|_|"Installationsordner ist nicht lesbar.")?.next().is_some(){return Err("Der Installationsordner ist nicht leer. Bitte einen neuen oder leeren Ordner wählen; vorhandene Dateien bleiben erhalten.".into())}},Err(e)if e.kind()==std::io::ErrorKind::NotFound=>{},Err(_)=>return Err("Installationsordner ist nicht zugänglich.".into())}Ok(())
}

#[tauri::command]
async fn installer_install(app:tauri::AppHandle,window:tauri::WebviewWindow,directory:String)->Result<(),String>{
 if window.label()!="installer"{return Err("Setup ist nicht aktiv.".into())}
 let state=app.state::<SetupState>();if state.installed.is_some(){return Err("Installation ist in diesem Fenster nicht verfügbar.".into())}if state.busy.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err("Die Installation läuft bereits.".into())}
 let guard=BusyGuard(state.busy.clone());let source=state.source.clone();
 tauri::async_runtime::spawn_blocking(move||{let _guard=guard;perform_install(&source,&directory)}).await.map_err(|_|"Installation konnte nicht abgeschlossen werden.".to_string())?
}
#[tauri::command]
async fn installer_uninstall(app:tauri::AppHandle,window:tauri::WebviewWindow)->Result<(),String>{
 if window.label()!="installer"{return Err("Deinstallation ist nicht aktiv.".into())}
 let state=app.state::<SetupState>();let installed=state.installed.clone().ok_or("Deinstallation ist in diesem Fenster nicht verfügbar.")?;
 if state.busy.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err("Die Deinstallation läuft bereits.".into())}
 let guard=BusyGuard(state.busy.clone());let source=state.source.clone();
 tauri::async_runtime::spawn_blocking(move||{let _guard=guard;perform_uninstall(&source,&installed)}).await.map_err(|_|"Deinstallation konnte nicht abgeschlossen werden.".to_string())?
}
fn perform_uninstall(source:&Path,installed:&Path)->Result<(),String>{
 use std::{os::windows::process::CommandExt,process::Stdio};
 if !installed.is_absolute()||!installed.join("nms-installed.marker").is_file()||!installed.join("uninstall.exe").is_file()||!installed.join("app.exe").is_file(){return Err("Die zu entfernende Installation konnte nicht eindeutig erkannt werden.".into())}
 let directory=installed.to_string_lossy();if directory.contains(['"','\n','\r']){return Err("Der Installationspfad ist ungültig.".into())}
 if !source.is_file()||source.extension().and_then(|x|x.to_str()).is_none_or(|x|!x.eq_ignore_ascii_case("exe")){return Err("Das Deinstallationsprogramm ist nicht verfügbar.".into())}
 let script=r#"$ErrorActionPreference='Stop';$p=Get-CimInstance Win32_Process | Where-Object {$_.ExecutablePath -and $_.ExecutablePath.Equals($env:NMS_CHECK_EXE,[StringComparison]::OrdinalIgnoreCase)};if($p){exit 2}"#;
 let check=crate::background_command("powershell.exe").args(["-NoLogo","-NoProfile","-NonInteractive","-Command",script]).env("NMS_CHECK_EXE",installed.join("app.exe")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|_|"Der App-Prozess konnte nicht geprüft werden.")?;
 if !check.success(){return Err("Bitte die installierte App zuerst über ihr Symbol im Infobereich vollständig beenden. Der Modellserver kann weiterlaufen.".into())}
 let status=crate::background_command(&source.to_string_lossy()).arg("/S").raw_arg(format!("_?={directory}")).status().map_err(|_|"Deinstallationsprozess konnte nicht gestartet werden.")?;
 if !status.success(){return Err(format!("Deinstallation fehlgeschlagen (Code {}). Bitte Berechtigungen und laufende Prozesse prüfen.",status.code().unwrap_or(-1)))}
 if installed.join("app.exe").exists(){return Err("Die Deinstallation ist noch nicht vollständig abgeschlossen. Bitte laufende Prozesse prüfen.".into())}Ok(())
}
fn perform_install(source:&Path,directory:&str)->Result<(),String>{
  use std::os::windows::process::CommandExt;
  let dest=PathBuf::from(directory);validate_destination(&dest)?;
  if !source.is_file()||source.extension().and_then(|x|x.to_str()).is_none_or(|x|!x.eq_ignore_ascii_case("exe")){return Err("Die Setup-Datei ist nicht mehr verfügbar.".into())}
  let status=crate::background_command(&source.to_string_lossy()).arg("/S").raw_arg(format!("/D={directory}")).status().map_err(|_|"Installationsprozess konnte nicht gestartet werden.")?;
  if !status.success(){return Err(format!("Installation fehlgeschlagen (Code {}). Bitte Pfad, freien Speicher und Berechtigungen prüfen.",status.code().unwrap_or(-1)))}
  if !dest.join("app.exe").is_file()||!dest.join("nms-installed.marker").is_file(){return Err("Der Installationsprozess meldete Erfolg, aber die Programmdateien wurden nicht vollständig gefunden.".into())}Ok(())
}

pub fn run(source:PathBuf,installed:Option<PathBuf>){
 let temp=match TemporaryWebviewDir::create_in(&std::env::temp_dir()){Ok(dir)=>dir,Err(message)=>{show_setup_error(&message);std::process::exit(1)}};
 let webview_dir=temp.path.clone();let title=if installed.is_some(){"Nemory Model Server – Deinstallation"}else{"Nemory Model Server – Installation"};let busy=Arc::new(AtomicBool::new(false));let mut context=tauri::generate_context!();context.config_mut().app.windows.clear();
 let result=tauri::Builder::default().manage(SetupState{source,installed,busy}).invoke_handler(tauri::generate_handler![installer_info,installer_install,installer_uninstall,crate::folder_picker::select_folder])
  .setup(move|app|{tauri::WebviewWindowBuilder::new(app,"installer",tauri::WebviewUrl::App("index.html".into())).title(title).data_directory(webview_dir).inner_size(900.0,740.0).min_inner_size(620.0,540.0).center().build()?;Ok(())})
  .on_window_event(|window,event|{if let tauri::WindowEvent::CloseRequested{api,..}=event{if window.app_handle().state::<SetupState>().busy.load(Ordering::SeqCst){api.prevent_close()}}})
  .run(context);
 drop(temp);if let Err(error)=result{show_setup_error(&format!("Die Setup-Oberfläche konnte nicht gestartet werden: {error}"));std::process::exit(1)}
}
fn show_setup_error(message:&str){use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW,MB_ICONERROR,MB_OK};let text:Vec<u16>=message.encode_utf16().chain(Some(0)).collect();let title:Vec<u16>="Nemory Model Server – Setup".encode_utf16().chain(Some(0)).collect();unsafe{MessageBoxW(std::ptr::null_mut(),text.as_ptr(),title.as_ptr(),MB_OK|MB_ICONERROR)};}

#[cfg(test)] mod tests{
 use super::*;
 #[test]fn default_destination_is_the_windows_64_bit_program_folder(){let path=default_program_directory("Nemory Model Server").unwrap();assert!(path.is_absolute());assert_eq!(path.file_name().unwrap(),"Nemory Model Server");if let Some(programs)=std::env::var_os("ProgramW6432").or_else(||std::env::var_os("ProgramFiles")){assert_eq!(dunce::canonicalize(path.parent().unwrap()).unwrap(),dunce::canonicalize(PathBuf::from(programs)).unwrap())}}
 #[test]fn setup_webview_uses_own_temporary_directory_and_removes_only_that_directory(){let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let base=root.join(format!("wizard-webview-fixture-{}",std::process::id()));fs::create_dir(&base).unwrap();let keep=base.join("keep.txt");fs::write(&keep,b"keep").unwrap();let first=TemporaryWebviewDir::create_in(&base).unwrap();let second=TemporaryWebviewDir::create_in(&base).unwrap();assert_ne!(first.path,second.path);assert_eq!(first.path.parent(),Some(dunce::canonicalize(&base).unwrap().as_path()));fs::write(first.path.join("cache"),b"fixture").unwrap();let first_path=first.path.clone();drop(first);assert!(!first_path.exists());assert_eq!(fs::read(&keep).unwrap(),b"keep");drop(second);let resolved=dunce::canonicalize(&base).unwrap();assert_eq!(resolved.parent(),Some(dunce::canonicalize(root).unwrap().as_path()));fs::remove_dir_all(base).unwrap();}
 #[test]fn destination_validation_preserves_existing_data(){let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let dir=base.join(format!("installer-destination-{}",std::process::id()));fs::create_dir(&dir).unwrap();let candidate=dir.join("chosen");assert!(validate_destination(&candidate).is_ok());fs::create_dir(&candidate).unwrap();assert!(validate_destination(&candidate).is_ok());fs::write(candidate.join("keep.txt"),"keep").unwrap();assert!(validate_destination(&candidate).unwrap_err().contains("nicht leer"));assert_eq!(fs::read_to_string(candidate.join("keep.txt")).unwrap(),"keep");assert!(validate_destination(Path::new("relative")).is_err());let actual=dunce::canonicalize(&dir).unwrap();assert_eq!(actual.parent(),Some(dunce::canonicalize(base).unwrap().as_path()));fs::remove_dir_all(dir).unwrap();}
 #[test]#[ignore="installs and uninstalls the uniquely named internal prototype in an isolated test directory"]
 fn wizard_backend_installs_and_uninstalls_isolated_prototype(){
  use std::{process::Stdio,time::Duration};
  let key=r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\NMS Setup Test Intern";
  let exists=||crate::background_command("reg.exe").args(["query",key]).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap().success();
  assert!(!exists(),"the internal prototype is already registered; refusing to alter it");
  let source=Path::new(r"E:\Development\Tools\NemoryModelServer\installer-build\release\bundle\nsis\NMS Setup Test Intern_0.1.0_x64-setup.exe");assert!(source.is_file());
  let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let dir=base.join(format!("wizard-install-test-{}",std::process::id()));fs::create_dir(&dir).unwrap();let target=dir.join("Install mit Leerzeichen");let keep=dir.join("test-user-model.gguf");fs::write(&keep,b"keep").unwrap();
  perform_install(source,&target.to_string_lossy()).unwrap();assert!(target.join("ANLEITUNG.html").is_file());assert_eq!(fs::read(&keep).unwrap(),b"keep");
  let uninstaller=dir.join("worker.exe");fs::copy(target.join("uninstall.exe"),&uninstaller).unwrap();perform_uninstall(&uninstaller,&target).unwrap();for _ in 0..300{if !exists()&&!target.join("app.exe").exists(){break}std::thread::sleep(Duration::from_millis(100));}assert!(!exists());assert!(!target.join("app.exe").exists());assert_eq!(fs::read(&keep).unwrap(),b"keep");
  let actual=dunce::canonicalize(&dir).unwrap();assert_eq!(actual.parent(),Some(dunce::canonicalize(base).unwrap().as_path()));fs::remove_dir_all(dir).unwrap();
 }
}
