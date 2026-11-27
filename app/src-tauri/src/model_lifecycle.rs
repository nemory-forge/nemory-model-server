//! Experimental model startup and idle settings. No live server changes yet.
use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::Path};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ModelLifecycle {
    pub load_last_model: bool,
    /// Zero means no automatic sleep; other values are fixed UI choices.
    pub idle_minutes: u32,
}
impl ModelLifecycle {
    fn validate(&self) -> Result<(), String> {
        if ![0, 5, 15, 30, 60, 120].contains(&self.idle_minutes) { return Err("Ungültige Zeit für das automatische Entladen.".into()); }
        Ok(())
    }
}

fn legacy_enabled(root: &Path) -> Result<bool, String> {
    let text=fs::read_to_string(root.join("config/models.ini")).map_err(|_| "Modellprofile konnten nicht gelesen werden.")?;
    let mut found=false;
    for line in text.lines() {
        if line.trim().starts_with('#') { continue; }
        if let Some((name,value))=line.split_once('=') {
            if name.trim()=="load-on-startup" && value.split(['#',';']).next().unwrap_or("").trim().eq_ignore_ascii_case("true") {
                if found {return Err("Mehrere Startprofile konfiguriert; bitte Konfiguration prüfen.".into())}
                found=true;
            }
        }
    }
    Ok(found)
}

pub(crate) fn read(root: &Path) -> Result<ModelLifecycle, String> {
    let path=root.join("config/model-lifecycle.json");
    let value=match fs::read(&path) {
        Ok(data)=>serde_json::from_slice::<ModelLifecycle>(&data).map_err(|_| "Modelleinstellungen sind ungültig.")?,
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>ModelLifecycle{load_last_model:legacy_enabled(root)?,idle_minutes:0},
        Err(_)=>return Err("Modelleinstellungen sind nicht lesbar.".into()),
    };
    value.validate()?;Ok(value)
}

pub(crate) fn write(root: &Path, settings: &ModelLifecycle) -> Result<(), String> {
    settings.validate()?;
    let config=root.join("config");
    if !config.is_dir() {return Err("Serverkonfiguration ist nicht verfügbar.".into())}
    let mut random=[0u8;16];getrandom::fill(&mut random).map_err(|_|"Temporäre Datei konnte nicht erzeugt werden.")?;
    let name=random.iter().map(|byte|format!("{byte:02x}")).collect::<String>();
    let temporary=config.join(format!(".nms-model-lifecycle-{name}.tmp"));
    let mut file=fs::OpenOptions::new().write(true).create_new(true).open(&temporary).map_err(|_|"Modelleinstellungen konnten nicht gespeichert werden.")?;
    let data=serde_json::to_vec(settings).map_err(|_|"Modelleinstellungen sind ungültig.")?;
    file.write_all(&data).and_then(|_|file.sync_all()).map_err(|_|"Modelleinstellungen konnten nicht gespeichert werden.")?;
    drop(file);
    fs::rename(&temporary,config.join("model-lifecycle.json")).map_err(|_|"Modelleinstellungen konnten nicht übernommen werden.")?;
    Ok(())
}

#[tauri::command]
pub(crate) fn get_model_lifecycle(server_root:String)->Result<ModelLifecycle,String>{read(Path::new(&server_root))}

