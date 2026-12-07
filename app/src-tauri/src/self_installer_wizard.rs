//! Experimental standalone elevated frontend for the self-written installer.
use std::{fs,path::{Path,PathBuf},sync::{Arc,atomic::{AtomicBool,Ordering}}};
use tauri::Manager;
use tauri::ipc::Channel;
use crate::self_install_progress::{SetupPhase, SetupProgress};
use crate::setup_update::{self, RegisteredSetup};

fn progress_reporter(channel: Channel<SetupProgress>) -> impl FnMut(SetupProgress) {
    let mut last = None::<(SetupProgress, std::time::Instant)>;
    move |progress| {
        let now = std::time::Instant::now();
        if last.is_some_and(|(previous, at)| {
            previous.phase == progress.phase && previous.total == progress.total
                && progress.completed != progress.total
                && now.duration_since(at) < std::time::Duration::from_millis(80)
        }) {
            return;
        }
        let _ = channel.send(progress);
        last = Some((progress, now));
    }
}

struct SetupState{source:PathBuf,installed:Option<PathBuf>,update:Result<Option<RegisteredSetup>,String>,busy:Arc<AtomicBool>,package:Option<Arc<std::sync::Mutex<crate::self_install_embedded::LockedBundle>>>,cleanup:Arc<std::sync::Mutex<Option<crate::self_install_data::CleanupPlan>>>}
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
 let state=app.state::<SetupState>();if let Some(ref installed)=state.installed{let language=crate::localization::from_installation(installed).unwrap_or_else(crate::localization::windows_language);let result=crate::self_install_data::discover(installed);let (locations,location_error)=match result{Ok(data)=>(Some(data),None),Err(error)=>(None,Some(error))};return Ok(serde_json::json!({"defaultDir":installed.to_string_lossy(),"version":app.package_info().version.to_string(),"mode":"uninstall","language":language,"dataLocations":locations,"dataLocationsError":location_error}))}
 if let Some(installed)=state.update.as_ref().map_err(Clone::clone)? {
  let version=setup_update::version()?;
  let message=match version.cmp_precedence(&installed.version) {
   std::cmp::Ordering::Greater=>None,
   std::cmp::Ordering::Equal=>Some("Diese Version ist bereits installiert."),
   std::cmp::Ordering::Less=>Some("Die installierte Version ist neuer als dieses Setup."),
  };
  return Ok(serde_json::json!({"mode":"update","defaultDir":installed.target,"version":version.to_string(),
   "installedVersion":installed.version.to_string(),"updateBlocked":message,
   "language":crate::localization::from_installation(&installed.target).unwrap_or_else(crate::localization::windows_language)}));
 }
 let name=app.config().product_name.as_deref().unwrap_or("Nemory Model Server");
 Ok(serde_json::json!({"defaultDir":default_program_directory(name)?.to_string_lossy(),"version":app.package_info().version.to_string(),"mode":"install","language":crate::localization::windows_language()}))
}

fn validate_destination(path:&Path)->Result<(),String>{
 use std::os::windows::fs::MetadataExt;
 if !path.is_absolute()||path.file_name().is_none()||path.components().any(|c|matches!(c,std::path::Component::ParentDir)){return Err("Bitte einen gültigen absoluten Installationsordner wählen.".into())}
 let raw=path.to_string_lossy();if raw.contains(['"','\n','\r']){return Err("Der Installationspfad enthält unzulässige Zeichen.".into())}
 let parent=path.parent().ok_or("Installationsordner ist ungültig.")?;if !parent.is_dir(){return Err("Der übergeordnete Ordner existiert nicht. Bitte zuerst einen vorhandenen Ordner wählen.".into())}
 match fs::symlink_metadata(path){Ok(m)=>{if !m.is_dir()||m.file_attributes()&0x400!=0{return Err("Bitte einen regulären Installationsordner wählen.".into())}if fs::read_dir(path).map_err(|_|"Installationsordner ist nicht lesbar.")?.next().is_some(){return Err("Der Installationsordner ist nicht leer. Bitte einen neuen oder leeren Ordner wählen; vorhandene Dateien bleiben erhalten.".into())}},Err(e)if e.kind()==std::io::ErrorKind::NotFound=>{},Err(_)=>return Err("Installationsordner ist nicht zugänglich.".into())}Ok(())
}

