mod folder_picker;
mod localization;
#[cfg(any(test, feature = "self-installer"))]
mod self_install;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_registry;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_upgrade;
#[cfg(feature = "self-installer")]
mod update_worker;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_lifecycle;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_prerequisites;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_embedded;
#[cfg(test)]
mod self_install_share_probe;
#[cfg(test)]
mod self_install_relative_probe;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_safe_fs;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_machine;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_data;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_shortcuts;
mod self_install_elevation;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_cleanup;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_helper;
#[cfg(any(test, feature = "self-installer"))]
mod self_install_update_stage;
pub mod installer_wizard;
#[cfg(feature = "self-installer")]
pub mod self_installer_wizard;
mod ownership;
mod provisioning;
mod runtime_updates;
mod gpu_runtime;
mod gpu_monitor;
mod app_updates;
#[cfg(feature="local-update-test")]
pub fn test_app_update(version:String)->Result<(),String>{app_updates::test_install(version)}
mod certificate;
mod keys;
mod startup_model;
mod model_metrics;
mod model_lifecycle;
mod gguf_metadata;
mod package;
mod profiles;
mod bulk_planner;
mod storage;
mod removal;
mod preferences;
mod tray;
mod hub;
mod network_control;
use serde_json::{json, Value};
use std::{fs, io::{Read,Seek,SeekFrom,Write}, path::Path, process::{Command, Stdio}, time::Duration, sync::atomic::{AtomicBool,Ordering}};

pub struct InstanceGuard(windows_sys::Win32::Foundation::HANDLE);
impl Drop for InstanceGuard{fn drop(&mut self){unsafe{windows_sys::Win32::Foundation::CloseHandle(self.0);}}}
pub(crate) fn instance_mutex_name(executable:&Path)->String{use sha2::{Digest,Sha256};let normalized=executable.to_string_lossy().replace('/',"\\").to_lowercase();let hash=Sha256::digest(normalized.as_bytes());format!("Local\\NemoryModelServerApp-{}",hash[..16].iter().map(|x|format!("{x:02x}")).collect::<String>())}
pub fn acquire_single_instance()->Option<InstanceGuard>{
    use windows_sys::Win32::{Foundation::{GetLastError,ERROR_ALREADY_EXISTS,CloseHandle},System::Threading::{CreateMutexW,OpenProcess,QueryFullProcessImageNameW,PROCESS_QUERY_LIMITED_INFORMATION},UI::WindowsAndMessaging::{FindWindowExW,GetWindowThreadProcessId,ShowWindow,SetForegroundWindow,SW_RESTORE,SW_SHOW}};
    let exe=std::env::current_exe().ok()?;let exe=dunce::canonicalize(&exe).unwrap_or(exe);let name:Vec<u16>=instance_mutex_name(&exe).encode_utf16().chain(Some(0)).collect();
    let handle=unsafe{CreateMutexW(std::ptr::null(),0,name.as_ptr())};if handle.is_null(){return None}
    if unsafe{GetLastError()}==ERROR_ALREADY_EXISTS{
        if !std::env::args().any(|x|x=="--autostart"){
            let title:Vec<u16>="Nemory Model Server".encode_utf16().chain(Some(0)).collect();let mut previous=std::ptr::null_mut();
            loop{let window=unsafe{FindWindowExW(std::ptr::null_mut(),previous,std::ptr::null(),title.as_ptr())};if window.is_null(){break}previous=window;let mut pid=0;unsafe{GetWindowThreadProcessId(window,&mut pid)};let process=unsafe{OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid)};if process.is_null(){continue}let mut buffer=vec![0u16;32768];let mut length=buffer.len() as u32;let ok=unsafe{QueryFullProcessImageNameW(process,0,buffer.as_mut_ptr(),&mut length)};unsafe{CloseHandle(process)};if ok!=0{let path=Path::new(&String::from_utf16_lossy(&buffer[..length as usize])).to_path_buf();let path=dunce::canonicalize(&path).unwrap_or(path);if instance_mutex_name(&path)==instance_mutex_name(&exe){unsafe{ShowWindow(window,SW_RESTORE);ShowWindow(window,SW_SHOW);SetForegroundWindow(window);}break}}}
        }
        unsafe{CloseHandle(handle)};return None
    }Some(InstanceGuard(handle))
}

#[cfg(windows)]
use std::os::windows::process::CommandExt;
fn background_command(program: &str) -> Command {
    let mut command=Command::new(program);
    #[cfg(windows)] command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    command
}
static OPERATION: AtomicBool = AtomicBool::new(false);
struct OperationGuard;
impl OperationGuard { fn acquire() -> Result<Self,String> { OPERATION.compare_exchange(false,true,Ordering::AcqRel,Ordering::Acquire).map_err(|_| "Eine andere Serveraktion läuft bereits.".to_owned())?; Ok(Self) } }
impl Drop for OperationGuard { fn drop(&mut self) { OPERATION.store(false,Ordering::Release); } }
fn access_settings(root: &str) -> Result<Value,String> {
    let path=Path::new(root).join("config/server-access.json");
    let value:Value=serde_json::from_slice(&fs::read(path).map_err(|_| "Zugangskonfiguration ist nicht lesbar.".to_owned())?).map_err(|_| "Zugangskonfiguration ist ungültig.".to_owned())?;
    if value.get("apiKeyEnabled").and_then(Value::as_bool).is_none() { return Err("Schlüsselstatus ist ungültig.".into()); }
    Ok(value)
}
fn launcher(root: &str, action: &str) -> Result<(),String> {
    let owned=ownership::inspect(root)?;
    if let Some(conflict)=owned.conflict{return Err(conflict)}
    let script=Path::new(root).join("launcher.ps1");
    if !script.is_file(){ return Err("Starter wurde im Serververzeichnis nicht gefunden.".into()); }
    if action=="start" && !owned.gateway && Path::new(root).join("config/api-network.json").is_file() {
        network_control::sync_discovery(root,true)?;
    }
    let status=background_command("powershell.exe").args(["-NoLogo","-NoProfile","-NonInteractive","-ExecutionPolicy","Bypass","-File"])
        .arg(script).args(["-Action",action]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .status().map_err(|e|format!("Starter konnte nicht ausgeführt werden: {e}"))?;
    if !status.success(){return Err(format!("Starter fehlgeschlagen ({status}); bitte Serverlogs prüfen."));}
    Ok(())
}
fn key(root: &str) -> Option<String> {
    let dir = Path::new(root);
    let settings: Value = serde_json::from_str(&fs::read_to_string(dir.join("config/server-access.json")).ok()?).ok()?;
    if settings.get("apiKeyEnabled")?.as_bool()? {
        fs::read_to_string(dir.join("security/api-key.txt")).ok()?.lines().map(str::trim).find(|line|!line.is_empty()).map(str::to_owned)
    } else { None }
}
fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(4)).build().map_err(|e| e.to_string())
}
async fn get_json(c: &reqwest::Client, url: &str, token: &Option<String>) -> Result<Value, String> {
    let mut r = c.get(url);
    if let Some(k) = token { r = r.bearer_auth(k); }
    let response = r.send().await.map_err(|e| e.to_string())?;
    let status = response.status();
    if !status.is_success() { return Err(format!("HTTP {status}")); }
    response.json().await.map_err(|e| e.to_string())
}
fn reported_capabilities(props: &Value) -> Value {
    let get = |path: &str| props.pointer(path).and_then(Value::as_bool);
    let tools = match (
        get("/chat_template_caps/supports_tools"),
        get("/chat_template_caps/supports_tool_calls"),
    ) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (_, Some(true)) => Some(true),
        _ => None,
    };
    json!({
        "vision": get("/modalities/vision"),
        "tools": tools,
        "reasoningControl": get("/chat_template_caps/supports_reasoning_effort"),
        "audioInput": get("/modalities/audio"),
    })
}

