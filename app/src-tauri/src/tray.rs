use std::{sync::{atomic::{AtomicBool,Ordering},Mutex},time::Duration};
use tauri::{Emitter,Manager,menu::{Menu,MenuItem},tray::{MouseButton,MouseButtonState,TrayIconBuilder,TrayIconEvent},image::Image};

const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

async fn run_update_clock(mut notify: impl FnMut()) {
    loop {
        tokio::time::sleep(UPDATE_CHECK_INTERVAL).await;
        notify();
    }
}

pub struct NativeState{root:Mutex<String>,error:Mutex<Option<String>>,quitting:AtomicBool,pending_stop:AtomicBool,autostart:bool,development_paths:bool,development_model_root:Option<String>}
fn show(app:&tauri::AppHandle){if let Some(w)=app.get_webview_window("main"){let _=w.show();let _=w.unminimize();let _=w.set_focus();}}
fn root(app:&tauri::AppHandle)->String{app.state::<NativeState>().root.lock().map(|r|r.clone()).unwrap_or_default()}
fn report_error(app:&tauri::AppHandle,error:String){if let Ok(mut value)=app.state::<NativeState>().error.lock(){*value=Some(error)}show(app)}
pub(crate) fn active_download()->bool{[crate::hub::download_status(),crate::package::package_status()].into_iter().flatten().any(|v|v["status"].as_str().is_some_and(|s|matches!(s,"preparing"|"downloading"|"verifying"|"registering"|"pausing"|"cancelling")))}
fn launch_plan(autostart:bool,prefs:crate::preferences::StartupPreferences)->(bool,bool){(!autostart||prefs.app_start,autostart&&prefs.server_start)}
#[tauri::command]
pub fn set_tray_root(app:tauri::AppHandle,server_root:String)->Result<(),String>{if !std::path::Path::new(&server_root).join("launcher.ps1").is_file(){return Err("Serververzeichnis ist nicht gültig.".into())}*app.state::<NativeState>().root.lock().map_err(|_|"Serververzeichnis nicht verfügbar.")?=server_root;Ok(())}
#[tauri::command]
pub fn take_tray_error(app:tauri::AppHandle)->Option<String>{app.state::<NativeState>().error.lock().ok()?.take()}
#[tauri::command]
pub fn take_tray_stop(app:tauri::AppHandle)->bool{app.state::<NativeState>().pending_stop.swap(false,Ordering::SeqCst)}
#[tauri::command]
pub fn get_launch_context(app:tauri::AppHandle)->serde_json::Value{
 let state=app.state::<NativeState>();
 serde_json::json!({"serverRoot":root(&app),"autostart":state.autostart,
  "developmentPaths":state.development_paths,"developmentModelRoot":state.development_model_root})
}

#[tauri::command]
pub async fn set_tray_language(app: tauri::AppHandle, language: String) -> Result<(), String> {
    let english = match language.as_str() {
        "de" => false,
        "en" => true,
        _ => return Err("Unsupported app language".into()),
    };
    let labels = app.state::<TrayLabels>();
    labels.open.set_text(if english { "Open Nemory Model Server" } else { "Nemory Model Server öffnen" }).map_err(|error| error.to_string())?;
    labels.start.set_text(if english { "Start server" } else { "Server starten" }).map_err(|error| error.to_string())?;
    labels.stop.set_text(if english { "Stop server" } else { "Server stoppen" }).map_err(|error| error.to_string())?;
    labels.quit.set_text(if english { "Quit app" } else { "App beenden" }).map_err(|error| error.to_string())?;
    labels.english.store(english, Ordering::SeqCst);
    Ok(())
}

struct TrayLabels {
    open: MenuItem<tauri::Wry>,
    start: MenuItem<tauri::Wry>,
    stop: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
    english: AtomicBool,
}