#[tauri::command]
async fn installer_install(app:tauri::AppHandle,window:tauri::WebviewWindow,directory:String,language:Option<String>,progress:Channel<SetupProgress>)->Result<Vec<String>,String>{
 if window.label()!="installer"{return Err("Setup ist nicht aktiv.".into())}
 let state=app.state::<SetupState>();if state.installed.is_some()||state.update.as_ref().map_err(Clone::clone)?.is_some(){return Err("Installation ist in diesem Fenster nicht verfügbar.".into())}if state.busy.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err("Die Installation läuft bereits.".into())}
 let locale=match language.as_deref(){Some("de")=> "de",Some("en")=> "en",_=>crate::localization::windows_language()};
 let guard=BusyGuard(state.busy.clone());let package=state.package.clone().ok_or("Setup-Paket ist nicht verfügbar.")?;
 tauri::async_runtime::spawn_blocking(move||{let _guard=guard;perform_install(&package,&directory,locale,progress_reporter(progress))}).await.map_err(|_|"Installation konnte nicht abgeschlossen werden.".to_string())?
}
#[tauri::command]
async fn installer_update(app:tauri::AppHandle,window:tauri::WebviewWindow,progress:Channel<SetupProgress>)->Result<(),String>{
 if window.label()!="installer"{return Err("Setup ist nicht aktiv.".into())}
 let state=app.state::<SetupState>();
 let installed=state.update.as_ref().map_err(Clone::clone)?.clone().ok_or("Hier ist kein Setup-Update verfügbar.")?;
 let version=setup_update::version()?;
 if !version.cmp_precedence(&installed.version).is_gt(){return Err("Die Updateversion ist nicht neuer als die installierte Version.".into())}
 if state.busy.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err("Eine andere Aktion läuft bereits.".into())}
 let guard=BusyGuard(state.busy.clone());
 let source=state.source.clone();
 let mut report=progress_reporter(progress);
 report(SetupProgress::pending(SetupPhase::FetchingSignature));
 let signature=setup_update::signature(&source,&version).await?;
 tauri::async_runtime::spawn_blocking(move||{
  let _guard=guard;
  setup_update::perform(&source,&installed,&version,&signature,report)
 }).await.map_err(|_|"Das Update konnte nicht abgeschlossen werden.".to_string())?
}
#[tauri::command]
async fn prepare_uninstall_data(app:tauri::AppHandle,window:tauri::WebviewWindow)->Result<crate::self_install_data::CleanupSummary,String>{
 if window.label()!="installer"{return Err("Setup ist nicht aktiv.".into())}
 let state=app.state::<SetupState>();let installed=state.installed.clone().ok_or("Deinstallation ist nicht aktiv.")?;
 if state.busy.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err("Eine andere Aktion läuft bereits.".into())}
 let guard=BusyGuard(state.busy.clone());let stored=state.cleanup.clone();
 tauri::async_runtime::spawn_blocking(move||{let _guard=guard;ensure_installed_app_stopped(&installed)?;let review=crate::self_install_data::discover(&installed)?;let (plan,summary)=crate::self_install_data::prepare(&installed,&review)?;*stored.lock().map_err(|_|"Löschvorschau ist nicht verfügbar.")?=Some(plan);Ok(summary)}).await.map_err(|_|"Löschvorschau konnte nicht erstellt werden.".to_string())?
}
#[tauri::command]
async fn installer_uninstall(app:tauri::AppHandle,window:tauri::WebviewWindow,remove_server:Option<bool>,remove_models:Option<bool>,progress:Channel<SetupProgress>)->Result<Vec<String>,String>{
 if window.label()!="installer"{return Err("Deinstallation ist nicht aktiv.".into())}
 let state=app.state::<SetupState>();let installed=state.installed.clone().ok_or("Deinstallation ist in diesem Fenster nicht verfügbar.")?;
 if state.busy.compare_exchange(false,true,Ordering::SeqCst,Ordering::SeqCst).is_err(){return Err("Die Deinstallation läuft bereits.".into())}
 let guard=BusyGuard(state.busy.clone());let source=state.source.clone();let remove_server=remove_server.unwrap_or(false);let remove_models=remove_models.unwrap_or(false);let plan=if remove_server||remove_models{Some(state.cleanup.lock().map_err(|_|"Löschvorschau ist nicht verfügbar.")?.as_ref().cloned().ok_or("Bitte zuerst die Speicherorte prüfen.")?)}else{None};
 tauri::async_runtime::spawn_blocking(move||{let _guard=guard;perform_uninstall(&source,&installed,plan,remove_server,remove_models,progress_reporter(progress))}).await.map_err(|_|"Deinstallation konnte nicht abgeschlossen werden.".to_string())?
}
fn remove_owned_autostart(installed: &Path) -> Result<(), String> {
    use std::process::Stdio;
    let powershell = crate::self_install_cleanup::system_powershell()?;
    let modules = powershell.parent().ok_or("Windows-Systemordner fehlt.")?.join("Modules");
    let script = r#"$ErrorActionPreference='Stop'
$service=New-Object -ComObject 'Schedule.Service'
$service.Connect()
$folder=$service.GetFolder('\')
$expected=[IO.Path]::GetFullPath($env:NMS_INSTALLED_APP)
foreach($task in $folder.GetTasks(1)){
 if($task.Name -ne 'Nemory Model Server'){continue}
 foreach($action in $task.Definition.Actions){
  if($action.Type -eq 0 -and $action.Path -and [IO.Path]::GetFullPath($action.Path).Equals($expected,[StringComparison]::OrdinalIgnoreCase)){
   $folder.DeleteTask($task.Name,0)
   break
  }
 }
}"#;
    let status = crate::background_command(&powershell.to_string_lossy())
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", script])
        .env("PSModulePath", modules)
        .env("NMS_INSTALLED_APP", installed.join("app.exe"))
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status().map_err(|_| "Autostart konnte nicht geprüft werden.")?;
    if !status.success() {
        return Err("Der eigene Windows-Autostart konnte nicht zuverlässig entfernt werden.".into());
    }
    Ok(())
}
pub(crate) fn ensure_installed_app_stopped(installed:&Path)->Result<(),String>{
 use std::process::Stdio;
 let script=r#"$ErrorActionPreference='Stop';$p=Get-CimInstance Win32_Process | Where-Object {$_.ExecutablePath -and $_.ExecutablePath.Equals($env:NMS_CHECK_EXE,[StringComparison]::OrdinalIgnoreCase)};if($p){exit 2}"#;
 let powershell=crate::self_install_cleanup::system_powershell()?;let modules=powershell.parent().ok_or("Windows-Systemordner fehlt.")?.join("Modules");
 let check=crate::background_command(&powershell.to_string_lossy()).args(["-NoLogo","-NoProfile","-NonInteractive","-Command",script]).env("PSModulePath",modules).env("NMS_CHECK_EXE",installed.join("app.exe")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|_|"Der App-Prozess konnte nicht geprüft werden.")?;
 if !check.success(){return Err("Bitte die installierte App zuerst über ihr Symbol im Infobereich vollständig beenden. Der Modellserver kann weiterlaufen.".into())}
 Ok(())
}
fn perform_uninstall(_source:&Path,installed:&Path,plan:Option<crate::self_install_data::CleanupPlan>,remove_server:bool,remove_models:bool,mut report:impl FnMut(SetupProgress))->Result<Vec<String>,String>{
 report(SetupProgress::pending(SetupPhase::Preparing));
 ensure_installed_app_stopped(installed)?;
 crate::self_install_machine::verify_installation(installed)?;
 let id=if remove_server&&remove_models{Some(crate::self_install_data::installation_id(installed)?)}else{None};
 if let Some(plan)=plan{plan.remove_selected(remove_server,remove_models,&mut report)?;}
 if remove_server||remove_models{report(SetupProgress::pending(SetupPhase::Preparing));}
 remove_owned_autostart(installed)?;
 let retained=crate::self_install_machine::uninstall(installed,report)?;
 let mut output:Vec<String>=retained.iter().map(|path|path.to_string_lossy().into_owned()).collect();
 if let Some(id)=id{if let Err(error)=crate::self_install_data::forget_installation(&id){output.push(error)}}
 Ok(output)
}
fn perform_install(package:&Arc<std::sync::Mutex<crate::self_install_embedded::LockedBundle>>,directory:&str,language:&str,mut report:impl FnMut(SetupProgress))->Result<Vec<String>,String>{
 report(SetupProgress::pending(SetupPhase::Preparing));
 let destination=PathBuf::from(directory);
 validate_destination(&destination)?;
 if destination.exists(){return Err("Bitte einen neuen, noch nicht vorhandenen Installationsordner wählen.".into())}
 let mut locked=package.lock().map_err(|_|"Setup-Paket ist nicht verfügbar.")?;
 locked.verify(|done, total| report(SetupProgress::counted(SetupPhase::Verifying, done, total)))?;
 crate::self_install_machine::install_locked(&mut locked,&destination,crate::app_updates::build_version(),Some(language),report)
}

pub(crate) fn run(source:PathBuf,installed:Option<PathBuf>,package:Option<Arc<std::sync::Mutex<crate::self_install_embedded::LockedBundle>>>){
 let temp=match TemporaryWebviewDir::create_in(&std::env::temp_dir()){Ok(dir)=>dir,Err(message)=>{show_setup_error(&message);std::process::exit(1)}};
 let webview_dir=temp.path.clone();
 let update=if installed.is_none(){crate::self_install_machine::uninstall_parent().and_then(|parent|setup_update::find(&parent))}else{Ok(None)};
 let update_mode=update.as_ref().is_ok_and(Option::is_some);
 let english=installed.as_deref().and_then(crate::localization::from_installation).unwrap_or_else(crate::localization::windows_language)=="en";
 let title=match (installed.is_some(),update_mode,english){(true,_,true)=>"Nemory Model Server – Uninstallation",(true,_,false)=>"Nemory Model Server – Deinstallation",(_,true,_)=>"Nemory Model Server – Update",_=>"Nemory Model Server – Installation"};let busy=Arc::new(AtomicBool::new(false));let cleanup=Arc::new(std::sync::Mutex::new(None));let mut context=tauri::generate_context!();context.config_mut().app.windows.clear();
 let result=tauri::Builder::default().manage(SetupState{source,installed,update,busy,package,cleanup}).invoke_handler(tauri::generate_handler![installer_info,installer_install,installer_update,installer_uninstall,prepare_uninstall_data,crate::folder_picker::select_folder])
  .setup(move|app|{
    let window=tauri::WebviewWindowBuilder::new(app,"installer",tauri::WebviewUrl::App("index.html".into()))
        .title(title).data_directory(webview_dir).inner_size(900.0,740.0)
        .resizable(false).maximizable(false).center();
    #[cfg(feature = "local-update-test")]
    let window=if let Some(args)=crate::localization::test_browser_args(){window.additional_browser_args(&args)}else{window};
    window.build()?;
    Ok(())
  })
  .on_window_event(|window,event|{if let tauri::WindowEvent::CloseRequested{api,..}=event{
    let app=window.app_handle();let state=app.state::<SetupState>();
    if state.busy.load(Ordering::SeqCst){api.prevent_close();return}
    if state.installed.is_some(){
        let result=std::env::current_exe().map_err(|_|"Temporärer Deinstallationshelfer ist nicht verfügbar.".to_string()).and_then(|path|crate::self_install_cleanup::schedule_self_cleanup(&path));
        if let Err(error)=result{api.prevent_close();show_setup_error(&error)}
    }
 }})
  .run(context);
 drop(temp);if let Err(error)=result{show_setup_error(&format!("Die Setup-Oberfläche konnte nicht gestartet werden: {error}"));std::process::exit(1)}
}
fn show_setup_error(message:&str){use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW,MB_ICONERROR,MB_OK};let localized=crate::localization::diagnostic(message,crate::localization::windows_language());let text:Vec<u16>=localized.encode_utf16().chain(Some(0)).collect();let title:Vec<u16>="Nemory Model Server – Setup".encode_utf16().chain(Some(0)).collect();unsafe{MessageBoxW(std::ptr::null_mut(),text.as_ptr(),title.as_ptr(),MB_OK|MB_ICONERROR)};}