#[tauri::command]
async fn server_snapshot(server_root: String) -> Result<Value, String> {
    let root = Path::new(&server_root);
    if !root.join("launcher.ps1").is_file() { return Err("Im angegebenen Serververzeichnis wurde kein Starter gefunden.".into()); }
    let access = fs::read_to_string(root.join("config/server-access.json")).ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|x| x.get("apiKeyEnabled").and_then(Value::as_bool));
    let ownership=ownership::check(server_root.clone()).await?;
    if !ownership.router||ownership.conflict.is_some(){return Ok(json!({"http":false,"https":false,"routerAvailable":false,"runtimeMissing":gpu_runtime::runtime_missing(root)?,"apiKeyEnabled":access,"apiAvailable":false,"keyExists":root.join("security/api-key.txt").is_file(),"info":null,"profiles":[],"portConflict":ownership.conflict}))}
    let auth = key(&server_root);
    let c = client()?;
    let net=network_control::read(&server_root)?;
    let control_port=net.as_ref().map(|n|n.internal_port).unwrap_or(11111);
    let control=format!("http://127.0.0.1:{control_port}");
    let router_health=get_json(&c,&format!("{control}/health"),&auth).await.is_ok();
    let external=net.as_ref().and_then(|n| if n.local_enabled {Some(("127.0.0.1".to_owned(),n.http_port,n.https_port))} else if n.lan_enabled {Some((n.lan_address.clone(),n.http_port,n.https_port))} else {None}).or_else(||if net.is_none(){Some(("127.0.0.1".to_owned(),11111,11112))}else{None});
    let health=if net.is_none()||ownership.gateway {if let Some((host,port,_))=&external {get_json(&c,&format!("http://{host}:{port}/health"),&auth).await.is_ok()}else{false}}else{false};
    let models = get_json(&c,&format!("{control}/v1/models"), &auth).await.ok();
    let info = get_json(&c,&format!("{control}/server-info.json"), &auth).await.ok();
    let mut profiles = Vec::new();
    if let Some(items) = models.as_ref().and_then(|x| x.get("data")).and_then(Value::as_array) {
        for m in items {
            let args = m.pointer("/status/args").and_then(Value::as_array);
            let get_arg = |name: &str| -> Option<String> {
                let a = args?;
                a.windows(2).find(|w| w[0].as_str()==Some(name)).and_then(|w| w[1].as_str()).map(str::to_owned)
            };
            let model_path = get_arg("--model");
            let bytes = model_path.as_ref().and_then(|p| fs::metadata(p).ok()).map(|m|m.len());
            let id = m.get("id").and_then(Value::as_str).unwrap_or("");
            let state = m.pointer("/status/value").and_then(Value::as_str).unwrap_or("unknown");
            let props = if matches!(state,"loaded"|"sleeping") {
                let mut url = reqwest::Url::parse(&format!("{control}/props")).map_err(|e|e.to_string())?;
                url.query_pairs_mut().append_pair("model", id).append_pair("autoload", "false");
                get_json(&c,url.as_str(),&auth).await.ok()
            } else { None };
            let context=props.as_ref().and_then(|p|p.pointer("/default_generation_settings/n_ctx").cloned());
            let reported = props.as_ref().map(reported_capabilities);
            let slot_busy=if state=="sleeping" {Some(false)} else if state=="loaded" {
                let metrics=if ownership.metrics {
                    let mut url=reqwest::Url::parse(&format!("{control}/metrics")).map_err(|e|e.to_string())?;
                    url.query_pairs_mut().append_pair("model",id).append_pair("autoload","false");
                    let mut request=c.get(url);if let Some(token)=&auth{request=request.bearer_auth(token)}
                    match request.send().await {Ok(response) if response.status().is_success()=>response.text().await.ok().and_then(|body|model_metrics::busy(&body)),_=>None}
                }else{None};
                if metrics.is_some()||ownership.idle_sleep {metrics} else {
                    let mut url=reqwest::Url::parse(&format!("{control}/slots")).map_err(|e|e.to_string())?;
                    url.query_pairs_mut().append_pair("model",id).append_pair("autoload","false");
                    get_json(&c,url.as_str(),&auth).await.ok().and_then(|s|s.as_array().cloned()).and_then(|slots|{
                        let values:Option<Vec<bool>>=slots.iter().map(|s|s.get("is_processing").and_then(Value::as_bool)).collect();
                        values.filter(|v|!v.is_empty()).map(|v|v.into_iter().any(|b|b))
                    })
                }
            } else {None};
            profiles.push(json!({"id": id, "state":state,"path":model_path,"size":bytes,"gpuSlot":m.get("nmsGpuSlot"),
              "configuredContext":get_arg("--ctx-size").and_then(|n|n.parse::<u64>().ok()),"gpuLayers":get_arg("--n-gpu-layers"),"configuredTemperature":get_arg("--temp").or_else(||get_arg("--temperature")),"configuredMaxTokens":get_arg("--n-predict").or_else(||get_arg("--predict")),"configuredReasoning":get_arg("--reasoning"),"configuredFlash":get_arg("--flash-attn"),"configuredProjector":get_arg("--mmproj"),
              "configuredOptions": {
                "topP": get_arg("--top-p"), "topK": get_arg("--top-k"), "minP": get_arg("--min-p"),
                "repeatPenalty": get_arg("--repeat-penalty"), "seed": get_arg("--seed"),
                "cacheTypeK": get_arg("--cache-type-k"), "cacheTypeV": get_arg("--cache-type-v"),
                "fitTargetMib": get_arg("--fit-target"), "loadMode": get_arg("--load-mode")
              },
              "loadedContext":context,"modelContext":m.get("context_length"),"meta":m.get("meta"),"reported":reported,"slotBusy":slot_busy}));
        }
    }
    let https = if net.is_some()&&!ownership.gateway {false}else{match fs::read(root.join("security/server-cert.pem")) {
        Ok(pem) => match reqwest::Certificate::from_pem(&pem) {
            Ok(cert) => match reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).add_root_certificate(cert).build() {
                Ok(c) => if let Some((host,_,port))=&external {get_json(&c,&format!("https://{host}:{port}/health"),&auth).await.is_ok()}else{false},
                Err(_) => false,
            },
            Err(_) => false,
        }, Err(_) => false,
    }};
    Ok(json!({"http":health,"https":https,"routerAvailable":router_health,"apiKeyEnabled":access,"apiAvailable":models.is_some(),"keyExists":root.join("security/api-key.txt").is_file(),"info":info,"profiles":profiles}))
}
#[tauri::command]
async fn server_action(server_root: String, action: String) -> Result<String, String> {
    let _guard=OperationGuard::acquire()?;
    if action != "start" && action != "stop" { return Err("Ungültige Aktion".into()); }
    let identity=ownership::check(server_root.clone()).await?;if let Some(conflict)=identity.conflict{return Err(conflict)}
    let r=server_root.clone();let a=action.clone();
    tauri::async_runtime::spawn_blocking(move || launcher(&r,&a)).await.map_err(|e|e.to_string())??;
    for _ in 0..15 {
        let s=server_snapshot(server_root.clone()).await?;
        if action=="start" && s["routerAvailable"]==true && s["apiAvailable"]==true && (network_control::read(&server_root)?.as_ref().is_some_and(|n|!n.local_enabled && !n.lan_enabled) || (s["http"]==true && s["https"]==true)) {return Ok("Server und Modell-API sind erreichbar.".into());}
        if action=="stop" && s["routerAvailable"]==false && s["http"]==false && s["https"]==false {return Ok("Server wurde beendet.".into());}
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Err(if action=="start" {"Starter beendet, aber HTTP, HTTPS oder Modell-API sind nicht vollständig erreichbar. Bitte Serverlogs und Zugang prüfen."} else {"Der Starter wurde ausgeführt, aber mindestens ein Endpunkt antwortet noch. Bitte Portbelegung prüfen."}.into())
}
fn memory_admission_message(error: &Value) -> Option<&str> {
    if error.pointer("/error/type")?.as_str()? != "memory_admission" { return None; }
    error.pointer("/error/message")?.as_str().filter(|message| !message.is_empty())
}

#[tauri::command]
async fn model_action(server_root: String, model: String, action: String) -> Result<String, String> {
    let _guard=OperationGuard::acquire()?;
    if action != "load" && action != "unload" {return Err("Ungültige Aktion".into());}
    ownership::require_router(&server_root).await?;
    let c=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(120)).build().map_err(|e|e.to_string())?;let token=key(&server_root);
    let port=network_control::read(&server_root)?.as_ref().map(|n|n.internal_port).unwrap_or(11111);let base=format!("http://127.0.0.1:{port}");
    let dual_gpu = gpu_runtime::read(Path::new(&server_root))?.dual();
    if action=="load" {
      let mut ready=false;
      for _ in 0..120 {
        let models=get_json(&c,&format!("{base}/v1/models"),&token).await?;
        let list=models.get("data").and_then(Value::as_array).ok_or("Modellliste ungültig.")?;
        let requested=list.iter().find(|m|m["id"].as_str()==Some(&model)).ok_or("Gewähltes Profil existiert nicht.")?;
        if requested.pointer("/status/value").and_then(Value::as_str)==Some("loaded"){return Ok("Profil ist bereits geladen.".into())}
        if requested.pointer("/status/value").and_then(Value::as_str)==Some("sleeping"){
          network_control::check_model_memory(&server_root, &model).await?;
          let mut wake=c.post(format!("{base}/tokenize")).json(&json!({"model":model,"content":"","add_special":false}));if let Some(k)=&token{wake=wake.bearer_auth(k)}
          let response=wake.send().await.map_err(|_|"Modell konnte nicht aufgeweckt werden.")?;
          if !response.status().is_success(){
            let status=response.status();
            let error=response.json::<Value>().await.unwrap_or(Value::Null);
            if let Some(message)=memory_admission_message(&error){return Err(message.into())}
            return Err(format!("Modell konnte nicht aufgeweckt werden (HTTP {status})."));
          }
          return Ok("Modell wird aus dem Ruhezustand geladen.".into());
        }
        let same_gpu = |m: &&Value| m.get("nmsGpuSlot") == requested.get("nmsGpuSlot");
        if list.iter().filter(same_gpu).any(|m|matches!(m.pointer("/status/value").and_then(Value::as_str),Some("loading"|"unloading"))) {tokio::time::sleep(Duration::from_millis(500)).await;continue;}
        if let Some(current)=list.iter().filter(same_gpu).find(|m|m.pointer("/status/value").and_then(Value::as_str)==Some("loaded")) {
          let current_id=current["id"].as_str().ok_or("Aktuelles Profil unbekannt.")?;
          let mut slots_url=reqwest::Url::parse(&format!("{base}/slots")).map_err(|_|"Ungültige Serveradresse.")?;slots_url.query_pairs_mut().append_pair("model",current_id).append_pair("autoload","false");
          let slots=match get_json(&c,slots_url.as_str(),&token).await {Ok(v)=>v,Err(_)=>{tokio::time::sleep(Duration::from_millis(500)).await;continue;}};
          let slots=slots.as_array().ok_or("Der Belegungsstatus des aktuellen Modells ist unbekannt.")?;
          if slots.iter().any(|s|s.get("is_processing").and_then(Value::as_bool)!=Some(false)){return Err("Das aktuelle Modell bearbeitet gerade eine Anfrage. Bitte nach deren Abschluss erneut wechseln.".into());}
          if dual_gpu {ready=true;break;}
          let mut unload=c.post(format!("{base}/models/unload")).json(&json!({"model":current_id}));if let Some(k)=&token{unload=unload.bearer_auth(k)}
          let response=unload.send().await.map_err(|e|e.to_string())?;if !response.status().is_success(){return Err(format!("Aktuelles Profil konnte nicht entladen werden (HTTP {}).",response.status()))}
          tokio::time::sleep(Duration::from_millis(300)).await;continue;
        }
        ready=true;break;
      }
      if !ready{return Err("Der vorherige Modellwechsel ist noch nicht abgeschlossen. Bitte erneut versuchen.".into());}
    }
    if action=="load" { network_control::check_model_memory(&server_root, &model).await?; }
    let mut request=c.post(format!("{base}/models/{action}")).json(&json!({"model":model}));if let Some(k)=token{request=request.bearer_auth(k)}
    let result=request.send().await.map_err(|e|e.to_string())?;
    if !result.status().is_success(){
      let status=result.status();
      let error=result.json::<Value>().await.unwrap_or(Value::Null);
      let message=error.pointer("/error/message").and_then(Value::as_str).unwrap_or_default();
      if let Some(message)=memory_admission_message(&error){return Err(message.into())}
      if message.contains("model limit reached"){return Err("Ein Modell lädt noch oder ist belegt. Bitte warten und erneut versuchen.".into())}
      return Err(format!("Server meldet HTTP {status}"));
    }
    Ok("Anfrage angenommen".into())
}
fn key_path(root: &str) -> std::path::PathBuf { Path::new(root).join("security/api-key.txt") }
fn make_secret() -> Result<String,String> {
    let mut bytes=[0u8;32]; getrandom::fill(&mut bytes).map_err(|_| "Sicherer Zufallsgenerator nicht verfügbar.".to_owned())?;
    Ok(format!("NMS-{}",bytes.iter().map(|b|format!("{b:02x}")).collect::<String>()))
}
fn apply_mode(root: &str, enabled: bool) -> Result<String,String> {
    let mut config=access_settings(root)?;
    if config["apiKeyEnabled"].as_bool()==Some(enabled) {return Ok("Schlüsselmodus ist bereits eingestellt.".into());}
    if enabled && fs::read_to_string(key_path(root)).ok().is_none_or(|k|k.trim().is_empty()){return Err("Bitte zuerst einen lesbaren API-Schlüssel erstellen.".into());}
    let old=fs::read(Path::new(root).join("config/server-access.json")).map_err(|e|e.to_string())?;
    launcher(root,"stop")?;
    config["apiKeyEnabled"]=json!(enabled);
    let path=Path::new(root).join("config/server-access.json");
    let apply=fs::write(&path,serde_json::to_vec(&config).map_err(|e|e.to_string())?).map_err(|e|e.to_string())
        .and_then(|_| launcher(root,"start"));
    if let Err(e)=apply {
        let restored=fs::write(&path,old).map_err(|x|x.to_string()).and_then(|_| launcher(root,"start"));
        return Err(match restored {Ok(())=>format!("Umstellung fehlgeschlagen: {e}. Vorheriger Modus wurde wiederhergestellt."),Err(x)=>format!("Umstellung fehlgeschlagen: {e}. Wiederherstellung fehlgeschlagen: {x}. Bitte Serverlogs prüfen.")});
    }
    Ok(if enabled {"API-Schlüssel ist aktiviert."}else{"API-Schlüssel ist deaktiviert."}.into())
}
fn update_secret(root: &str, rotate: bool) -> Result<String,String> {
    let cfg=access_settings(root)?;
    let active=cfg["apiKeyEnabled"].as_bool().unwrap_or(false);
    let path=key_path(root);
    let old=if path.exists(){Some(fs::read(&path).map_err(|_|"Vorhandener Schlüssel ist nicht lesbar.".to_owned())?)}else{None};
    if old.is_some() && !rotate {return Err("Es ist bereits ein Schlüssel vorhanden. Zum Ersetzen 'Schlüssel erneuern' verwenden.".into());}
    if old.is_none() && rotate {return Err("Es ist noch kein Schlüssel vorhanden. Bitte zuerst einen erstellen.".into());}
    if !path.parent().is_some_and(|p|p.is_dir()) {return Err("Das geschützte Sicherheitsverzeichnis fehlt.".into());}
    let secret=make_secret()?;
    if active {launcher(root,"stop")?;}
    let mut created=false;
    let write=if old.is_some(){fs::write(&path,secret.as_bytes())}else{
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f)=>{created=true; f.write_all(secret.as_bytes())}, Err(e)=>Err(e),
        }
    };
    let result=write.map_err(|_|"Schlüssel konnte nicht sicher gespeichert werden.".to_owned()).and_then(|_|if active {launcher(root,"start")}else{Ok(())});
    if let Err(e)=result {
        let restore=if let Some(previous)=old {fs::write(&path,previous).map_err(|_|"alter Schlüssel konnte nicht wiederhergestellt werden".to_owned())}else if created {fs::remove_file(&path).map_err(|_|"unvollständige Schlüsseldatei konnte nicht entfernt werden".to_owned())}else{Ok(())};
        let restart=if active && restore.is_ok(){launcher(root,"start")}else{Ok(())};
        return Err(format!("Schlüsseländerung fehlgeschlagen: {e}. Wiederherstellung: {}.",if restore.is_ok()&&restart.is_ok(){"erfolgreich"}else{"fehlgeschlagen; Server und Schlüsseldatei prüfen"}));
    }
    Ok(if rotate {"API-Schlüssel wurde erneuert."}else{"API-Schlüssel wurde erstellt."}.into())
}
#[tauri::command]
async fn access_action(server_root: String, action: String) -> Result<String,String> {
    let _guard=OperationGuard::acquire()?;
    tauri::async_runtime::spawn_blocking(move || match action.as_str() {
        "enable"=>apply_mode(&server_root,true), "disable"=>apply_mode(&server_root,false),
        "generate"=>update_secret(&server_root,false), "rotate"=>update_secret(&server_root,true),
        "copy"=>{
            let secret=fs::read(key_path(&server_root)).map_err(|_|"Es ist kein lesbarer API-Schlüssel vorhanden.".to_owned())?;
            let mut child=background_command("clip.exe").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_|"Zwischenablage nicht verfügbar.".to_owned())?;
            child.stdin.take().ok_or("Zwischenablage nicht verfügbar.")?.write_all(&secret).map_err(|_|"Kopieren fehlgeschlagen.")?;
            if !child.wait().map_err(|_|"Kopieren fehlgeschlagen.")?.success(){return Err("Kopieren fehlgeschlagen.".into());}
            Ok("API-Schlüssel wurde in die Zwischenablage kopiert.".into())
        },
        _=>Err("Ungültige Aktion.".into()),
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
async fn network_diagnostics() -> Result<Value,String> {
    tauri::async_runtime::spawn_blocking(|| {
        let script=r#"$ErrorActionPreference='Stop'; $rules=@(); foreach($n in @('Nemory llama-server BrainNode TCP 11111','Nemory HTTPS BrainNode TCP 11112')) { $r=Get-NetFirewallRule -DisplayName $n -ErrorAction SilentlyContinue | Select-Object -First 1; if($r) {$p=$r|Get-NetFirewallPortFilter;$a=$r|Get-NetFirewallAddressFilter;$rules+=@{name=$n;enabled=($r.Enabled.ToString() -eq 'True');direction=$r.Direction.ToString();action=$r.Action.ToString();profile=$r.Profile.ToString();port=$p.LocalPort;remote=@($a.RemoteAddress)}} }; foreach($r in @(Get-NetFirewallRule -Name 'NemoryModelServer-Gateway-*' -ErrorAction SilentlyContinue)) {if($r.Group -eq 'Nemory Model Server'){$p=$r|Get-NetFirewallPortFilter;$a=$r|Get-NetFirewallAddressFilter;$rules+=@{name=$r.DisplayName;enabled=($r.Enabled.ToString() -eq 'True');direction=$r.Direction.ToString();action=$r.Action.ToString();profile=$r.Profile.ToString();port=$p.LocalPort;remote=@($a.RemoteAddress)}} }; $ips=@(Get-NetIPAddress -AddressFamily IPv4 -ErrorAction Stop|Where-Object { $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*' }|ForEach-Object {$_.IPAddress}); @{ips=$ips;rules=$rules} | ConvertTo-Json -Compress -Depth 5"#;
        let output=background_command("powershell.exe").args(["-NoLogo","-NoProfile","-NonInteractive","-Command",script]).stdin(Stdio::null()).output().map_err(|_|"Netzwerkdiagnose konnte nicht gestartet werden.".to_owned())?;
        if !output.status.success(){return Err("Netzwerk- oder Firewallinformationen konnten nicht gelesen werden.".into());}
        serde_json::from_slice(&output.stdout).map_err(|_|"Antwort der Netzwerkdiagnose ist ungültig.".into())
    }).await.map_err(|e|e.to_string())?
}
#[tauri::command]
fn server_activity(server_root: String) -> Result<Vec<String>, String> {
    let logs = Path::new(&server_root).join("logs");
    let gpu = gpu_runtime::read(Path::new(&server_root))?;
    if gpu.managed() {
        let mut events = Vec::new();
        for slot in 1..=if gpu.dual() { 2 } else { 1 } {
            for stream in ["error", "out"] {
                let Ok(mut file)=fs::File::open(logs.join(format!("router-gpu-{slot}-{stream}.log"))) else {continue};
                let length=file.metadata().map_err(|e|e.to_string())?.len();
                file.seek(SeekFrom::Start(length.saturating_sub(131072))).map_err(|e|e.to_string())?;
                let mut bytes=Vec::new();file.read_to_end(&mut bytes).map_err(|e|e.to_string())?;
                events.extend(String::from_utf8_lossy(&bytes).lines().filter_map(model_log_event)
                    .map(|message|format!("GPU {slot} · {message}")));
            }
        }
        if events.len()>50 { events.drain(..events.len()-50); }
        return Ok(events);
    }
    let mut f=fs::File::open(logs.join("router-error.log")).map_err(|e|e.to_string())?;
    let length=f.metadata().map_err(|e|e.to_string())?.len();
    f.seek(SeekFrom::Start(length.saturating_sub(131072))).map_err(|e|e.to_string())?;
    let mut buf=Vec::new(); f.read_to_end(&mut buf).map_err(|e|e.to_string())?;
    let text=String::from_utf8_lossy(&buf);
    let mut events=Vec::new();
    for line in text.lines() {
        let msg=if line.contains("spawning server instance with name=") {Some("Modellinstanz wird geladen")}
          else if line.contains("evicting idle LRU") {Some("Inaktives Profil wird für eine neue Anfrage entladen")}
          else if line.contains("instance name=") && line.contains("exited with status 0") {Some("Modellinstanz wurde regulär beendet")}
          else if line.contains("server_on_li") && line.contains("listening on") {Some("Router ist gestartet")}
          else if line.contains("load_startup:") && line.contains("loading model") {Some("Startprofil wird geladen")}
          else if line.contains("HTTPS-Proxy bereit") {Some("HTTPS-Proxy gestartet")}
          else {None};
        if let Some(msg)=msg {
            let timestamp=line.split_whitespace().next().filter(|x|x.len()<20).unwrap_or("");
            events.push(format!("{timestamp}  {msg}"));
        } else if let Some(message) = model_log_event(line) {
            events.push(message);
        }
    }
    if let Ok(mut f)=fs::File::open(Path::new(&server_root).join("logs/router-out.log")) {
        let len=f.metadata().map(|m|m.len()).unwrap_or(0);let _=f.seek(SeekFrom::Start(len.saturating_sub(131072)));let mut b=Vec::new();let _=f.read_to_end(&mut b);
        for line in String::from_utf8_lossy(&b).lines(){if let Some(message)=model_log_event(line){events.push(message)}}
    }
    if let Ok(startup) = fs::read_to_string(Path::new(&server_root).join("logs/startup-memory.log")) {
        if !startup.trim().is_empty() { events.push(startup.trim().to_owned()); }
    }
    if events.len()>50 {events.drain(..events.len()-50);}
    Ok(events)
}
fn model_log_event(line:&str)->Option<String>{
    if let Some((_, placement)) = line.split_once("offloaded ") {
        if let Some((layers, _)) = placement.split_once(" layers to GPU") {
            if layers.split_once('/').is_some_and(|(gpu,total)| gpu.parse::<u32>().is_ok() && total.parse::<u32>().is_ok()) {
                return Some(format!("{layers} Modellschichten auf der GPU geladen"));
            }
        }
    }
    if line.contains("load_model:") {
        if let Some((_, value)) = line.split_once("n_ctx_slot = ") {
            if let Ok(context) = value.split(',').next()?.trim().parse::<u32>() {
                return Some(format!("Geladener Kontext: {context} Token"));
            }
        }
    }
    if line.contains("slot launch_slot_")&&line.contains("processing task"){return Some("Modellbearbeitung gestartet".into())}
    if line.contains("slot")&&line.contains("release:")&&line.contains("stop processing"){return Some("Modellbearbeitung beendet".into())}
    if line.contains("slot print_timing:")&&line.contains("eval time")&&!line.contains("prompt eval time"){
        let prefix=line.split("tokens per second").next()?;let value=prefix.split_whitespace().last()?.trim_start_matches('(').parse::<f64>().ok()?;
        if value.is_finite()&&(0.0..=1_000_000.0).contains(&value){return Some(format!("Modellgeschwindigkeit: {value:.1} Token/s"))}
    }None
}
#[tauri::command]
fn api_activity(server_root:String)->Result<Vec<Value>,String>{
    let path=Path::new(&server_root).join("logs/https-out.log");let mut f=match fs::File::open(path){Ok(f)=>f,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(vec![]),Err(e)=>return Err(e.to_string())};
    let len=f.metadata().map_err(|e|e.to_string())?.len();f.seek(SeekFrom::Start(len.saturating_sub(131072))).map_err(|e|e.to_string())?;let mut b=Vec::new();f.read_to_end(&mut b).map_err(|e|e.to_string())?;
    let mut result=Vec::new();for line in String::from_utf8_lossy(&b).lines(){
        let Some(json)=line.strip_prefix("NMS_API ") else{continue};let Ok(v)=serde_json::from_str::<Value>(json) else{continue};
        let (Some(time),Some(endpoint),Some(state),Some(protocol),Some(status),Some(duration))=(v["time"].as_str(),v["endpoint"].as_str(),v["state"].as_str(),v["protocol"].as_str(),v["status"].as_u64(),v["durationMs"].as_u64()) else{continue};
        if time.len()!=24||!time.ends_with('Z')||!time.is_ascii()||!matches!(endpoint,"/v1/chat/completions"|"/v1/completions"|"/completion"|"/v1/embeddings")||!matches!(state,"started"|"finished"|"aborted")||!matches!(protocol,"HTTP"|"HTTPS")||!(100..=599).contains(&status){continue}
        let model=v["model"].as_str().filter(|s|!s.is_empty()&&s.len()<=160&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b"._/-".contains(&b)));
        let input=v["inputTokens"].as_u64();let output=v["outputTokens"].as_u64();
        let gpu_slot=v["gpuSlot"].as_u64().filter(|s| matches!(s,1|2));
        let gpu_device=v["gpuDevice"].as_str().filter(|s| s.len()<=32 && crate::gpu_runtime::device_id_is_valid(s));
        result.push(json!({"time":time,"endpoint":endpoint,"state":state,"protocol":protocol,"status":status,"durationMs":duration,"model":model,"inputTokens":input,"outputTokens":output,"gpuSlot":gpu_slot,"gpuDevice":gpu_device}));
    }
    if result.len()>50{result.drain(..result.len()-50);}Ok(result)
}
#[tauri::command]
async fn gpu_activity()->Result<Value,String>{
    tauri::async_runtime::spawn_blocking(||{
        let output=background_command("nvidia-smi.exe").args(["--query-gpu=utilization.gpu,memory.used,memory.total","--format=csv,noheader,nounits"]).output().map_err(|_|"NVIDIA-Auslastung nicht verfügbar.")?;
        if !output.status.success(){return Err("NVIDIA-Auslastung nicht verfügbar.".to_owned())}
        let text=String::from_utf8_lossy(&output.stdout);let values:Vec<_>=text.lines().next().unwrap_or("").split(',').map(str::trim).collect();
        if values.len()!=3{return Err("NVIDIA-Auslastung nicht lesbar.".to_owned())}
        let parse=|s:&str|s.parse::<u64>().map_err(|_|"NVIDIA-Auslastung nicht lesbar.".to_owned());
        let (util,used,total)=(parse(values[0])?,parse(values[1])?,parse(values[2])?);
        if util>100||total==0||used>total{return Err("NVIDIA-Auslastung ist ungültig.".into())}
        Ok(json!({"gpuPercent":util,"vramUsedMiB":used,"vramTotalMiB":total}))
    }).await.map_err(|_|"NVIDIA-Auslastung nicht verfügbar.".to_owned())?
}
#[cfg(test)] mod activity_tests{
    #[test] fn model_events_only_extract_safe_numeric_details(){assert_eq!(super::model_log_event("slot print_timing: eval time = 20 ms (5.5 tokens per second) secret"),Some("Modellgeschwindigkeit: 5.5 Token/s".into()));assert_eq!(super::model_log_event("slot print_timing: prompt eval time = 20 ms (5.5 tokens per second) private"),None);assert_eq!(super::model_log_event("private prompt text"),None);}
    #[test] fn filters_gateway_log_and_excludes_unapproved_fields(){
        use std::{fs,path::Path,time::{SystemTime,UNIX_EPOCH}};
        let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let root=base.join(format!("activity-test-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(root.join("logs")).unwrap();
        let line=r#"NMS_API {"time":"2026-11-18T12:00:00.000Z","endpoint":"/v1/chat/completions","state":"finished","protocol":"HTTPS","status":200,"durationMs":1500,"content":"private-prompt","authorization":"secret"}"#;
        fs::write(root.join("logs/https-out.log"),format!("{line}\nNMS_API {{\"state\":\"bad\"}}\n")).unwrap();
        let events=super::api_activity(root.to_string_lossy().into_owned()).unwrap();assert_eq!(events.len(),1);let text=events[0].to_string();assert!(!text.contains("private-prompt")&&!text.contains("secret"));assert_eq!(events[0]["durationMs"],1500);
        fs::remove_file(root.join("logs/https-out.log")).unwrap();fs::remove_dir(root.join("logs")).unwrap();fs::remove_dir(root).unwrap();
    }
    #[test] #[ignore="queries the local NVIDIA GPU"] fn live_gpu_activity_is_available(){tauri::async_runtime::block_on(async{let v=super::gpu_activity().await.unwrap();assert!(v["gpuPercent"].as_u64().unwrap()<=100);assert!(v["vramTotalMiB"].as_u64().unwrap()>0)})}
    #[test] #[ignore="reads the local gateway activity log"] fn live_api_activity_is_parsed(){let events=super::api_activity(r"D:\AI\Server".into()).unwrap();assert!(events.iter().any(|e|e["state"]=="finished"&&e["protocol"]=="HTTPS"&&e["status"]==200));}
    #[test] #[ignore="reads the running server and its loaded model slot without changing it"] fn live_loaded_slot_reports_busy_state(){tauri::async_runtime::block_on(async{let s=super::server_snapshot(r"D:\AI\Server".into()).await.unwrap();let loaded=s["profiles"].as_array().unwrap().iter().find(|p|p["state"]=="loaded").expect("no loaded model");assert!(loaded["slotBusy"].is_boolean());})}
}
#[tauri::command]
async fn search_huggingface(query: String, task: Option<String>, author: Option<String>, sort: Option<String>, cursor: Option<String>) -> Result<Value, String> {
    if query.trim().len() < 2 {return Err("Bitte mindestens zwei Zeichen eingeben.".into());}
    let sort=sort.as_deref().unwrap_or("downloads");
    if !["downloads","likes","lastModified","createdAt"].contains(&sort){return Err("Unbekannte Sortierung.".into());}
    let mut url=reqwest::Url::parse("https://huggingface.co/api/models").map_err(|e|e.to_string())?;
    url.query_pairs_mut().append_pair("search",query.trim()).append_pair("filter","gguf").append_pair("limit","30").append_pair("full","true").append_pair("sort",sort).append_pair("direction","-1");
    if let Some(cursor)=cursor.as_deref().filter(|s|!s.is_empty()){if cursor.len()>4096{return Err("Ungültiger Suchcursor.".into())}url.query_pairs_mut().append_pair("cursor",cursor);}
    if let Some(author)=author.as_deref().map(str::trim).filter(|s|!s.is_empty()) {if author.len()>96 || !author.chars().all(|c|c.is_ascii_alphanumeric()||"-_.".contains(c)){return Err("Bitte einen gültigen Hugging-Face-Herausgeber eingeben.".into())}url.query_pairs_mut().append_pair("author",author);}
    if let Some(task)=task.as_deref().filter(|s|!s.is_empty()) {if !["text-generation","image-text-to-text","feature-extraction","sentence-similarity","automatic-speech-recognition","text-to-audio","text-to-image"].contains(&task){return Err("Unbekannter Modellfilter.".into())}url.query_pairs_mut().append_pair("pipeline_tag",task);}
    let c=reqwest::Client::builder().timeout(Duration::from_secs(20)).build().map_err(|e|e.to_string())?;
    let r=c.get(url).header("User-Agent","Nemory-Model-Server/0.1").send().await.map_err(|e|format!("Hugging Face nicht erreichbar: {e}"))?;
    if !r.status().is_success(){return Err(format!("Hugging Face meldet HTTP {}",r.status()));}
    let next=r.headers().get(reqwest::header::LINK).and_then(|v|v.to_str().ok()).and_then(|links|links.split(',').find(|part|part.contains("rel=\"next\""))).and_then(|part|part.split('<').nth(1)).and_then(|part|part.split('>').next()).and_then(|link|reqwest::Url::parse(link).ok()).filter(|u|u.scheme()=="https"&&u.host_str()==Some("huggingface.co")&&u.path()=="/api/models").and_then(|u|u.query_pairs().find(|(k,_)|k=="cursor").map(|(_,v)|v.into_owned()));
    let models:Value=r.json().await.map_err(|e|e.to_string())?;
    Ok(json!({"models":models,"nextCursor":next}))
}
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // The installed copy gets its own WebView profile. Development and other
    // installations must not silently share its setup state or cache.
    let mut context=tauri::generate_context!();
    // Tauri's current WindowConfig conversion does not forward data_directory.
    // Build the installed window explicitly so its WebView data never shares the
    // development profile, and so only its own profile can later be removed.
    let isolation=std::env::current_exe().ok().and_then(|exe|exe.parent().map(|p|p.join("nms-installed.marker"))).filter(|p|p.is_file()).map(|marker|{
        let id=provisioning::installation_identity(&marker).expect("Installationskennung ist nicht lesbar");
        let window=context.config_mut().app.windows.first_mut().expect("Hauptfenster fehlt");
        let config=window.clone();window.create=false;(config,id)
    });
    tauri::Builder::default()
      .manage(app_updates::RestartApproval::default())
      .setup(move|app|{if let Some((config,id))=&isolation{use tauri::Manager;let data=app.path().local_data_dir()?.join(&config.label).join("Nemory Model Server").join("Installations").join(id);let window=tauri::WebviewWindowBuilder::from_config(app.handle(),config)?.data_directory(data);
        #[cfg(feature = "local-update-test")]
        let window=if let Some(args)=localization::test_browser_args(){window.additional_browser_args(&args)}else{window};
        window.build()?;}tray::setup(app)}).on_window_event(tray::on_window_event)
      .invoke_handler(tauri::generate_handler![folder_picker::select_folder,provisioning::setup_options,provisioning::setup_new_instance,provisioning::record_install_locations,runtime_updates::check_runtime_update,runtime_updates::install_runtime_update,runtime_updates::install_vulkan_runtime,gpu_runtime::get_gpu_configuration,gpu_runtime::set_gpu_configuration,app_updates::check_app_update,app_updates::install_app_update,app_updates::confirm_app_update_restart,certificate::certificate_fingerprint,certificate::export_certificate,keys::list_api_keys,keys::change_api_key,model_lifecycle::get_model_lifecycle,model_lifecycle::set_model_lifecycle,startup_model::get_startup_model,startup_model::set_startup_model,server_snapshot,server_action,model_action,access_action,network_diagnostics,server_activity,api_activity,gpu_activity,gpu_monitor::gpu_adapters_activity,search_huggingface,storage::model_storage,removal::prepare_model_removal,removal::remove_model,preferences::get_startup_preferences,preferences::set_startup_preferences,preferences::get_hf_token,preferences::save_hf_token,preferences::remove_hf_token,tray::set_tray_root,tray::set_tray_language,tray::take_tray_error,tray::take_tray_stop,tray::get_launch_context,network_control::get_network_settings,network_control::set_network_settings,network_control::renew_network_certificate,network_control::ensure_firewall_rules,gguf_metadata::model_metadata,hub::hub_details,hub::start_download,package::start_package_download,package::package_status,package::pause_package,package::dismiss_package,hub::download_status,hub::pause_download,hub::cancel_download,hub::discard_download,hub::pending_downloads,hub::reconcile_auto_models,hub::scan_model_files,bulk_planner::preview_bulk_models,bulk_planner::add_bulk_models,profiles::create_download_profile,profiles::create_local_profile,profiles::add_local_model,profiles::get_profile_settings,profiles::set_profile_settings])
      .run(context).expect("error while running tauri application");
}
#[cfg(test)]
mod integration_tests {
    #[test]
    fn capability_reports_preserve_explicit_false_and_missing_fields() {
        let report = super::reported_capabilities(&serde_json::json!({
            "modalities": {"vision": false, "audio": true},
            "chat_template_caps": {"supports_tool_calls": true, "supports_tools": false}
        }));
        assert_eq!(report["vision"], false);
        assert_eq!(report["audioInput"], true);
        assert_eq!(report["tools"], false);
        assert!(report["reasoningControl"].is_null());
        let legacy = super::reported_capabilities(&serde_json::json!({
            "chat_template_caps": {"supports_tool_calls": true}
        }));
        assert_eq!(legacy["tools"], true);
        assert!(legacy["audioInput"].is_null());
    }