pub fn setup(app:&mut tauri::App)->Result<(),Box<dyn std::error::Error>>{
 let args:Vec<String>=std::env::args().collect();let autostart=args.iter().any(|a|a=="--autostart");
 let has_packaged_runtime=app.path().resource_dir().ok().is_some_and(|p|p.join("nms-installed.marker").is_file()||p.join("runtime-payload").exists());
 let explicit_root=args.iter().find_map(|v|crate::preferences::decode_root_arg(v));
 let development_paths=!has_packaged_runtime && explicit_root.is_some();
 let development_model_root=if development_paths {
  args.iter().filter_map(|v|v.strip_prefix("--model-root-hex="))
   .find_map(|value|crate::preferences::decode_root_arg(&format!("--server-root-hex={value}")))
 } else { None };
 let initial_root=explicit_root.unwrap_or_else(||if has_packaged_runtime{String::new()}else{r"D:\AI\Server".to_owned()});
 let prefs=crate::preferences::read_preferences(&initial_root).unwrap_or_default();
 app.manage(NativeState{root:Mutex::new(initial_root.clone()),error:Mutex::new(None),quitting:AtomicBool::new(false),pending_stop:AtomicBool::new(false),autostart,development_paths,development_model_root});
 let open=MenuItem::with_id(app,"open","Nemory Model Server öffnen",true,None::<&str>)?;
 let status=MenuItem::with_id(app,"status","Serverstatus wird geprüft …",false,None::<&str>)?;
 let start=MenuItem::with_id(app,"start","Server starten",true,None::<&str>)?;
 let stop=MenuItem::with_id(app,"stop","Server stoppen",true,None::<&str>)?;
 let quit=MenuItem::with_id(app,"quit","App beenden",true,None::<&str>)?;
 let menu=Menu::with_items(app,&[&open,&status,&start,&stop,&quit])?;
 app.manage(TrayLabels{open,start,stop,quit,english:AtomicBool::new(false)});
 let icon=Image::from_bytes(include_bytes!("../icons/tray-offline/32x32.png"))?;
 let tray=TrayIconBuilder::with_id("nemory-server").icon(icon).tooltip("Nemory Model Server · Status wird geprüft")
  .menu(&menu).show_menu_on_left_click(false)
  .on_tray_icon_event(|tray,event|{if matches!(event,TrayIconEvent::Click{button:MouseButton::Left,button_state:MouseButtonState::Up,..}){show(tray.app_handle())}})
  .on_menu_event(|app,event|match event.id().as_ref(){
   "open"=>show(app),
   "quit"=>{if active_download(){report_error(app,"Ein Download oder eine Modellregistrierung läuft noch. Bitte zuerst abschließen oder pausieren.".into());}else{app.state::<NativeState>().quitting.store(true,Ordering::SeqCst);app.exit(0)}},
   "stop"=>{app.state::<NativeState>().pending_stop.store(true,Ordering::SeqCst);show(app)},
   "start"=>{let handle=app.clone();tauri::async_runtime::spawn(async move{let dir=root(&handle);if let Err(e)=crate::server_action(dir,"start".into()).await{report_error(&handle,e)}});},
   _=>{}
  }).build(app)?;
 let app_handle=app.handle().clone();let tray_handle=tray.clone();
 tauri::async_runtime::spawn(async move{let mut previous=None;loop{
  let dir=root(&app_handle);let online=if dir.is_empty(){false}else if crate::ownership::check(dir.clone()).await.is_ok_and(|s|s.router&&s.conflict.is_none()){if let Ok(client)=crate::client(){let port=crate::network_control::read(&dir).ok().flatten().map(|n|n.internal_port).unwrap_or(11111);crate::get_json(&client,&format!("http://127.0.0.1:{port}/health"),&crate::key(&dir)).await.is_ok()}else{false}}else{false};
  let english=app_handle.state::<TrayLabels>().english.load(Ordering::SeqCst);
  if previous!=Some((online,english)){
   let icon=if online{Image::from_bytes(include_bytes!("../icons/tray-online/32x32.png"))}else{Image::from_bytes(include_bytes!("../icons/tray-offline/32x32.png"))};
   if let Ok(icon)=icon{let _=tray_handle.set_icon(Some(icon));}
   let label=match (online,english){
    (true,true)=>"Server reachable",
    (false,true)=>"Server unreachable",
    (true,false)=>"Server erreichbar",
    (false,false)=>"Server nicht erreichbar",
   };
   let _=tray_handle.set_tooltip(Some(format!("Nemory Model Server · {label}")));
   let _=status.set_text(label);
   previous=Some((online,english));
  }
  tokio::time::sleep(Duration::from_secs(5)).await;
 }});
 let update_handle=app.handle().clone();
 tauri::async_runtime::spawn(run_update_clock(move||{
  let _=update_handle.emit("nms-update-check-due",());
 }));
 let (show_window,start_server)=launch_plan(autostart,prefs);
 if show_window{show(app.handle())}
 if start_server{let handle=app.handle().clone();tauri::async_runtime::spawn(async move{if let Err(e)=crate::server_action(initial_root,"start".into()).await{report_error(&handle,format!("Server-Autostart: {e}"))}});}
 Ok(())
}
pub fn on_window_event(window:&tauri::Window,event:&tauri::WindowEvent){if let tauri::WindowEvent::CloseRequested{api,..}=event{if !window.app_handle().state::<NativeState>().quitting.load(Ordering::SeqCst){api.prevent_close();
 // A second instance may have restored the HWND directly; resynchronise Tauri's visibility state before hiding.
 let _=window.show();if let Err(e)=window.hide(){report_error(window.app_handle(),format!("Fenster konnte nicht ausgeblendet werden: {e}"));}}}}

#[cfg(test)] mod tests{use super::*;#[test]fn launch_choices_are_independent(){use crate::preferences::StartupPreferences as P;assert_eq!(launch_plan(true,P{app_start:false,server_start:true}),(false,true));assert_eq!(launch_plan(true,P{app_start:true,server_start:false}),(true,false));assert_eq!(launch_plan(true,P{app_start:true,server_start:true}),(true,true));assert_eq!(launch_plan(true,P::default()),(false,false));assert_eq!(launch_plan(false,P::default()),(true,false));}}

#[cfg(test)]
#[tokio::test(start_paused = true)]
async fn update_clock_announces_only_after_each_24_hours() {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let clock = tokio::spawn(run_update_clock(move || {
        let _ = sender.send(());
    }));
    tokio::task::yield_now().await;

    for _ in 0..2 {
        tokio::time::advance(Duration::from_secs(86_399)).await;
        tokio::task::yield_now().await;
        assert!(receiver.try_recv().is_err());
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(receiver.try_recv(), Ok(()));
    }
    clock.abort();
}