#[tauri::command]
pub(crate) fn set_model_lifecycle(server_root:String,settings:ModelLifecycle)->Result<ModelLifecycle,String>{
 let _guard=crate::OperationGuard::acquire()?;
 settings.validate()?;let root=Path::new(&server_root);let _previous=read(root)?;
 crate::network_control::install(&server_root)?;
 write(root,&settings)?;Ok(settings)
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] #[ignore="isolated launcher and router with CPU model; no changes to the user's server"]
    fn lifecycle_starts_last_sleeps_wakes_and_can_start_empty(){
        use std::{net::{Ipv4Addr,TcpListener},time::Duration};
        let model=Path::new(r"D:\AI\Models\Qwen\Qwen2.5-0.5B-Instruct-GGUF\qwen2.5-0.5b-instruct-q4_k_m.gguf");assert!(model.is_file());
        let root=std::env::temp_dir().join(format!("nms-model-life-e2e-{}-{}",std::process::id(),getrandom::u64().unwrap()));fs::create_dir(&root).unwrap();
        for dir in ["bin","runtime","config","logs","security","cache"]{fs::create_dir(root.join(dir)).unwrap()}
        let bin=Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer/payload/bin");for entry in fs::read_dir(bin).unwrap(){let entry=entry.unwrap();if entry.file_type().unwrap().is_file(){fs::hard_link(entry.path(),root.join("bin").join(entry.file_name())).unwrap()}}
        fs::hard_link(r"E:\Development\Tools\NemoryModelServer\node-v24.22.3\node-v24.22.3-win-x64\node.exe",root.join("runtime/node.exe")).unwrap();
        let sockets:Vec<_>=(0..3).map(|_|TcpListener::bind("127.0.0.1:0").unwrap()).collect();let ports:Vec<_>=sockets.iter().map(|s|s.local_addr().unwrap().port()).collect();drop(sockets);
        fs::write(root.join("config/api-network.json"),serde_json::json!({"localEnabled":true,"lanEnabled":false,"lanAddress":"192.168.1.1","httpPort":ports[1],"httpsPort":ports[2],"internalPort":ports[0]}).to_string()).unwrap();
        fs::write(root.join("config/server-access.json"),br#"{"apiKeyEnabled":false}"#).unwrap();
        let (cert,key)=crate::provisioning::generate_certificate(Ipv4Addr::new(192,168,1,1)).unwrap();fs::write(root.join("security/server-cert.pem"),cert).unwrap();fs::write(root.join("security/server-key.pem"),key).unwrap();
        fs::write(root.join("launcher.ps1"),"param([string]$Action='status')\nexit 0\n").unwrap();
        let model=model.to_string_lossy().replace('\\',"/");let section=|id:&str|format!("[{id}]\nmodel = {model}\nctx-size = 512\nn-gpu-layers = 0\n");
        fs::write(root.join("config/models.ini"),format!("version = 1\n{}load-on-startup = true\n{}",section("first"),section("second"))).unwrap();
        fs::write(root.join("config/last-model.json"),br#"{"model":"second"}"#).unwrap();
        let root_string=root.to_string_lossy().into_owned();
        struct Stop(String);impl Drop for Stop{fn drop(&mut self){let _=crate::launcher(&self.0,"stop");}}
        let stop=Stop(root_string.clone());
        let patch=||{let file=root.join("launcher-v2.ps1");let text=fs::read_to_string(&file).unwrap();let old="$net.internalPort -ne 11113";assert!(text.contains(old));let text=text.replace(old,&format!("$net.internalPort -ne {}",ports[0]));let old="'--sleep-idle-seconds',([string]$idleSeconds)";assert!(text.contains(old));fs::write(file,text.replace(old,"'--sleep-idle-seconds','5'")).unwrap();};
        set_model_lifecycle(root_string.clone(),ModelLifecycle{load_last_model:true,idle_minutes:5}).unwrap();patch();
        crate::launcher(&root_string,"start").unwrap();
        tauri::async_runtime::block_on(async {
            let mut loaded=false;for _ in 0..200 {if let Ok(snapshot)=crate::server_snapshot(root_string.clone()).await{if snapshot["profiles"].as_array().is_some_and(|items|items.iter().any(|p|p["id"]=="second"&&p["state"]=="loaded")){loaded=true;break}}tokio::time::sleep(Duration::from_millis(100)).await}assert!(loaded,"Letztes Modell wurde nicht geladen");
            tokio::time::sleep(Duration::from_secs(7)).await;
            let snapshot=crate::server_snapshot(root_string.clone()).await.unwrap();let items=snapshot["profiles"].as_array().unwrap();let profile=items.iter().find(|p|p["id"]=="second").unwrap();assert_eq!(profile["state"],"sleeping");
            crate::model_action(root_string.clone(),"second".into(),"load".into()).await.unwrap();
            let mut woke=false;for _ in 0..100 {if let Ok(snapshot)=crate::server_snapshot(root_string.clone()).await{if snapshot["profiles"].as_array().is_some_and(|items|items.iter().any(|p|p["id"]=="second"&&p["state"]=="loaded")){woke=true;break}}tokio::time::sleep(Duration::from_millis(100)).await}assert!(woke,"Modell wurde nicht aufgeweckt");
            tokio::time::sleep(Duration::from_secs(7)).await;
            let sleeping=crate::server_snapshot(root_string.clone()).await.unwrap();assert!(sleeping["profiles"].as_array().unwrap().iter().any(|v|v["id"]=="second"&&v["state"]=="sleeping"));
            let client=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(60)).build().unwrap();
            let response=client.post(format!("http://127.0.0.1:{}/v1/chat/completions",ports[1])).json(&serde_json::json!({"model":"first","messages":[{"role":"user","content":"Hi"}],"max_tokens":4})).send().await.unwrap();assert!(response.status().is_success());
            let mut recorded=false;for _ in 0..100 {if fs::read(root.join("config/last-model.json")).ok().and_then(|v|serde_json::from_slice::<serde_json::Value>(&v).ok()).is_some_and(|v|v["model"]=="first"){recorded=true;break}tokio::time::sleep(Duration::from_millis(100)).await}assert!(recorded,"Externer Modellwechsel wurde nicht gespeichert");
        });
        crate::launcher(&root_string,"stop").unwrap();let last:serde_json::Value=serde_json::from_slice(&fs::read(root.join("config/last-model.json")).unwrap()).unwrap();assert_eq!(last["model"],"first");
        set_model_lifecycle(root_string.clone(),ModelLifecycle{load_last_model:true,idle_minutes:0}).unwrap();patch();crate::launcher(&root_string,"start").unwrap();
        tauri::async_runtime::block_on(async {let mut ready=false;for _ in 0..200{if let Ok(s)=crate::server_snapshot(root_string.clone()).await{if s["profiles"].as_array().is_some_and(|p|p.iter().any(|v|v["id"]=="first"&&v["state"]=="loaded")){ready=true;break}}tokio::time::sleep(Duration::from_millis(100)).await}assert!(ready,"Zuletzt extern angefordertes Modell wurde nicht gestartet")});
        crate::launcher(&root_string,"stop").unwrap();
        set_model_lifecycle(root_string.clone(),ModelLifecycle{load_last_model:false,idle_minutes:0}).unwrap();patch();crate::launcher(&root_string,"start").unwrap();
        tauri::async_runtime::block_on(async {let mut ready=false;for _ in 0..100{if let Ok(s)=crate::server_snapshot(root_string.clone()).await{if s["routerAvailable"]==true{assert!(s["profiles"].as_array().unwrap().iter().all(|p|p["state"]!="loaded"));ready=true;break}}tokio::time::sleep(Duration::from_millis(100)).await}assert!(ready)});
        crate::launcher(&root_string,"stop").unwrap();drop(stop);
        let actual=dunce::canonicalize(&root).unwrap();assert_eq!(actual.parent(),Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));assert!(actual.file_name().unwrap().to_string_lossy().starts_with("nms-model-life-e2e-"));fs::remove_dir_all(actual).unwrap();
    }    #[test]
    fn migrates_start_option_and_rejects_invalid_idle_without_touching_profiles() {
        let root=std::env::temp_dir().join(format!("nms-lifecycle-config-{}-{}",std::process::id(),getrandom::u64().unwrap()));
        fs::create_dir(&root).unwrap();fs::create_dir(root.join("config")).unwrap();
        let ini=root.join("config/models.ini");let original="version = 1\n[a]\nmodel = a.gguf\nload-on-startup = true # existing\n";
        fs::write(&ini,original).unwrap();
        assert_eq!(read(&root).unwrap(),ModelLifecycle{load_last_model:true,idle_minutes:0});
        let settings=ModelLifecycle{load_last_model:true,idle_minutes:15};write(&root,&settings).unwrap();assert_eq!(read(&root).unwrap(),settings);
        assert!(write(&root,&ModelLifecycle{load_last_model:false,idle_minutes:7}).is_err());
        assert_eq!(read(&root).unwrap(),settings);assert_eq!(fs::read_to_string(&ini).unwrap(),original);
        let changed=ModelLifecycle{load_last_model:false,idle_minutes:0};write(&root,&changed).unwrap();assert_eq!(read(&root).unwrap(),changed);
        fs::remove_file(root.join("config/model-lifecycle.json")).unwrap();fs::remove_file(ini).unwrap();fs::remove_dir(root.join("config")).unwrap();fs::remove_dir(root).unwrap();
    }
}