    #[test] fn single_instance_identity_is_tied_to_executable(){use std::path::Path;let one=super::instance_mutex_name(Path::new(r"E:\One\App.exe"));assert_eq!(one,super::instance_mutex_name(Path::new(r"e:\one\app.exe")));assert_ne!(one,super::instance_mutex_name(Path::new(r"E:\Other\App.exe")));}
    #[test] #[ignore="queries the real Hugging Face search API without downloading any model"]
    fn live_qwen3_catalog_search_returns_models(){tauri::async_runtime::block_on(async{let result=super::search_huggingface("qwen3".into(),None,None,None,None).await.unwrap();let found=result["models"].as_array().unwrap();assert!(!found.is_empty());assert!(found.iter().any(|v|v["id"].as_str().is_some_and(|id|id.to_ascii_lowercase().contains("qwen3"))));});}
    #[test]
    fn catalog_rejects_unknown_sort_and_invalid_publisher(){tauri::async_runtime::block_on(async{
        assert!(super::search_huggingface("qwen".into(),None,None,Some("invalid".into()),None).await.is_err());
        assert!(super::search_huggingface("qwen".into(),None,Some("Qwen/other".into()),None,None).await.is_err());
    });}
    #[test]
    fn live_catalog_filters_publisher_and_sorts_likes(){tauri::async_runtime::block_on(async{
        let result=super::search_huggingface("qwen".into(),None,Some("Qwen".into()),Some("likes".into()),None).await.unwrap();
        let found=result["models"].as_array().unwrap();assert!(!found.is_empty());
        assert!(found.iter().all(|v|v["id"].as_str().is_some_and(|id|id.starts_with("Qwen/"))));
        assert!(found.windows(2).all(|pair|pair[0]["likes"].as_u64().unwrap_or(0)>=pair[1]["likes"].as_u64().unwrap_or(0)));
    });}
    #[test]
    fn live_catalog_can_load_the_next_page(){tauri::async_runtime::block_on(async{
        let first=super::search_huggingface("qwen".into(),None,None,Some("downloads".into()),None).await.unwrap();
        let cursor=first["nextCursor"].as_str().expect("first page should have a next cursor");
        let second=super::search_huggingface("qwen".into(),None,None,Some("downloads".into()),Some(cursor.into())).await.unwrap();
        let first_ids:std::collections::HashSet<_>=first["models"].as_array().unwrap().iter().filter_map(|v|v["id"].as_str()).collect();
        assert!(!second["models"].as_array().unwrap().is_empty());
        assert!(second["models"].as_array().unwrap().iter().all(|v|v["id"].as_str().is_some_and(|id|!first_ids.contains(id))));
    });}
    use super::*;
    use std::time::{SystemTime,UNIX_EPOCH};
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    fn test_network(root:&Path){let sockets:Vec<_>=(0..3).map(|_|std::net::TcpListener::bind("127.0.0.1:0").unwrap()).collect();let p:Vec<_>=sockets.iter().map(|s|s.local_addr().unwrap().port()).collect();fs::write(root.join("config/api-network.json"),json!({"localEnabled":true,"lanEnabled":false,"lanAddress":"192.168.1.1","httpPort":p[0],"httpsPort":p[1],"internalPort":p[2]}).to_string()).unwrap();}
    #[test]
    fn secret_lifecycle_keeps_existing_secret_and_supports_rotation() {
        let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("access-test-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(root.join("config")).unwrap();fs::create_dir_all(root.join("security")).unwrap();let _cleanup=TempDir(root.clone());test_network(&root);
        fs::write(root.join("config/server-access.json"),br#"{"apiKeyEnabled":false}"#).unwrap();
        fs::write(root.join("launcher.ps1"),"param($Action)\nexit 0\n").unwrap();
        let r=root.to_str().unwrap();
        update_secret(r,false).unwrap(); let first=fs::read(key_path(r)).unwrap();
        assert_eq!(first.len(),68); assert!(update_secret(r,false).is_err()); assert_eq!(first,fs::read(key_path(r)).unwrap());
        update_secret(r,true).unwrap(); assert_ne!(first,fs::read(key_path(r)).unwrap());
        apply_mode(r,true).unwrap(); assert!(access_settings(r).unwrap()["apiKeyEnabled"].as_bool().unwrap());
        update_secret(r,true).unwrap(); apply_mode(r,false).unwrap(); assert!(!access_settings(r).unwrap()["apiKeyEnabled"].as_bool().unwrap());
    }
    #[test]
    fn failed_restart_rolls_back_access_configuration() {
        let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("access-failure-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(root.join("config")).unwrap();fs::create_dir_all(root.join("security")).unwrap();let _cleanup=TempDir(root.clone());test_network(&root);
        fs::write(root.join("config/server-access.json"),br#"{"apiKeyEnabled":false}"#).unwrap();fs::write(root.join("security/api-key.txt"),"test-only-secret").unwrap();
        fs::write(root.join("launcher.ps1"),"param($Action)\nif ($Action -eq 'start') { exit 1 }; exit 0\n").unwrap();
        let r=root.to_str().unwrap();assert!(apply_mode(r,true).is_err());assert!(!access_settings(r).unwrap()["apiKeyEnabled"].as_bool().unwrap());
    }
    #[test]
    #[ignore = "temporarily unloads and changes the live local model profile"]
    fn live_model_controls_load_unload_and_restore() {
        let root=r"D:\AI\Server".to_owned();
        let test=std::panic::catch_unwind(|| tauri::async_runtime::block_on(async {
            let snap=server_snapshot(root.clone()).await.unwrap();
            assert_eq!(snap["profiles"].as_array().unwrap().iter().find(|p|p["id"]=="qwen3.8-27b-8k").unwrap()["state"],"loaded");
            model_action(root.clone(),"qwen3.8-27b-8k".into(),"unload".into()).await.unwrap();
            for _ in 0..90 {let s=server_snapshot(root.clone()).await.unwrap();if s["profiles"].as_array().unwrap().iter().all(|p|p["state"]!="loaded"&&p["state"]!="unloading"){break}tokio::time::sleep(Duration::from_millis(500)).await;}
            model_action(root.clone(),"qwen3.8-27b-16k".into(),"load".into()).await.unwrap();
            let mut loaded=false;for _ in 0..100 {let s=server_snapshot(root.clone()).await.unwrap();if s["profiles"].as_array().unwrap().iter().any(|p|p["id"]=="qwen3.8-27b-16k" && p["state"]=="loaded" && p["loadedContext"]==16384){loaded=true;break}tokio::time::sleep(Duration::from_millis(500)).await;} assert!(loaded,"16K profile did not load");
        }));
        let restored=tauri::async_runtime::block_on(async {
            model_action(root.clone(),"qwen3.8-27b-8k".into(),"load".into()).await?;
            for _ in 0..100 {let s=server_snapshot(root.clone()).await?;if s["profiles"].as_array().unwrap().iter().any(|p|p["id"]=="qwen3.8-27b-8k"&&p["state"]=="loaded"&&p["loadedContext"]==8192){return Ok::<(),String>(())}tokio::time::sleep(Duration::from_millis(500)).await;}
            Err("8K-Profil konnte nicht wiederhergestellt werden".into())
        });
        assert!(restored.is_ok(),"{:?}",restored.err()); if let Err(e)=test {std::panic::resume_unwind(e);}
    }
    #[test]
    fn network_diagnostics_returns_parseable_status_without_changing_rules() {
        let status=tauri::async_runtime::block_on(network_diagnostics()).unwrap();
        assert!(status["ips"].is_array());assert!(status["rules"].is_array());
        for rule in status["rules"].as_array().unwrap(){assert!(rule["remote"].is_array());assert!(rule["enabled"].is_boolean());}
    }
    #[test]
    #[ignore = "temporarily writes a non-sensitive test value to the system clipboard"]
    fn live_clipboard_copy_uses_existing_key_file() {
        let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("clipboard-test-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(root.join("security")).unwrap();let _cleanup=TempDir(root.clone());
        fs::write(root.join("security/api-key.txt"),"nms_nonsecret_clipboard_test_4219").unwrap();
        tauri::async_runtime::block_on(access_action(root.to_str().unwrap().to_owned(),"copy".into())).unwrap();
        let output=background_command("powershell.exe").args(["-NoProfile","-STA","-NonInteractive","-Command","if ((Get-Clipboard -Raw) -eq 'nms_nonsecret_clipboard_test_4219') { exit 0 } else { exit 1 }"]).output().unwrap();
        assert!(output.status.success(),"clipboard did not contain the expected test value");
    }
    #[test]
    #[ignore = "temporarily changes local gateway configuration; restores legacy server"]
    fn live_local_gateway_migration_and_restore() {
        let root=r"D:\AI\Server";let path=Path::new(root).join("config/api-network.json");assert!(!path.exists(),"Refusing to replace an existing network configuration");
        let original=fs::read(Path::new(root).join("launcher.ps1")).unwrap();
        struct RestoreNetwork {root:String,original:Vec<u8>}
        impl Drop for RestoreNetwork {fn drop(&mut self){let _=launcher(&self.root,"stop");let p=Path::new(&self.root).join("config/api-network.json");if p.exists(){let _=fs::remove_file(p);}let _=fs::write(Path::new(&self.root).join("launcher.ps1"),&self.original);let _=launcher(&self.root,"start");}}
        let _restore=RestoreNetwork{root:root.into(),original};
        let result=std::panic::catch_unwind(|| tauri::async_runtime::block_on(async {
            let c=network_control::NetworkSettings{local_enabled:true,lan_enabled:false,..Default::default()};network_control::apply(root,c.clone()).unwrap();
            let snap=server_snapshot(root.into()).await.unwrap();assert_eq!(snap["routerAvailable"],true);assert_eq!(snap["http"],true);assert_eq!(snap["https"],true);assert_eq!(snap["apiAvailable"],true);
            let client=client().unwrap();assert!(get_json(&client,"http://192.168.178.10:11111/health",&None).await.is_err());
            let mut both_off=c;both_off.local_enabled=false;network_control::apply(root,both_off).unwrap();
            let snap=server_snapshot(root.into()).await.unwrap();assert_eq!(snap["routerAvailable"],true);assert_eq!(snap["http"],false);assert_eq!(snap["https"],false);assert_eq!(snap["apiAvailable"],true);
            assert!(get_json(&client,"http://127.0.0.1:11111/health",&None).await.is_err());
        }));
        drop(_restore);
        assert!(tauri::async_runtime::block_on(async {get_json(&client().unwrap(),"http://127.0.0.1:11111/health",&None).await.is_ok()}),"Legacy server did not restart");
        if let Err(e)=result {std::panic::resume_unwind(e)}
    }
    #[test]
    #[ignore = "shows a Windows administrator prompt to configure the requested LAN rules"]
    fn live_network_uac_and_independent_access() {
        let root=r"D:\AI\Server";let path=Path::new(root).join("config/api-network.json");assert!(!path.exists(),"Refusing to replace an existing network configuration");
        let original=fs::read(Path::new(root).join("launcher.ps1")).unwrap();
        struct Restore {root:String,original:Vec<u8>,commit:bool}
        impl Drop for Restore {fn drop(&mut self){if !self.commit{let _=launcher(&self.root,"stop");let p=Path::new(&self.root).join("config/api-network.json");if p.exists(){let _=fs::remove_file(p);}let _=fs::write(Path::new(&self.root).join("launcher.ps1"),&self.original);let _=launcher(&self.root,"start");}}}
        let mut restore=Restore{root:root.into(),original,commit:false};
        tauri::async_runtime::block_on(async {
            let both=network_control::NetworkSettings::default();network_control::apply(root,both.clone()).unwrap();
            let snap=server_snapshot(root.into()).await.unwrap();assert_eq!(snap["routerAvailable"],true);assert_eq!(snap["http"],true);assert_eq!(snap["https"],true);
            let http=client().unwrap();let cert=reqwest::Certificate::from_pem(&fs::read(Path::new(root).join("security/server-cert.pem")).unwrap()).unwrap();
            let tls=reqwest::Client::builder().no_proxy().add_root_certificate(cert).timeout(Duration::from_secs(5)).build().unwrap();
            for host in ["127.0.0.1","192.168.178.10"] {assert!(get_json(&http,&format!("http://{host}:11111/health"),&None).await.is_ok());assert!(get_json(&tls,&format!("https://{host}:11112/health"),&None).await.is_ok());}
            let mut network_only=both.clone();network_only.local_enabled=false;network_control::apply(root,network_only).unwrap();
            assert!(get_json(&http,"http://127.0.0.1:11111/health",&None).await.is_err());assert!(get_json(&http,"http://192.168.178.10:11111/health",&None).await.is_ok());
            assert!(get_json(&tls,"https://127.0.0.1:11112/health",&None).await.is_err());assert!(get_json(&tls,"https://192.168.178.10:11112/health",&None).await.is_ok());
            network_control::apply(root,both).unwrap();
            let snap=server_snapshot(root.into()).await.unwrap();assert_eq!(snap["routerAvailable"],true);assert_eq!(snap["http"],true);assert_eq!(snap["https"],true);assert_eq!(snap["apiAvailable"],true);
        });
        restore.commit=true;
    }
    #[test]
    #[ignore = "temporarily changes live external ports and restores them"]
    fn live_custom_ports_then_restore() {
        let root=r"D:\AI\Server";let original=network_control::read(root).unwrap().expect("network gateway must already be configured");
        struct RestorePorts {root:String,settings:network_control::NetworkSettings}
        impl Drop for RestorePorts {fn drop(&mut self){let _=network_control::apply(&self.root,self.settings.clone());}}
        let restore=RestorePorts{root:root.into(),settings:original.clone()};
        let mut changed=original.clone();changed.local_enabled=true;changed.lan_enabled=false;changed.http_port=12111;changed.https_port=12112;
        let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
            network_control::apply(root,changed).unwrap();let snapshot=server_snapshot(root.into()).await.unwrap();
            assert_eq!(snapshot["routerAvailable"],true);assert_eq!(snapshot["http"],true);assert_eq!(snapshot["https"],true);
            assert!(get_json(&client().unwrap(),"http://127.0.0.1:12111/health",&None).await.is_ok());assert!(get_json(&client().unwrap(),"http://127.0.0.1:11111/health",&None).await.is_err());
        }));
        drop(restore);let snap=tauri::async_runtime::block_on(server_snapshot(root.into())).unwrap();assert_eq!(snap["http"],true);assert_eq!(snap["https"],true);
        if let Err(e)=result{std::panic::resume_unwind(e)}
    }
    #[test]
    fn background_helper_does_not_show_console_window() {
        let script=r#"Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class ConsoleCheck { [DllImport("kernel32.dll")] public static extern IntPtr GetConsoleWindow(); [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h); }'; if ([ConsoleCheck]::IsWindowVisible([ConsoleCheck]::GetConsoleWindow())) {exit 1} else {exit 0}"#;
        let result=background_command("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",script]).output().unwrap();
        assert!(result.status.success(),"background helper unexpectedly created a visible console");
    }
    #[test]
    #[ignore = "runs a short live streaming response to verify busy-model protection"]
    fn live_busy_model_is_not_unloaded(){
      tauri::async_runtime::block_on(async {
       let c=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(90)).build().unwrap();
       let body=json!({"model":"qwen3.8-27b-8k","messages":[{"role":"user","content":"Write a numbered list of two hundred cities."}],"reasoning_effort":"none","temperature":0,"max_tokens":256,"stream":true});
       let mut response=c.post("http://127.0.0.1:11111/v1/chat/completions").json(&body).send().await.unwrap();assert!(response.status().is_success());
       let mut output=String::new();for _ in 0..20{let chunk=response.chunk().await.unwrap().unwrap();output.push_str(&String::from_utf8_lossy(&chunk));if output.contains("content"){break}}
       let err=model_action(r"D:\AI\Server".into(),"qwen3.8-27b-16k".into(),"load".into()).await.unwrap_err();assert!(err.contains("bearbeitet gerade"),"unexpected message: {err}");
       while let Some(chunk)=response.chunk().await.unwrap(){output.push_str(&String::from_utf8_lossy(&chunk));}assert!(output.contains("[DONE]"));
       let snapshot=server_snapshot(r"D:\AI\Server".into()).await.unwrap();assert!(snapshot["profiles"].as_array().unwrap().iter().any(|p|p["id"]=="qwen3.8-27b-8k"&&p["state"]=="loaded"));
      });
    }
    #[test]
    #[ignore = "reads the running server and its loaded profile"]
    fn live_loaded_profile_reports_actual_context_and_server_capabilities(){
      let snap=tauri::async_runtime::block_on(server_snapshot(r"D:\AI\Server".into())).unwrap();
      let loaded=snap["profiles"].as_array().unwrap().iter().find(|p|p["id"]=="qwen3.8-27b-8k").unwrap();
      assert_eq!(loaded["state"],"loaded");assert_eq!(loaded["loadedContext"],8192);assert!(loaded["reported"]["vision"].is_boolean());assert!(loaded["reported"]["tools"].is_boolean());
    }
    struct RestoreMode { root: String, enabled: bool }
    impl Drop for RestoreMode {fn drop(&mut self){let _=apply_mode(&self.root,self.enabled);let _=launcher(&self.root,"start");}}
    #[test]
    #[ignore = "modifies live local server and temporarily enables authentication"]
    fn live_server_controls_and_http_https_authentication() {
        tauri::async_runtime::block_on(async {
            let root=r"D:\AI\Server".to_owned();
            let original=access_settings(&root).unwrap()["apiKeyEnabled"].as_bool().unwrap();
            assert!(!original,"Live test expects Nemory key mode off");
            let _restore=RestoreMode{root:root.clone(),enabled:original};
            let c=client().unwrap(); let key_before=fs::read(key_path(&root)).unwrap();
            let snap=server_snapshot(root.clone()).await.unwrap();assert_eq!(snap["http"],true);assert_eq!(snap["https"],true);assert_eq!(snap["apiAvailable"],true);
            let pid_before=fs::read_to_string(Path::new(&root).join("config/router.pid")).unwrap();
            server_action(root.clone(),"start".into()).await.unwrap();assert_eq!(pid_before,fs::read_to_string(Path::new(&root).join("config/router.pid")).unwrap());
            server_action(root.clone(),"stop".into()).await.unwrap();assert!(get_json(&c,"http://127.0.0.1:11111/health",&None).await.is_err());
            server_action(root.clone(),"start".into()).await.unwrap();
            for _ in 0..60 {if get_json(&c,"http://127.0.0.1:11111/health",&None).await.is_ok(){break}tokio::time::sleep(Duration::from_millis(500)).await;}
            access_action(root.clone(),"enable".into()).await.unwrap();
            let cert=reqwest::Certificate::from_pem(&fs::read(Path::new(&root).join("security/server-cert.pem")).unwrap()).unwrap();
            let tls=reqwest::Client::builder().no_proxy().add_root_certificate(cert).timeout(Duration::from_secs(5)).build().unwrap();
            let token=String::from_utf8(key_before.clone()).unwrap().trim().to_owned();
            for (cl,base) in [(&c,"http://127.0.0.1:11111"),(&tls,"https://127.0.0.1:11112")] {
                let url=format!("{base}/v1/models");
                assert_eq!(cl.get(&url).send().await.unwrap().status().as_u16(),401);
                assert_eq!(cl.get(&url).bearer_auth("incorrect-test-key").send().await.unwrap().status().as_u16(),401);
                assert_eq!(cl.get(&url).bearer_auth(&token).send().await.unwrap().status().as_u16(),200);
                let payload=json!({"model":"qwen3.8-27b-8k","messages":[{"role":"user","content":"Reply OK."}],"reasoning_effort":"none","max_tokens":16});
                let chat_url=format!("{base}/v1/chat/completions");
                assert_eq!(cl.post(&chat_url).json(&payload).send().await.unwrap().status().as_u16(),401);
                let result=cl.post(&chat_url).bearer_auth(&token).json(&payload).timeout(Duration::from_secs(90)).send().await.unwrap();
                assert_eq!(result.status().as_u16(),200); let body:Value=result.json().await.unwrap(); assert_eq!(body["model"],"qwen3.8-27b-8k");
            }
            access_action(root.clone(),"disable".into()).await.unwrap();
            for (cl,base) in [(&c,"http://127.0.0.1:11111"),(&tls,"https://127.0.0.1:11112")] {
                assert_eq!(cl.get(format!("{base}/v1/models")).send().await.unwrap().status().as_u16(),200);
                let payload=json!({"model":"qwen3.8-27b-8k","messages":[{"role":"user","content":"Reply OK."}],"reasoning_effort":"none","max_tokens":16});
                let result=cl.post(format!("{base}/v1/chat/completions")).json(&payload).timeout(Duration::from_secs(90)).send().await.unwrap();
                assert_eq!(result.status().as_u16(),200);let body:Value=result.json().await.unwrap();assert_eq!(body["model"],"qwen3.8-27b-8k");
            }
            assert_eq!(key_before,fs::read(key_path(&root)).unwrap());
        });
    }
}

#[cfg(any(test,feature = "self-installer"))]
fn uninstall_instance_guard(target:&Path)->Result<Option<InstanceGuard>,String>{
    use sha2::{Digest,Sha256};
    use windows_sys::Win32::{Foundation::{CloseHandle,GetLastError,ERROR_ALREADY_EXISTS},System::Threading::CreateMutexW};
    let normalized=target.to_string_lossy().replace('/',"\\").to_lowercase();let hash=Sha256::digest(normalized.as_bytes());
    let name=format!("Local\\NemoryUninstall-{}",hash[..16].iter().map(|b|format!("{b:02x}")).collect::<String>());
    let wide:Vec<u16>=name.encode_utf16().chain(Some(0)).collect();
    let handle=unsafe{CreateMutexW(std::ptr::null(),0,wide.as_ptr())};if handle.is_null(){return Err("Die Deinstallation konnte nicht gesperrt werden.".into())}
    if unsafe{GetLastError()}==ERROR_ALREADY_EXISTS{unsafe{CloseHandle(handle)};return Ok(None)}
    Ok(Some(InstanceGuard(handle)))
}
#[cfg(test)]
#[test]
fn only_one_uninstaller_for_each_installation(){
    let target=std::env::temp_dir().join(format!("nms-uninstall-mutex-{}",std::process::id()));
    let first=uninstall_instance_guard(&target).unwrap().unwrap();assert!(uninstall_instance_guard(&target).unwrap().is_none());drop(first);assert!(uninstall_instance_guard(&target).unwrap().is_some());
}

/// Experimental entry point for the separately built elevated setup.
#[cfg(feature = "self-installer")]
pub fn self_installer_entry() {
    fn run() -> Result<(),String> {
        use std::{ffi::OsStr,os::windows::process::CommandExt,path::PathBuf,process::{Command,Stdio}};
        if !self_install_machine::elevated()? {return Err("Administratorrechte sind für das Setup erforderlich.".into())}
        let executable=std::env::current_exe().map_err(|_|"Setup-Datei fehlt.")?;
        let args:Vec<_>=std::env::args_os().collect();
        #[cfg(feature="local-update-test")]
        if args.get(1).is_some_and(|a|a=="--nms-local-test-install"){
            let target=PathBuf::from(args.get(2).ok_or("Testordner fehlt.")?);
            let mut bundle=self_install_embedded::LockedBundle::open(&executable)?;
            self_install_machine::install_locked(&mut bundle,&target,app_updates::build_version(),None)?;
            return Ok(());
        }
        if args.get(1).is_some_and(|a|a=="--nms-update"||a=="--nms-update-apply"||a=="--nms-update-recover"){return update_worker::entry(&executable,&args)}
        if args.get(1).is_some_and(|a|a=="--nms-self-uninstall-helper") {
            let target=PathBuf::from(args.get(2).ok_or("Installationspfad fehlt.")?);
            let pid=args.get(3).and_then(|s|s.to_str()).and_then(|s|s.parse::<u32>().ok()).ok_or("Prozesskennung fehlt.")?;
            use windows_sys::Win32::{Foundation::{CloseHandle,WAIT_OBJECT_0},Storage::FileSystem::SYNCHRONIZE,System::Threading::{OpenProcess,WaitForSingleObject}};
            let handle=unsafe{OpenProcess(SYNCHRONIZE,0,pid)};
            if !handle.is_null(){let waited=unsafe{WaitForSingleObject(handle,60_000)};unsafe{CloseHandle(handle)};if waited!=WAIT_OBJECT_0{return Err("Das ursprüngliche Deinstallationsprogramm ist noch geöffnet.".into())}}
            let Some(_guard)=uninstall_instance_guard(&target)? else {self_install_cleanup::schedule_self_cleanup(&executable)?;return Ok(())};
            self_installer_wizard::run(executable.clone(),Some(target),None);
            return Ok(())
        }
        if executable.file_name().is_some_and(|name|name.eq_ignore_ascii_case(OsStr::new("uninstall.exe"))) {
            let target=executable.parent().ok_or("Installationspfad fehlt.")?.to_path_buf();
            let Some(_guard)=uninstall_instance_guard(&target)? else {return Ok(())};
            let helper=self_install_machine::stage_machine_uninstaller(&target)?;
            let mut process=Command::new(helper.path());
            // A launch from Explorer can inherit the installation directory. Keep the helper outside the directory it removes.
            process.current_dir(self_install_cleanup::system_directory()?).arg("--nms-self-uninstall-helper").arg(&target).arg(std::process::id().to_string()).creation_flags(0x08000000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_|"Deinstallationshelfer konnte nicht gestartet werden.")?;
            helper.detach();
            return Ok(())
        }
        // This digest pins the verified Microsoft offline runtime in this build.
        const WEBVIEW_SHA256: [u8;32] = [0xd3,0xcb,0xe8,0xfe,0xdb,0x10,0x42,0x82,0xd7,0x45,0xff,0xf1,0x06,0x99,0x3e,0xfe,0xad,0x51,0xae,0x94,0xf5,0x59,0x5a,0x4e,0x75,0x80,0x44,0x46,0xa9,0x74,0xf9,0xc3];
        let mut locked=self_install_embedded::LockedBundle::open(&executable)?;
        self_install_prerequisites::ensure_locked_offline_webview2(&mut locked,&self_install_machine::program_data()?,&WEBVIEW_SHA256)?;
        let package=std::sync::Arc::new(std::sync::Mutex::new(locked));
        self_installer_wizard::run(executable,None,Some(package));
        Ok(())
    }
    if let Err(message)=run(){
        #[cfg(feature="local-update-test")]
        if std::env::args().nth(1).is_some_and(|arg|arg.starts_with("--nms-")){
            update_worker::record_test_error(&message);
            std::process::exit(1);
        }
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW,MB_ICONERROR,MB_OK};
        let localized=localization::diagnostic(&message,localization::windows_language());
        let text:Vec<u16>=localized.encode_utf16().chain(Some(0)).collect();
        let title:Vec<u16>="Nemory Model Server – Setup".encode_utf16().chain(Some(0)).collect();
        unsafe{MessageBoxW(std::ptr::null_mut(),text.as_ptr(),title.as_ptr(),MB_OK|MB_ICONERROR)};
        std::process::exit(1)
    }
}
