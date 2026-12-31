mod folder_picker;
mod localization;
#[cfg(test)]
mod test_paths {
    use std::{path::PathBuf, sync::LazyLock};

    fn configured(name: &str) -> String {
        std::env::var(name).unwrap_or_else(|_| panic!("Set {name} for this opt-in test"))
    }

    pub static SERVER: LazyLock<String> = LazyLock::new(|| configured("NMS_TEST_SERVER_ROOT"));
    pub static MODELS: LazyLock<String> = LazyLock::new(|| configured("NMS_TEST_MODEL_ROOT"));
    pub static LAN: LazyLock<String> = LazyLock::new(|| configured("NMS_TEST_LAN_ADDRESS"));
    pub static TOOLS: LazyLock<String> = LazyLock::new(|| configured("NMS_TEST_TOOLS_ROOT"));

    pub fn tool(path: &str) -> PathBuf {
        PathBuf::from(TOOLS.as_str()).join(path)
    }
}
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
#[cfg(any(test, feature = "self-installer"))]
mod self_install_progress;
#[cfg(feature = "self-installer")]
mod setup_update;
mod ownership;
mod provisioning;
mod runtime_updates;
mod strata_updates;
mod ple_catalog;
mod strata_import;
mod gpu_runtime;
mod gpu_monitor;
mod system_monitor;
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
mod package_registry;
mod model_store;
mod model_package_recipe;
mod profiles;
mod profile_presets;
mod runtime_profile;
mod prompt_cache;
mod log_retention;
mod bulk_planner;
mod storage;
mod removal;
mod preferences;
mod tray;
mod hub;
mod network_control;
use serde_json::{json, Value};
use std::{fs, io::{BufRead,BufReader,Read,Seek,SeekFrom,Write}, path::Path, process::{Command, Stdio}, time::Duration, sync::atomic::{AtomicBool,Ordering}};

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
    static CLIENT: std::sync::OnceLock<Result<reqwest::Client, String>> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(4))
        .build().map_err(|e| e.to_string())).clone()
}
fn local_catalogue_client() -> Option<&'static reqwest::Client> {
    static CLIENT: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(4)).build().ok()).as_ref()
}
async fn get_json(c: &reqwest::Client, url: &str, token: &Option<String>) -> Result<Value, String> {
    let mut r = c.get(url);
    if let Some(k) = token { r = r.bearer_auth(k); }
    let response = r.send().await.map_err(|e| e.to_string())?;
    let status = response.status();
    if !status.is_success() { return Err(format!("HTTP {status}")); }
    response.json().await.map_err(|e| e.to_string())
}

fn merge_strata_metrics(placement: &mut Option<Value>, usage: &mut Option<Value>, metrics: &Value, id: &str) -> Option<bool> {
    let engine = &metrics["engine"];
    if !engine["model"].as_str().is_some_and(|model| model.eq_ignore_ascii_case(id)) {
        return None;
    }

    let cache = &metrics["conversation_cache"];
    let number = |value: &Value| value.as_f64().filter(|value| value.is_finite() && *value >= 0.0);
    let mut measurements = serde_json::Map::new();
    for (name, value) in [
        ("gpuExpertSlots", engine["expert_slots_primary"].as_u64().or_else(|| engine["expert_slots"].as_u64())),
        ("totalExperts", engine["experts"].as_u64()),
        ("gpuExperts", engine["vram_experts"].as_u64()),
        ("hostExperts", engine["host_experts"].as_u64()),
        ("conversationCacheSlots", cache["slots"].as_u64().or_else(|| engine["conversation_cache_slots"].as_u64())),
    ] {
        if let Some(value) = value {
            measurements.insert(name.into(), json!(value));
        }
    }
    for (name, value) in [
        ("expertCacheMiB", number(&engine["expert_cache_mib"])),
        ("conversationCacheMiB", number(&cache["budget_mib"])
            .or_else(|| number(&engine["conversation_cache_mib"]))
            .or_else(|| number(&engine["slot_cache_mib"]))),
        ("conversationCacheDiskMiB", number(&cache["disk_mib"])),
        ("conversationCacheDiskLimitMiB", number(&cache["disk_cap_mib"])),
    ] {
        if let Some(value) = value {
            measurements.insert(name.into(), json!(value));
        }
    }
    for (name, value) in [
        ("conversationCacheEnabled", cache["enabled"].as_bool()),
        ("conversationCacheDiskEnabled", cache["disk_on"].as_bool()),
    ] {
        if let Some(value) = value {
            measurements.insert(name.into(), json!(value));
        }
    }
    if !measurements.is_empty() {
        let current = placement.get_or_insert_with(|| json!({}));
        if let Some(fields) = current.as_object_mut() {
            for (name, value) in measurements {
                fields.entry(name).or_insert(value);
            }
        }
    }
    let totals = &metrics["totals"];
    if let (Some(requests), Some(input), Some(output)) = (
        totals["requests"].as_u64(), totals["prompt_tokens"].as_u64(), totals["output_tokens"].as_u64(),
    ) {
        let mut counters = json!({"requests":requests,"inputTokens":input,"outputTokens":output});
        if let Some(reused) = totals["reused"].as_u64() { counters["cachedInputTokens"] = json!(reused); }
        if let Some(reused) = metrics.pointer("/requests/0/reused").and_then(Value::as_u64) {
            counters["lastCachedInputTokens"] = json!(reused);
        }
        *usage = Some(counters);
    }
    match metrics["live"]["state"].as_str() {
        Some("reading" | "generating") => Some(true),
        Some("idle") => Some(false),
        _ => None,
    }
}

#[test]
fn merges_running_strata_cache_metrics_without_exposing_request_data() {
    let mut placement = Some(json!({"fileReadMb":0}));
    let mut usage = None;
    let metrics = json!({
        "engine":{"model":"qwen4","expert_slots_primary":5076,"expert_cache_mib":5723,"experts":10240},
        "conversation_cache":{"enabled":false,"budget_mib":0,"slots":4,"disk_on":false},
        "live":{"state":"generating"},
        "totals":{"requests":42,"prompt_tokens":2500,"output_tokens":1475,"reused":2300},
        "requests":[{"prompt":"private prompt","reused":210}],
    });
    assert_eq!(merge_strata_metrics(&mut placement, &mut usage, &metrics, "different-model"), None);
    assert_eq!(placement, Some(json!({"fileReadMb":0})));
    assert!(usage.is_none());
    assert_eq!(merge_strata_metrics(&mut placement, &mut usage, &metrics, "qwen4"), Some(true));
    assert_eq!(usage, Some(json!({"requests":42,"inputTokens":2500,"outputTokens":1475,
        "cachedInputTokens":2300,"lastCachedInputTokens":210})));
    let placement = placement.unwrap();
    assert_eq!(placement["fileReadMb"], json!(0));
    assert_eq!(placement["expertCacheMiB"].as_f64(), Some(5723.0));
    assert_eq!(placement["gpuExpertSlots"], json!(5076));
    assert_eq!(placement["conversationCacheMiB"].as_f64(), Some(0.0));
    assert_eq!(placement["conversationCacheEnabled"], json!(false));
    assert!(!placement.to_string().contains("private prompt"));
}
#[tauri::command]
async fn local_model_activity(server_root: String, include_token_rate: Option<bool>) -> Option<Value> {
    static CLIENT: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();
    let network = network_control::read(&server_root).ok()??;
    let client = CLIENT.get_or_init(|| reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_millis(700))
        .build().ok()).as_ref()?;
    let endpoint = format!("http://127.0.0.1:{}/nms/model-activity", network.internal_port);
    let mut request = client.get(endpoint);
    if include_token_rate == Some(true) { request = request.header("X-NMS-Activity-Rates", "1"); }
    let activity: Value = request.send().await.ok()?.error_for_status().ok()?.json().await.ok()?;
    let working = activity.get("working")?.as_bool()?;
    let rates: Vec<_> = activity["rates"].as_array().into_iter().flatten().take(5).filter_map(|entry| {
        let slot = entry["gpuSlot"].as_u64().filter(|slot| *slot > 0 && *slot <= u32::MAX.into())?;
        let rate = entry["tokensPerSecond"].as_f64().filter(|rate| rate.is_finite() && *rate >= 0.0);
        let prompt_rate = entry["promptTokensPerSecond"].as_f64().filter(|rate| rate.is_finite() && *rate >= 0.0);
        let last_prompt = entry["lastPromptTokensPerSecond"].as_f64().filter(|rate| rate.is_finite() && *rate >= 0.0);
        let phase = entry["phase"].as_str().filter(|phase| matches!(*phase,"prefill"|"decode"));
        let usage = entry["inputTokens"].as_u64().zip(entry["outputTokens"].as_u64());
        if rate.is_none() && prompt_rate.is_none() && usage.is_none() && phase.is_none() { return None; }
        let mut sample = json!({"gpuSlot":slot});
        if let Some(at) = entry["sampledAt"].as_u64() { sample["sampledAt"] = json!(at); }
        if let Some(phase) = phase { sample["phase"] = json!(phase); }
        if let Some(rate) = rate { sample["tokensPerSecond"] = json!(rate); }
        if let Some(rate) = prompt_rate { sample["promptTokensPerSecond"] = json!(rate); }
        if let Some(rate) = last_prompt { sample["lastPromptTokensPerSecond"] = json!(rate); }
        if let Some((input,output)) = usage {
            sample["inputTokens"] = json!(input);
            sample["outputTokens"] = json!(output);
        }
        Some(sample)
    }).collect();
    let mut result = json!({"working":working,"rates":rates});
    if let Some(phase @ ("loading"|"unloading")) = activity["phase"].as_str() {
        result["phase"] = json!(phase);
    }
    Some(result)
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

fn configured_projector_present(root: &Path, value: Option<&str>) -> Option<bool> {
    value.filter(|path| !path.trim().is_empty())
        .map(|path| root.join(path).is_file())
}

fn configured_profiles(root: &Path, state: &str) -> Result<Vec<Value>, String> {
    let path = root.join("config/models.ini");
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err("Profilkonfiguration ist nicht lesbar.".into()),
    };
    let mut profiles = Vec::new();
    let gpu = gpu_runtime::read(root)?;
    let active_slots = gpu.active_slots();
    for (name, section) in removal::sections(&text)? {
        let Some(id) = name.filter(|id| id != "*") else { continue };
        let Some(path) = removal::section_model(&section)? else { continue };
        let option = |key| section.lines().filter_map(|line| line.split_once('='))
            .find_map(|(name, value)| name.trim().eq_ignore_ascii_case(key).then_some(value.trim()));
        let size = fs::metadata(&path).ok().filter(|stat| stat.is_file()).map(|stat| stat.len());
        let missing = fs::symlink_metadata(&path).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
        let assigned = option("# nms-gpu-slot").and_then(|value|value.parse::<u32>().ok());
        let strata = option("# nms-strata").and_then(|value|serde_json::from_str::<Value>(value).ok())
            .filter(Value::is_object);
        let file_issues = model_package_recipe::profile_file_issues(
            root, &path, option("mmproj"), option("shard").or_else(|| option("ple")),
            option("spec-draft-model"),
            strata.as_ref().and_then(|value| value["runConfig"].as_str()),
        );
        profiles.push(json!({
            "id": id, "path": path, "state": state, "size": size, "fileMissing": missing,
            "modelFileIssues": file_issues,
            "displayName": option("# nms-display-name"),
            "runtime": if strata.is_some() { "strata" } else { "llama" },
            "reasoningDefault": option("# nms-reasoning-default").and_then(|value|serde_json::from_str::<Value>(value).ok()),
            "configuredContext": if let Some(strata) = strata { strata.get("context").and_then(Value::as_u64) }
                else { option("ctx-size").and_then(|value| value.parse::<u64>().ok()) },
            "gpuSlot": assigned,
            "gpuAssignmentMissing": gpu.mode()==gpu_runtime::Mode::Separate && assigned.is_some_and(|slot|!active_slots.contains(&slot)),
            "configuredProjector": option("mmproj"),
            "configuredProjectorPresent": configured_projector_present(root, option("mmproj")),
            "loadedContext": null, "modelContext": null, "meta": null,
        }));
    }
    Ok(profiles)
}

fn confirmed_profile_capabilities(model: &Value) -> Value {
    let mut capabilities=model.get("capabilities").and_then(Value::as_object).cloned().unwrap_or_default();
    if model["nmsReasoningSource"].as_str()!=Some("runtime_probe") {
        capabilities.remove("reasoning");
    }
    for (direction,modality,key) in [
        ("input","image","vision"), ("input","audio","audioInput"), ("output","audio","audioOutput"),
    ] {
        if model["modalities"][direction].as_array().is_some_and(|values|values.iter().any(|value|value==modality)) {
            capabilities.insert(key.into(),json!(true));
        }
    }
    Value::Object(capabilities)
}

async fn local_profile_snapshot(root: &Path, state: &str) -> Result<Vec<Value>, String> {
    let mut profiles = configured_profiles(root,state)?;
    let script = root.join("profile-metadata.cjs");
    if profiles.is_empty() || !script.is_file() { return Ok(profiles); }
    let node = network_control::node_path(&root.to_string_lossy());
    let preset = root.join("config/models.ini");
    let capabilities = tauri::async_runtime::spawn_blocking(move || {
        let output = background_command(&node.to_string_lossy())
            .arg(script).arg("--local-catalogue").arg(preset).stdin(Stdio::null()).output().ok()?;
        if !output.status.success() { return None; }
        serde_json::from_slice::<Value>(&output.stdout).ok()
    }).await.ok().flatten();
    if let Some(capabilities) = capabilities {
        for profile in &mut profiles {
            if let Some(entries) = profile["id"].as_str().and_then(|id|capabilities.get(id.to_lowercase())) {
                let mut entries=entries.as_object().cloned().unwrap_or_default();
                if entries.remove("reasoningSource").and_then(|value|value.as_str().map(str::to_owned)).as_deref()!=Some("runtime_probe") {
                    entries.remove("reasoning");
                }
                entries.remove("reasoningHint");
                entries.remove("reasoningSupport");
                profile["confirmedCapabilities"] = Value::Object(entries);
            }
        }
    }
    Ok(profiles)
}

#[tauri::command]
async fn server_snapshot(server_root: String) -> Result<Value, String> {
    let root = Path::new(&server_root);
    if !root.join("launcher.ps1").is_file() { return Err("Im angegebenen Serververzeichnis wurde kein Starter gefunden.".into()); }
    let access = fs::read_to_string(root.join("config/server-access.json")).ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|x| x.get("apiKeyEnabled").and_then(Value::as_bool));
    let ownership=ownership::check(server_root.clone()).await?;
    if !ownership.router||ownership.conflict.is_some(){return Ok(json!({"http":false,"https":false,"routerAvailable":false,"runtimeMissing":gpu_runtime::runtime_missing(root)?,"apiKeyEnabled":access,"apiAvailable":false,"keyExists":root.join("security/api-key.txt").is_file(),"info":null,"profiles":local_profile_snapshot(root, if ownership.router {"unknown"} else {"unloaded"}).await?,"portConflict":ownership.conflict}))}
    let auth = key(&server_root);
    let c = client()?;
    let net=network_control::read(&server_root)?;
    let control_port=net.as_ref().map(|n|n.internal_port).unwrap_or(11111);
    let control=format!("http://127.0.0.1:{control_port}");
    let router_health=get_json(&c,&format!("{control}/health"),&auth).await.is_ok();
    let external=net.as_ref().and_then(|n| if n.local_enabled {Some(("127.0.0.1".to_owned(),n.http_port,n.https_port))} else if n.lan_enabled {Some((n.lan_address.clone(),n.http_port,n.https_port))} else {None}).or_else(||if net.is_none(){Some(("127.0.0.1".to_owned(),11111,11112))}else{None});
    let health=if net.is_none()||ownership.gateway {if let Some((host,port,_))=&external {get_json(&c,&format!("http://{host}:{port}/health"),&auth).await.is_ok()}else{false}}else{false};
    let profile_token=fs::read_to_string(root.join("security/local-profile-control.token")).ok()
        .map(|value|value.trim().to_owned())
        .filter(|value|value.len()==64 && value.bytes().all(|byte|byte.is_ascii_hexdigit()));
    let has_gateway=ownership.gateway||gpu_runtime::read(root)?.managed();
    let mut models=None;
    if has_gateway && profile_token.is_some()
        && let Some(local)=local_catalogue_client() {
        models=get_json(local,&format!("{control}/nms/local/model-catalogue"),&profile_token).await.ok();
    }
    if models.is_none() {
        // A running gateway from before the app update can still serve the old catalogue.
        models=get_json(&c,&format!("{control}/v1/models"),&auth).await.ok();
    }
    let info = if has_gateway {
        get_json(&c,&format!("{control}/v1/server"),&auth).await.ok()
    } else { None };
    let mut profiles = Vec::new();
    if let Some(items) = models.as_ref().and_then(|x| x.get("data")).and_then(Value::as_array) {
        let configured = configured_profiles(root, "unknown").unwrap_or_default();
        for m in items {
            let args = m.pointer("/status/args").and_then(Value::as_array);
            let get_arg = |name: &str| -> Option<String> {
                let a = args?;
                a.windows(2).find(|w| w[0].as_str()==Some(name)).and_then(|w| w[1].as_str()).map(str::to_owned)
            };
            let model_path = get_arg("--model");
            let embedded_template = !args.is_some_and(|args| args.iter().any(|arg| {
                arg.as_str().is_some_and(|arg| matches!(arg.split('=').next(), Some("--chat-template" | "--chat-template-file" | "--no-jinja")))
            }));
            let bytes = model_path.as_ref().and_then(|p| fs::metadata(p).ok()).map(|m|m.len());
            let file_missing = bytes.is_none() && model_path.as_ref().is_some_and(|path|
                fs::symlink_metadata(path).is_err_and(|error| error.kind()==std::io::ErrorKind::NotFound));
            let id = m.get("id").and_then(Value::as_str).unwrap_or("");
            let state = m.pointer("/status/value").and_then(Value::as_str).unwrap_or("unknown");
            let is_strata = m["nmsRuntime"] == "strata";
            let file_issues = configured.iter().find(|profile| {
                profile["id"].as_str().is_some_and(|candidate| candidate.eq_ignore_ascii_case(id))
                    && profile["runtime"] == if is_strata { "strata" } else { "llama" }
                    && profile["path"].as_str().zip(model_path.as_deref()).is_some_and(|(local, live)| {
                        local.replace('\\', "/").eq_ignore_ascii_case(&live.replace('\\', "/"))
                    })
            }).and_then(|profile| profile.get("modelFileIssues")).cloned().unwrap_or_else(|| {
                if is_strata {
                    return json!([]);
                }
                json!(model_path.as_deref().map(|path| model_package_recipe::profile_file_issues(
                    root, path, get_arg("--mmproj").as_deref(),
                    get_arg("--shard").or_else(|| get_arg("--ple")).as_deref(),
                    get_arg("--spec-draft-model").as_deref(), None,
                )).unwrap_or_default())
            });
            let mut strata_placement = m.get("nmsStrataPlacement").cloned().filter(Value::is_object);
            let mut model_usage = m.get("nmsUsage").cloned().filter(Value::is_object);
            // An older running gateway still exposes Strata metrics on the authenticated model route.
            let needs_strata_metrics = is_strata && !id.is_empty() && (model_usage.is_none() || strata_placement.as_ref().is_none_or(|placement|
                placement["expertCacheMiB"].is_null()
                || placement["conversationCacheMiB"].is_null() && placement["conversationCacheEnabled"].is_null()));
            let mut loaded_memory = if state=="loaded" { m.get("nmsLoadedMemory").cloned().filter(Value::is_object) } else { None };
            if let Some(memory) = loaded_memory.as_mut()
                && memory["mapped"] == true
                && let Some(solid_state) = model_path.as_deref().and_then(|path| storage::is_solid_state(Path::new(path))) {
                memory["solidState"] = json!(solid_state);
            }
            let props = if matches!(state,"loaded"|"sleeping") {
                let mut url = reqwest::Url::parse(&format!("{control}/props")).map_err(|e|e.to_string())?;
                url.query_pairs_mut().append_pair("model", id).append_pair("autoload", "false");
                get_json(&c,url.as_str(),&auth).await.ok()
            } else { None };
            let context=props.as_ref().and_then(|p|p.pointer("/default_generation_settings/n_ctx").cloned());
            let reported = props.as_ref().map(reported_capabilities);
            let slot_busy=if state=="sleeping" {Some(false)} else if state=="loaded" {
                let metrics=if ownership.metrics || needs_strata_metrics {
                    let mut url=reqwest::Url::parse(&format!("{control}/metrics")).map_err(|e|e.to_string())?;
                    url.query_pairs_mut().append_pair("model",id).append_pair("autoload","false");
                    let mut request=c.get(url);if let Some(token)=&auth{request=request.bearer_auth(token)}
                    if is_strata { request=request.timeout(Duration::from_millis(1000)); }
                    match request.send().await {
                        Ok(response) if response.status().is_success() && is_strata => response.json::<Value>().await.ok()
                            .and_then(|body| merge_strata_metrics(&mut strata_placement, &mut model_usage, &body, id)),
                        Ok(response) if response.status().is_success() => response.text().await.ok().and_then(|body|model_metrics::busy(&body)),
                        _ => None,
                    }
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
            profiles.push(json!({"id": id, "state":state,"path":model_path,"size":bytes,"fileMissing":file_missing,"modelFileIssues":file_issues,"gpuSlot":m.get("nmsGpuSlot"),
               "gpuAssignmentMissing":m["nmsGpuAssignmentMissing"].as_bool().unwrap_or(false),
               "displayName":m.get("displayName"),"quantization":m.get("quantization"),
              "configuredContext":if is_strata {
                  m.pointer("/limits/configuredContextTokens").and_then(Value::as_u64)
              } else {get_arg("--ctx-size").and_then(|n|n.parse::<u64>().ok())},"gpuLayers":get_arg("--n-gpu-layers"),"configuredTemperature":get_arg("--temp").or_else(||get_arg("--temperature")),"configuredMaxTokens":get_arg("--n-predict").or_else(||get_arg("--predict")),"configuredReasoning":get_arg("--reasoning"),"configuredFlash":get_arg("--flash-attn"),"configuredProjector":get_arg("--mmproj"),
              "configuredProjectorPresent": configured_projector_present(root, get_arg("--mmproj").as_deref()),
              "configuredOptions": {
                "topP": get_arg("--top-p"), "topK": get_arg("--top-k"), "minP": get_arg("--min-p"),
                "repeatPenalty": get_arg("--repeat-penalty"), "seed": get_arg("--seed"),
                "cacheTypeK": get_arg("--cache-type-k"), "cacheTypeV": get_arg("--cache-type-v"),
                "promptCacheMib": get_arg("--cache-ram"),
                "fitTargetMib": get_arg("--fit-target"), "loadMode": get_arg("--load-mode")
              },
               "runtime":m.get("nmsRuntime"),"loadedContext":context,"modelContext":m.get("context_length"),"meta":m.get("meta"),"reported":reported,
               "confirmedCapabilities":confirmed_profile_capabilities(m),"reasoningDefault":m.pointer("/generationDefaults/reasoning"),
               "embeddedTemplate":embedded_template,"slotBusy":slot_busy,"loadedMemory":loaded_memory,
               "strataPlacement":strata_placement,
               "modelUsage":model_usage,
               "strataControlPid":m["nmsStrataControlPid"].as_u64().filter(|pid| *pid>0 && *pid<=u32::MAX.into()),
               "promptCacheOnDisk":m["nmsPromptCacheEnabled"].as_bool()}));
        }
    } else {
        profiles = local_profile_snapshot(root, "unknown").await?;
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
    Ok(json!({"http":health,"https":https,"routerAvailable":router_health,"apiKeyEnabled":access,"apiAvailable":models.as_ref().and_then(|value| value.get("data")).is_some_and(Value::is_array),"keyExists":root.join("security/api-key.txt").is_file(),"info":info,"profiles":profiles,"gatewayStartedAt":ownership.gateway_started_at}))
}
#[tauri::command]
async fn server_action(server_root: String, action: String) -> Result<String, String> {
    let _guard=OperationGuard::acquire()?;
    if !matches!(action.as_str(),"start"|"stop"|"restart") { return Err("Ungültige Aktion".into()); }
    let identity=ownership::check(server_root.clone()).await?;if let Some(conflict)=identity.conflict{return Err(conflict)}
    if action=="restart" {
        if identity.router || identity.gateway { run_server_phase(&server_root,"stop").await?; }
        run_server_phase(&server_root,"start").await?;
        return Ok("Server wurde neu gestartet.".into());
    }
    run_server_phase(&server_root,if action=="start" {"start"} else {"stop"}).await?;
    Ok(if action=="start" {"Server und Modell-API sind erreichbar."} else {"Server wurde beendet."}.into())
}

async fn run_server_phase(server_root: &str, action: &'static str) -> Result<(), String> {
    let root=server_root.to_owned();
    tauri::async_runtime::spawn_blocking(move || launcher(&root,action)).await.map_err(|e|e.to_string())??;
    for _ in 0..15 {
        let s=server_snapshot(server_root.to_owned()).await?;
        if action=="start" && s["routerAvailable"]==true && s["apiAvailable"]==true && (network_control::read(server_root)?.as_ref().is_some_and(|n|!n.local_enabled && !n.lan_enabled) || (s["http"]==true && s["https"]==true)) {return Ok(());}
        if action=="stop" && s["routerAvailable"]==false && s["http"]==false && s["https"]==false {return Ok(());}
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Err(if action=="start" {"Starter beendet, aber HTTP, HTTPS oder Modell-API sind nicht vollständig erreichbar. Bitte Serverlogs und Zugang prüfen."} else {"Der Starter wurde ausgeführt, aber mindestens ein Endpunkt antwortet noch. Bitte Portbelegung prüfen."}.into())
}

fn profile_action_request(client:&reqwest::Client,base:&str,model:&str,action:&str,managed:bool)->Result<reqwest::RequestBuilder,String> {
    if !managed {
        return Ok(client.post(format!("{base}/models/{action}")).json(&json!({"model":model})));
    }
    let mut url=reqwest::Url::parse(base).map_err(|_|"Ungültige Serveradresse.")?;
    url.path_segments_mut().map_err(|_|"Ungültige Serveradresse.")?.pop_if_empty().extend(["v1","profiles",model,action]);
    Ok(client.post(url))
}
fn memory_admission_message(error: &Value) -> Option<&str> {
    if error.pointer("/error/type")?.as_str()? != "memory_admission" { return None; }
    error.pointer("/error/message")?.as_str().filter(|message| !message.is_empty())
}

#[tauri::command]
async fn model_action(server_root: String, model: String, action: String, verify_reasoning: Option<bool>) -> Result<String, String> {
    let _guard=OperationGuard::acquire()?;
    if action != "load" && action != "unload" {return Err("Ungültige Aktion".into());}
    ownership::require_router(&server_root).await?;
    if action == "load" && let Ok(configured) = configured_profiles(Path::new(&server_root), "unknown")
        && let Some(profile) = configured.iter().find(|profile| {
            profile["id"].as_str().is_some_and(|id| id.eq_ignore_ascii_case(&model))
        })
    {
        let missing: Vec<_> = profile["modelFileIssues"].as_array().into_iter().flatten()
            .filter(|issue| issue["blocking"] == true).filter_map(|issue| issue["path"].as_str()).collect();
        if !missing.is_empty() {
            return Err(format!("Fehlende oder ungültige Paketdateien: {}", missing.join(" · ")));
        }
    }
    let timeout = if action == "load" && profiles::uses_strata(&server_root, &model) { 360 } else { 120 };
    let c=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(timeout)).build().map_err(|e|e.to_string())?;let token=key(&server_root);
    let port=network_control::read(&server_root)?.as_ref().map(|n|n.internal_port).unwrap_or(11111);let base=format!("http://127.0.0.1:{port}");
    let gpus=gpu_runtime::read(Path::new(&server_root))?;
    if action=="load" && !gpus.managed() {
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
          let mut unload=profile_action_request(&c,&base,current_id,"unload",gpus.managed())?;if let Some(k)=&token{unload=unload.bearer_auth(k)}
          let response=unload.send().await.map_err(|e|e.to_string())?;if !response.status().is_success(){return Err(format!("Aktuelles Profil konnte nicht entladen werden (HTTP {}).",response.status()))}
          tokio::time::sleep(Duration::from_millis(300)).await;continue;
        }
        ready=true;break;
      }
      if !ready{return Err("Der vorherige Modellwechsel ist noch nicht abgeschlossen. Bitte erneut versuchen.".into());}
    }
    if action=="load" { network_control::check_model_memory(&server_root, &model).await?; }
    let mut request=profile_action_request(&c,&base,&model,&action,gpus.managed())?;if let Some(k)=token{request=request.bearer_auth(k)}
    if verify_reasoning == Some(true) {
        if action != "load" || !gpus.managed() { return Err("Die Reasoning-Prüfung benötigt den verwalteten Modellserver.".into()); }
        request=request.json(&json!({"verifyReasoning":true}));
    }
    let result=request.send().await.map_err(|e|e.to_string())?;
    if !result.status().is_success(){
      let status=result.status();
      let error=result.json::<Value>().await.unwrap_or(Value::Null);
      let message=error.pointer("/error/message").and_then(Value::as_str).unwrap_or_default();
      if let Some(message)=memory_admission_message(&error){return Err(message.into())}
      if message.contains("model limit reached"){return Err("Ein Modell lädt noch oder ist belegt. Bitte warten und erneut versuchen.".into())}
      return Err(format!("Server meldet HTTP {status}"));
    }
    if verify_reasoning == Some(true) {
        let response = result.json::<Value>().await.map_err(|e|e.to_string())?;
        if response.pointer("/reasoningVerification/verified") == Some(&Value::Bool(true)) {
            return Ok("Reasoning geprüft".into());
        }
        if response.pointer("/reasoningVerification/verified") == Some(&Value::Bool(false)) {
            return Ok("Reasoning konnte für dieses Profil nicht bestätigt werden.".into());
        }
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
fn copy_to_clipboard(bytes: &[u8]) -> Result<(), String> {
    let mut child = background_command("clip.exe").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null())
        .spawn().map_err(|_| "Zwischenablage nicht verfügbar.".to_owned())?;
    child.stdin.take().ok_or("Zwischenablage nicht verfügbar.")?.write_all(bytes)
        .map_err(|_| "Kopieren fehlgeschlagen.")?;
    if !child.wait().map_err(|_| "Kopieren fehlgeschlagen.")?.success() {
        return Err("Kopieren fehlgeschlagen.".into());
    }
    Ok(())
}

#[tauri::command]
async fn copy_request_id(request_id: String) -> Result<(), String> {
    if !is_diagnostic_uuid(&request_id) { return Err("Ungültige Anfrage-ID.".into()); }
    tauri::async_runtime::spawn_blocking(move || copy_to_clipboard(request_id.as_bytes()))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn access_action(server_root: String, action: String) -> Result<String,String> {
    let _guard=OperationGuard::acquire()?;
    tauri::async_runtime::spawn_blocking(move || match action.as_str() {
        "enable"=>apply_mode(&server_root,true), "disable"=>apply_mode(&server_root,false),
        "generate"=>update_secret(&server_root,false), "rotate"=>update_secret(&server_root,true),
        "copy"=>{
            let secret=fs::read(key_path(&server_root)).map_err(|_|"Es ist kein lesbarer API-Schlüssel vorhanden.".to_owned())?;
            copy_to_clipboard(&secret)?;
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
        for slot in gpu.active_slots() {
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
fn is_diagnostic_uuid(value: &str) -> bool {
    value.len() == 36 && value.bytes().enumerate().all(|(index, ch)| {
        if matches!(index, 8 | 13 | 18 | 23) { ch == b'-' } else { ch.is_ascii_hexdigit() }
    })
}

fn diagnostic_uuid(value: &Value) -> Option<&str> {
    value.as_str().filter(|value| is_diagnostic_uuid(value))
}

fn diagnostic_time(value: &Value) -> Option<&str> {
    let value = value.as_str()?;
    (value.len() == 24 && value.ends_with('Z')
        && time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339).is_ok())
        .then_some(value)
}

fn diagnostic_status(value: &Value) -> Option<u64> {
    value.as_u64().filter(|status| (100..=599).contains(status))
}

fn diagnostic_error_code(value: &Value) -> Option<&str> {
    let code = value.as_str()?;
    // The gateway classifies upstream errors before it writes diagnostics.
    (code.len() <= 64 && code.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && code.bytes().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'_'))
        .then_some(code)
}

fn api_activity_entry(line: &str) -> Option<Value> {
    api_activity_value(&serde_json::from_str(line.strip_prefix("NMS_API ")?).ok()?)
}

fn api_activity_value(value: &Value) -> Option<Value> {
        let (Some(timestamp), Some(endpoint), Some(state), Some(protocol), Some(duration)) = (
            diagnostic_time(&value["time"]), value["endpoint"].as_str(), value["state"].as_str(),
            value["protocol"].as_str(), value["durationMs"].as_u64(),
        ) else { return None };
        let status = diagnostic_status(&value["status"]);
        if !matches!(endpoint,
            "/v1/chat/completions" | "/chat/completions" | "/v1/completions" | "/completions" |
            "/v1/responses" | "/responses" | "/nms/models/token-preflight" | "/apply-template" | "/tokenize" |
            "/v1/chat/completions/input_tokens" | "/chat/completions/input_tokens" |
            "/v1/responses/input_tokens" | "/responses/input_tokens" | "/v1/messages/count_tokens" |
            "/completion" | "/v1/embeddings" | "/embeddings" | "/v1/rerank" | "/rerank" |
            "/reranking" | "/models/load" | "/models/unload" | "/" | "/other" | "/health" |
            "/server-info.json" | "/v1/models" | "/models" | "/props" | "/slots" | "/metrics" | "/nms/profiles/context" |
            "/nms/profiles/manage" | "/nms/profiles/duplicate" | "/nms/models/preflight" | "/nms/models/load-status" | "/nms/cache")
            || !matches!(state, "started" | "finished" | "aborted")
            || !matches!(protocol, "HTTP" | "HTTPS")
            || (status.is_none() && state == "finished") { return None; }
        let model = value["model"].as_str().filter(|model| !model.is_empty() && model.len() <= 160
            && model.bytes().all(|ch| ch.is_ascii_alphanumeric() || b"._/-".contains(&ch)));
        let roles: Vec<&str> = value["roles"].as_array().into_iter().flatten().take(48)
            .filter_map(Value::as_str)
            .filter(|role| matches!(*role, "system" | "developer" | "user" | "assistant" | "tool" | "function" | "other"))
            .collect();
        let backend_build = value["backendBuild"].as_str().filter(|build| {
            build.len() <= 26 && build.bytes().any(|ch| ch.is_ascii_digit())
                && build.bytes().all(|ch| ch.is_ascii_hexdigit() || b"() ".contains(&ch))
        });
        let route = value["route"].as_str().filter(|route| matches!(*route,
            "/v1/server" | "/v1/cache" | "/v1/models/{id}" | "/v1/profiles/{id}" |
            "/v1/profiles/{id}/context" | "/v1/profiles/{id}/duplicate" | "/v1/profiles/{id}/load" |
            "/v1/profiles/{id}/unload" | "/v1/profiles/{id}/load-status" | "/v1/profiles/{id}/token-preflight" |
            "/v1/profiles/{id}/load-preflight" | "/v1/profiles/{id}/cache"));
        Some(json!({
            "time":timestamp, "endpoint":endpoint, "state":state, "protocol":protocol,
            "route":route,
            "method":value["method"].as_str().filter(|method|
                matches!(*method, "GET" | "HEAD" | "POST" | "OPTIONS" | "PUT" | "PATCH" | "DELETE" | "OTHER")),
            "status":status, "durationMs":duration, "model":model,
            "inputTokens":value["inputTokens"].as_u64(), "outputTokens":value["outputTokens"].as_u64(),
            "cachedInputTokens":value["cachedInputTokens"].as_u64(),
            "promptTokensPerSecond":value["promptTokensPerSecond"].as_f64().filter(|n| n.is_finite() && *n > 0.0),
            "tokensPerSecond":value["tokensPerSecond"].as_f64().filter(|n| n.is_finite() && *n > 0.0),
            "gpuSlot":value["gpuSlot"].as_u64().filter(|slot| *slot>0&&*slot<=u32::MAX.into()),
            "gpuDevice":value["gpuDevice"].as_str().filter(|device| crate::gpu_runtime::device_id_is_valid(device)),
            "requestId":diagnostic_uuid(&value["requestId"]),
            "correlationId":diagnostic_uuid(&value["correlationId"]),
            "startedAt":diagnostic_time(&value["startedAt"]),
            "upstreamStatus":diagnostic_status(&value["upstreamStatus"]),
            "workerWaitMs":value["workerWaitMs"].as_u64(),
            "modelLoadMs":value["modelLoadMs"].as_u64(),
            "upstreamHeadersAtMs":value["upstreamHeadersAtMs"].as_u64(),
            "firstSseAtMs":value["firstSseAtMs"].as_u64(),
            "errorOrigin":value["errorOrigin"].as_str().filter(|origin| matches!(*origin, "gateway" | "upstream")),
            "errorCode":diagnostic_error_code(&value["errorCode"]),
            "backendBuild":backend_build,
            "requestedReasoning":value["requestedReasoning"].as_str().filter(|mode|
                matches!(*mode, "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "auto")),
            "responseFormat":value["responseFormat"].as_str().filter(|format|
                matches!(*format, "text" | "json_object" | "json_schema")),
            "streaming":value["streaming"].as_bool(), "streamDone":value["streamDone"].as_bool(),
            "streamOutcome":value["streamOutcome"].as_str().filter(|outcome|
                matches!(*outcome, "completed" | "incomplete" | "failed" | "aborted")),
            "finishReason":value["finishReason"].as_str().filter(|reason|
                matches!(*reason, "stop" | "length" | "tool_calls" | "function_call" | "content_filter")),
            "messageCount":value["messageCount"].as_u64(), "roles":roles,
            "toolCalls":value["toolCalls"].as_u64(), "toolResults":value["toolResults"].as_u64(),
            "unmatchedToolResults":value["unmatchedToolResults"].as_u64(),
        }))
}

fn find_api_activity(path: &Path, request_id: &str) -> std::io::Result<Vec<Value>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => return Err(error),
    };
    let mut reader = BufReader::new(file);
    let mut raw = Vec::new();
    let mut result = Vec::new();
    while reader.read_until(b'\n', &mut raw)? != 0 {
        if let Ok(line) = std::str::from_utf8(&raw) {
            // Generated request IDs use lowercase hex. Parse only candidate lines.
            if line.contains(request_id) {
                if let Some(entry) = api_activity_entry(line) {
                    if diagnostic_uuid(&entry["requestId"]).is_some_and(|id| id.eq_ignore_ascii_case(request_id)) {
                        if entry["state"] != "started" { return Ok(vec![entry]); }
                        result = vec![entry];
                    }
                }
            }
        }
        raw.clear();
    }
    Ok(result)
}

fn activity_archive(logs: &Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    let archive = match fs::read_dir(logs.join("archive")) {
        Ok(archive) => archive,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => return Err(error),
    };
    let mut directories = archive.filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    directories.sort_unstable_by(|a, b| b.cmp(a));
    Ok(directories)
}

const RECENT_REQUESTS: usize = 50;
const ACTIVITY_LOG_CHUNK: usize = 32 * 1024;

fn recent_api_entry(raw: &[u8]) -> Option<Value> {
    let raw = raw.strip_prefix(b"NMS_API ")?;
    let value = serde_json::from_slice::<Value>(raw).ok()?;
    // Routine reads are available by request ID and stay out of the default list.
    if matches!(value["method"].as_str(), None | Some("POST" | "PUT" | "PATCH" | "DELETE"))
        || diagnostic_status(&value["status"]).is_some_and(|status| status >= 400)
        || diagnostic_error_code(&value["errorCode"]).is_some() || value["state"] == "aborted"
    {
        return api_activity_value(&value);
    }
    None
}

fn recent_api_file(file: &mut fs::File, length: u64, newest_first: &mut Vec<Value>) -> std::io::Result<u64> {
    let mut position = length;
    let mut complete_length = None;
    let mut carry = Vec::new();
    while position > 0 && newest_first.len() < RECENT_REQUESTS {
        let length = position.min(ACTIVITY_LOG_CHUNK as u64) as usize;
        position -= length as u64;
        let mut bytes = vec![0; length];
        file.seek(SeekFrom::Start(position))?;
        file.read_exact(&mut bytes)?;
        bytes.extend_from_slice(&carry);
        // The text following the final newline may still be written by the gateway.
        if complete_length.is_none() {
            if let Some(newline) = bytes.iter().rposition(|&byte| byte == b'\n') {
                complete_length = Some(position + newline as u64 + 1);
                bytes.truncate(newline + 1);
            } else {
                carry.clear();
                continue;
            }
        }
        let first = if position == 0 { 0 } else {
            bytes.iter().position(|&byte| byte == b'\n').map_or(bytes.len(), |index| index + 1)
        };
        newest_first.extend(bytes[first..].rsplit(|&byte| byte == b'\n')
            .filter_map(recent_api_entry).take(RECENT_REQUESTS - newest_first.len()));
        bytes.truncate(first.min(ACTIVITY_LOG_CHUNK));
        carry = bytes;
    }
    Ok(complete_length.unwrap_or(0))
}

#[derive(PartialEq, Eq)]
struct ActivityLogState {
    len: u64,
    created: Option<std::time::SystemTime>,
    modified: Option<std::time::SystemTime>,
}

struct RecentApiActivity {
    root: std::path::PathBuf,
    current: Option<ActivityLogState>,
    archive_modified: Option<std::time::SystemTime>,
    offset: u64,
    entries: Vec<Value>,
}

fn read_recent_api_activity(logs: &Path, current: &Path) -> std::io::Result<Vec<Value>> {
    static CACHE: std::sync::Mutex<Option<RecentApiActivity>> = std::sync::Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut file = match fs::File::open(current) {
        Ok(file) => Some(file),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let state = file.as_ref().map(|file| file.metadata().map(|meta| ActivityLogState {
        len: meta.len(), created: meta.created().ok(), modified: meta.modified().ok(),
    })).transpose()?;
    let archive_modified = fs::metadata(logs.join("archive")).and_then(|meta| meta.modified()).ok();
    if let Some(cached) = cache.as_mut().filter(|cached|
        cached.root == logs && cached.archive_modified == archive_modified)
    {
        if cached.current == state { return Ok(cached.entries.clone()); }
        if let (Some(file), Some(before), Some(now)) = (file.as_mut(), cached.current.as_ref(), state.as_ref()) {
            if before.created == now.created && now.len > before.len
                && now.len - cached.offset <= (4 * ACTIVITY_LOG_CHUNK) as u64
            {
                file.seek(SeekFrom::Start(cached.offset))?;
                let mut bytes = Vec::new();
                file.take(now.len - cached.offset).read_to_end(&mut bytes)?;
                if let Some(last) = bytes.iter().rposition(|&byte| byte == b'\n') {
                    cached.offset += last as u64 + 1;
                    cached.entries.extend(bytes[..last].split(|&byte| byte == b'\n').filter_map(recent_api_entry));
                    let excess = cached.entries.len().saturating_sub(RECENT_REQUESTS);
                    cached.entries.drain(..excess);
                }
                cached.current = state;
                return Ok(cached.entries.clone());
            }
        }
    }
    let mut entries = Vec::new();
    let offset = match (file.as_mut(), state.as_ref()) {
        (Some(file), Some(state)) => recent_api_file(file, state.len, &mut entries)?,
        _ => 0,
    };
    if entries.len() < RECENT_REQUESTS {
        for directory in activity_archive(logs)? {
            let mut file = match fs::File::open(directory.join("https-out.log")) {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let len = file.metadata()?.len();
            recent_api_file(&mut file, len, &mut entries)?;
            if entries.len() == RECENT_REQUESTS { break; }
        }
    }
    entries.reverse();
    *cache = Some(RecentApiActivity { root: logs.into(), current: state, archive_modified, offset, entries: entries.clone() });
    Ok(entries)
}

fn read_api_activity(server_root: &Path, request_id: Option<&str>) -> std::io::Result<Vec<Value>> {
    let logs = server_root.join("logs");
    let current = logs.join("https-out.log");
    if let Some(request_id) = request_id {
        let request_id = request_id.to_ascii_lowercase();
        let current_entries = find_api_activity(&current, &request_id)?;
        if !current_entries.is_empty() { return Ok(current_entries); }
        for directory in activity_archive(&logs)? {
            let entries = find_api_activity(&directory.join("https-out.log"), &request_id)?;
            if !entries.is_empty() { return Ok(entries); }
        }
        return Ok(vec![]);
    }

    read_recent_api_activity(&logs, &current)
}

#[tauri::command]
async fn api_activity(server_root: String, request_id: Option<String>) -> Result<Vec<Value>, String> {
    if request_id.as_deref().is_some_and(|id| !is_diagnostic_uuid(id)) { return Ok(vec![]); }
    tauri::async_runtime::spawn_blocking(move ||
        read_api_activity(Path::new(&server_root), request_id.as_deref()).map_err(|e| e.to_string())
    ).await.map_err(|e| e.to_string())?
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
        let line=r#"NMS_API {"time":"2026-11-18T12:00:00.000Z","startedAt":"2026-11-18T11:59:58.500Z","endpoint":"/v1/chat/completions","state":"finished","protocol":"HTTPS","status":500,"upstreamStatus":500,"durationMs":1500,"requestId":"36cb15f4-4612-44e4-b1ed-0c1eaa9b814f","correlationId":"invalid-private-id","errorOrigin":"upstream","errorCode":"upstream_response_parse_error","roles":["assistant","private-prompt","tool"],"toolCalls":1,"toolResults":1,"content":"private-prompt","authorization":"secret"}"#;
        fs::write(root.join("logs/https-out.log"),format!("{line}\nNMS_API {{\"state\":\"bad\"}}\n")).unwrap();
        let events=super::read_api_activity(&root,None).unwrap();assert_eq!(events.len(),1);let text=events[0].to_string();assert!(!text.contains("private-prompt")&&!text.contains("secret"));assert_eq!(events[0]["durationMs"],1500);
        assert_eq!(events[0]["upstreamStatus"],500);
        assert_eq!(events[0]["errorCode"],"upstream_response_parse_error");
        assert_eq!(events[0]["roles"],serde_json::json!(["assistant","tool"]));
        assert!(events[0]["correlationId"].is_null());
        assert!(events[0]["requestId"].is_string());
        fs::remove_file(root.join("logs/https-out.log")).unwrap();fs::remove_dir(root.join("logs")).unwrap();fs::remove_dir(root).unwrap();
    }
    #[test]
    fn displays_only_allowlisted_route_templates() {
        for (route, visible) in [("/v1/profiles/{id}/load", true), ("/v1/profiles/private-id/load?token=value", false)] {
            let line = serde_json::json!({"time":"2026-12-07T04:30:00.000Z", "endpoint":"/models/load",
                "route":route, "state":"finished", "protocol":"HTTPS", "status":200, "durationMs":24});
            let event = super::api_activity_entry(&format!("NMS_API {line}")).unwrap();
            assert_eq!(event["route"].as_str(), visible.then_some(route));
        }
    }
    #[test]
    fn finds_current_and_archived_requests_by_id_with_their_own_stream_outcomes() {
        use std::{fs, io::Write, path::Path};
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target")
            .join(format!("activity-search-{}", getrandom::u64().unwrap()));
        let current = root.join("logs/https-out.log");
        let archive = root.join("logs/archive/20261201-115627-000-fixture");
        fs::create_dir_all(&archive).unwrap();
        let http_500 = "6a27beb1-57a6-48e4-b526-de63b4603d1a";
        let stream_failed = "8d295b9b-0f65-4150-88ef-27b47e7fa247";
        let ok = "34ed53bf-c0f3-4848-bdae-5258fafb5440";
        let related = "2e075590-758f-476a-bdd0-61a7ba6efc58";
        let correlation = "86cdec91-7f6d-4c7a-b291-94ebbe2a7923";
        let line = |id, status, code, outcome| format!("NMS_API {}\n", serde_json::json!({
            "time":"2026-12-01T10:56:24.393Z", "endpoint":"/v1/chat/completions",
            "method":"POST", "state":"finished", "protocol":"HTTPS", "status":status, "durationMs":349,
            "requestId":id, "correlationId":correlation, "errorCode":code, "streamOutcome":outcome,
            "private":"secret-content",
        }));
        let poll = format!("NMS_API {}\n", serde_json::json!({
            "time":"2026-12-01T10:57:24.393Z", "endpoint":"/health", "method":"GET",
            "state":"finished", "protocol":"HTTPS", "status":200, "durationMs":5,
        }));
        let profile_edit = format!("NMS_API {}\n", serde_json::json!({
            "time":"2026-12-01T10:57:25.010Z", "endpoint":"/nms/profiles/context", "method":"PATCH",
            "route":"/v1/profiles/{id}/context", "state":"finished", "protocol":"HTTPS", "status":200, "durationMs":24,
        }));
        fs::write(&current, format!("{}{}{}{}{}", line(ok,200,None,Some("completed")), poll.repeat(1000),
            line(related,200,None,Some("completed")), line(stream_failed,200,Some("upstream_response_parse_error"),Some("failed")), profile_edit)).unwrap();
        fs::write(archive.join("https-out.log"), line(http_500,500,Some("upstream_response_parse_error"),None)).unwrap();
        let latest = super::read_api_activity(&root,None).unwrap();
        assert_eq!(latest.len(),5);
        assert_eq!(latest[0]["requestId"],http_500);
        assert_eq!(latest[1]["requestId"],ok);
        assert_eq!(latest[4]["route"],"/v1/profiles/{id}/context");
        for (id,status,outcome) in [(ok,200,Some("completed")), (related,200,Some("completed")),
                                   (stream_failed,200,Some("failed")), (http_500,500,None)] {
            let entries = super::read_api_activity(&root,Some(&id.to_uppercase())).unwrap();
            assert_eq!(entries.len(),1);
            let entry = &entries[0];
            assert_eq!(entry["requestId"],id);
            assert_eq!(entry["correlationId"],correlation);
            assert_eq!(entry["status"],status);
            assert_eq!(entry["streamOutcome"].as_str(),outcome);
            assert!(entry.get("private").is_none());
        }
        let not_found = "0cbd90c0-954d-4c0e-b855-2d38b84616a8";
        let error = line(not_found,404,Some("route_not_found"),None);
        let mut writer = fs::OpenOptions::new().append(true).open(&current).unwrap();
        writer.write_all(error.trim_end().as_bytes()).unwrap();
        assert_eq!(super::read_api_activity(&root,None).unwrap(), latest);
        writer.write_all(b"\n").unwrap();
        drop(writer);
        let latest = super::read_api_activity(&root,None).unwrap();
        assert_eq!(latest.len(),6);
        assert_eq!(latest[5]["requestId"],not_found);
        assert_eq!(latest[5]["errorCode"],"route_not_found");
        assert!(super::diagnostic_error_code(&serde_json::json!("prompt text with private data")).is_none());
        assert!(super::diagnostic_error_code(&serde_json::json!("../private/path")).is_none());
        let next_archive = root.join("logs/archive/20261202-115627-000-fixture");
        fs::create_dir(&next_archive).unwrap();
        fs::rename(&current, next_archive.join("https-out.log")).unwrap();
        fs::write(&current, &poll).unwrap();
        assert_eq!(super::read_api_activity(&root,None).unwrap(),latest);
        fs::remove_dir_all(&next_archive).unwrap();
        assert!(super::read_api_activity(&root,Some("e1ddc2b9-7c51-4819-95b5-a8a32e14ef68")).unwrap().is_empty());
        fs::remove_file(current).unwrap();
        fs::remove_file(archive.join("https-out.log")).unwrap();
        fs::remove_dir(&archive).unwrap();
        fs::remove_dir(root.join("logs/archive")).unwrap();
        fs::remove_dir(root.join("logs")).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    #[ignore="reads an explicitly selected isolated gateway acceptance log"]
    fn finds_catalog_acceptance_stream_by_returned_request_id() {
        let root = std::env::var("NMS_CATALOG_ACCEPTANCE_ROOT").unwrap();
        let id = std::env::var("NMS_CATALOG_ACCEPTANCE_REQUEST").unwrap();
        assert!(super::is_diagnostic_uuid(&id));
        let result = super::read_api_activity(std::path::Path::new(&root), Some(&id)).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0]["requestId"], id);
        assert_eq!(result[0]["status"], 200);
        assert_eq!(result[0]["streamOutcome"], "completed");
        assert!(result[0]["model"].is_string());
    }
    #[test] #[ignore="queries the local NVIDIA GPU"] fn live_gpu_activity_is_available(){tauri::async_runtime::block_on(async{let v=super::gpu_activity().await.unwrap();assert!(v["gpuPercent"].as_u64().unwrap()<=100);assert!(v["vramTotalMiB"].as_u64().unwrap()>0)})}
    #[test] #[ignore="reads the local gateway activity log"] fn live_api_activity_is_parsed(){let events=super::read_api_activity(std::path::Path::new(crate::test_paths::SERVER.as_str()),None).unwrap();assert!(events.iter().any(|e|e["state"]=="finished"&&e["protocol"]=="HTTPS"&&e["status"]==200));}
    #[test] #[ignore="reads the running server and its loaded model slot without changing it"] fn live_loaded_slot_reports_busy_state(){tauri::async_runtime::block_on(async{let s=super::server_snapshot(crate::test_paths::SERVER.as_str().into()).await.unwrap();let loaded=s["profiles"].as_array().unwrap().iter().find(|p|p["state"]=="loaded").expect("no loaded model");assert!(loaded["slotBusy"].is_boolean());})}
}
#[tauri::command]
async fn search_huggingface(query: String, task: Option<String>, author: Option<String>, sort: Option<String>, cursor: Option<String>) -> Result<Value, String> {
    search_hub_models(query, task, author, sort, cursor, "gguf").await
}

#[tauri::command]
async fn search_strata_catalogue(query: String, author: Option<String>, sort: Option<String>, cursor: Option<String>) -> Result<Value, String> {
    search_hub_models(query, None, author, sort, cursor, "strata").await
}

fn catalogue_model(model: &mut Value) {
    if let Some(base) = hub::declared_base_model(model).map(str::to_owned) {
        model["baseModelRepo"] = json!(base);
    }
    model["hubTemplate"] = hub::gguf_template_hints(model);
    model["tags"] = json!(hub::model_tags(model));
    if let Some(task) = hub::model_pipeline(model).map(str::to_owned) {model["pipeline_tag"]=json!(task); }
    if let Some(fields)=model.as_object_mut() {
        for field in ["gguf", "cardData", "siblings"] { fields.remove(field); }
    }
}

async fn search_hub_models(query: String, task: Option<String>, author: Option<String>, sort: Option<String>, cursor: Option<String>, format: &str) -> Result<Value, String> {
    if query.trim().len() < 2 {return Err("Bitte mindestens zwei Zeichen eingeben.".into());}
    let sort=sort.as_deref().unwrap_or("downloads");
    if !["downloads","likes","lastModified","createdAt"].contains(&sort){return Err("Unbekannte Sortierung.".into());}
    let mut url=reqwest::Url::parse("https://huggingface.co/api/models").map_err(|e|e.to_string())?;
    url.query_pairs_mut().append_pair("search",query.trim()).append_pair("filter",format).append_pair("limit","30").append_pair("sort",sort).append_pair("direction","-1");
    for field in ["sha","downloads","likes","tags","pipeline_tag","cardData","gguf"] {
        url.query_pairs_mut().append_pair("expand",field);
    }
    if let Some(cursor)=cursor.as_deref().filter(|s|!s.is_empty()){if cursor.len()>4096{return Err("Ungültiger Suchcursor.".into())}url.query_pairs_mut().append_pair("cursor",cursor);}
    if let Some(author)=author.as_deref().map(str::trim).filter(|s|!s.is_empty()) {if author.len()>96 || !author.chars().all(|c|c.is_ascii_alphanumeric()||"-_.".contains(c)){return Err("Bitte einen gültigen Hugging-Face-Herausgeber eingeben.".into())}url.query_pairs_mut().append_pair("author",author);}
    if let Some(task)=task.as_deref().filter(|s|!s.is_empty()) {if !["text-generation","image-text-to-text","feature-extraction","sentence-similarity","automatic-speech-recognition","text-to-audio","text-to-image"].contains(&task){return Err("Unbekannter Modellfilter.".into())}url.query_pairs_mut().append_pair("pipeline_tag",task);}
    let c=reqwest::Client::builder().timeout(Duration::from_secs(20)).build().map_err(|e|e.to_string())?;
    // An exact repository ID can resolve by its file list even when the Hub
    // has not indexed a file-format tag for that repository.
    let exact = query.trim();
    if cursor.is_none() && hub::repository(exact).is_ok()
        && author.as_deref().is_none_or(|author| exact.split('/').next().is_some_and(|owner| owner.eq_ignore_ascii_case(author.trim())))
        && let Ok(mut model) = hub::response_json(&c, hub::url(exact, "metadata", None, None)?).await
        && model["id"].as_str().is_some_and(|id| id.eq_ignore_ascii_case(exact))
        && model["siblings"].as_array().is_some_and(|files| files.iter().any(|file| file["rfilename"].as_str().is_some_and(|name|
            if crate::model_package_recipe::native_strata(name) {
                !crate::model_package_recipe::auxiliary_strata(name)
            } else {
                format == "gguf" && name.to_ascii_lowercase().ends_with(".gguf")
            })))
        && task.as_deref().is_none_or(|task| hub::model_pipeline(&model) == Some(task)) {
        catalogue_model(&mut model);
        return Ok(json!({"models":[model],"nextCursor":null}));
    }

    let r=c.get(url).header("User-Agent","Nemory-Model-Server/0.1").send().await.map_err(|e|format!("Hugging Face nicht erreichbar: {e}"))?;
    if !r.status().is_success(){return Err(format!("Hugging Face meldet HTTP {}",r.status()));}
    let next=r.headers().get(reqwest::header::LINK).and_then(|v|v.to_str().ok()).and_then(|links|links.split(',').find(|part|part.contains("rel=\"next\""))).and_then(|part|part.split('<').nth(1)).and_then(|part|part.split('>').next()).and_then(|link|reqwest::Url::parse(link).ok()).filter(|u|u.scheme()=="https"&&u.host_str()==Some("huggingface.co")&&u.path()=="/api/models").and_then(|u|u.query_pairs().find(|(k,_)|k=="cursor").map(|(_,v)|v.into_owned()));
    let mut models:Vec<Value>=r.json().await.map_err(|e|e.to_string())?;
    for model in &mut models { catalogue_model(model); }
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
      .plugin(tauri_plugin_opener::init())
      .manage(app_updates::RestartApproval::default())
      .manage(system_monitor::SystemMonitor::default())
      .setup(move|app|{use tauri::Manager;package_registry::initialize(&app.path().app_local_data_dir()?);if let Some((config,id))=&isolation{let data=app.path().local_data_dir()?.join(&config.label).join("Nemory Model Server").join("Installations").join(id);let window=tauri::WebviewWindowBuilder::from_config(app.handle(),config)?.data_directory(data);
        #[cfg(feature = "local-update-test")]
        let window=if let Some(args)=localization::test_browser_args(){window.additional_browser_args(&args)}else{window};
        window.build()?;}tray::setup(app)}).on_window_event(tray::on_window_event)
      .invoke_handler(tauri::generate_handler![folder_picker::select_folder,provisioning::setup_options,provisioning::setup_new_instance,provisioning::record_install_locations,runtime_updates::check_runtime_update,runtime_updates::install_runtime_update,runtime_updates::install_vulkan_runtime,gpu_runtime::get_gpu_configuration,gpu_runtime::set_gpu_configuration,app_updates::check_app_update,app_updates::install_app_update,app_updates::confirm_app_update_restart,certificate::certificate_fingerprint,certificate::export_certificate,keys::list_api_keys,keys::change_api_key,model_lifecycle::get_model_lifecycle,model_lifecycle::set_model_lifecycle,startup_model::get_startup_model,startup_model::set_startup_model,server_snapshot,local_model_activity,server_action,model_action,access_action,network_diagnostics,server_activity,api_activity,copy_request_id,gpu_activity,gpu_monitor::gpu_adapters_activity,system_monitor::system_activity,search_huggingface,search_strata_catalogue,storage::model_storage,removal::prepare_model_removal,removal::remove_model,preferences::get_startup_preferences,preferences::set_startup_preferences,preferences::get_hf_token,preferences::save_hf_token,preferences::remove_hf_token,tray::set_tray_root,tray::set_tray_language,tray::take_tray_error,tray::take_tray_stop,tray::get_launch_context,network_control::get_network_settings,network_control::set_network_settings,network_control::renew_network_certificate,network_control::ensure_firewall_rules,gguf_metadata::model_metadata,hub::hub_details,package_registry::package_registry_status,package_registry::refresh_package_registry,package_registry::inspect_registered_model,package_registry::add_registered_model,model_store::model_store_usage,model_store::reclaim_model_store,model_store::preview_model_store_adoption,model_store::adopt_model_store_copies,ple_catalog::inspect_hub_ple,hub::hub_capability_cards,hub::start_download,package::start_package_download,package::start_registered_package_download,package::package_status,package::pause_package,package::dismiss_package,hub::download_status,hub::pause_download,hub::cancel_download,hub::discard_download,hub::dismiss_download,hub::pending_downloads,hub::discard_pending_download,hub::reconcile_auto_models,hub::scan_model_files,model_package_recipe::inspect_local_ple,bulk_planner::preview_bulk_models,bulk_planner::add_bulk_models,profiles::create_download_profile,profiles::create_local_profile,profiles::add_local_model,profiles::get_profile_settings,profiles::get_strata_runtime_status,strata_updates::check_strata_update,strata_updates::install_strata_update,strata_import::inspect_strata_model,strata_import::strata_model_metadata,strata_import::prepare_strata_model,strata_import::prepare_strata_dflash2,strata_import::strata_profile_features,strata_import::estimate_strata_memory,strata_import::search_strata_settings,profiles::prepared_strata_features,profile_presets::suggest_profile_presets,profiles::set_profile_settings,runtime_profile::get_profile_runtime_options,runtime_profile::get_ram_reserve,runtime_profile::set_ram_reserve,prompt_cache::prompt_cache_action,log_retention::get_log_retention,log_retention::set_log_retention,log_retention::clear_log_archives])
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
    #[ignore="reads public model catalog metadata without downloading model files"]
    fn public_catalog_parses_templates_across_model_families() {
        tauri::async_runtime::block_on(async {
            let cases = [
                ("unsloth","Qwen3.8-27B-GGUF", &["vision","tools","reasoning"][..]),
                ("unsloth","gemma-4-26B-A4B-it-GGUF", &["vision","tools","reasoning"][..]),
                ("ggml-org","gpt-oss-20b-GGUF", &["tools","reasoning"][..]),
                ("unsloth","Ministral-3-3B-Instruct-2512-GGUF", &["tools"][..]),
                ("bartowski","Meta-Llama-3.1-8B-Instruct-GGUF", &["tools"][..]),
                ("bartowski","DeepSeek-R1-Distill-Qwen-7B-GGUF", &["reasoning"][..]),
                ("HuggingFaceTB","SmolLM2-360M-Instruct-GGUF", &[][..]),
            ];
            for (author,repo,capabilities) in cases {
                let id=format!("{author}/{repo}");
                let result=super::search_huggingface(repo.into(),None,Some(author.into()),None,None).await.unwrap();
                let model=result["models"].as_array().unwrap().iter().find(|item|item["id"]==id).unwrap_or_else(||panic!("{id} missing"));
                assert!(model.get("gguf").is_none(),"raw templates should not be sent to the frontend");
                for key in capabilities { assert_eq!(model["hubTemplate"][key],true,"{id} {key}"); }
                if capabilities.is_empty() { assert_eq!(model["hubTemplate"],json!({}),"{id}"); }
                println!("{id}: {}",model["hubTemplate"]);
            }
            let tts=super::search_huggingface("OuteTTS-0.2-500M-GGUF".into(),None,Some("OuteAI".into()),None,None).await.unwrap();
            assert!(tts["models"].as_array().unwrap().iter().any(|entry|entry["pipeline_tag"]=="text-to-speech"));
            let details=hub::hub_details("OuteAI/OuteTTS-0.2-500M-GGUF".into(),None).await.unwrap();
            assert_eq!(details["pipeline"],"text-to-speech");
        });
    }

    #[test]
    fn confirmed_modalities_do_not_turn_missing_values_into_negative_claims() {
        let model=json!({"capabilities":{"toolCalls":false},"modalities":{"input":["text","image"],"output":["audio"]}});
        assert_eq!(confirmed_profile_capabilities(&model),json!({"vision":true,"audioOutput":true,"toolCalls":false}));
    }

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
    fn configured_profiles_reports_runtime_and_its_context_without_a_server() {
        let root = std::env::temp_dir().join(format!("nms-profile-runtime-{}", getrandom::u64().unwrap()));
        fs::create_dir_all(root.join("config")).unwrap();
        let _cleanup = TempDir(root.clone());
        let model = root.join("model.gguf");
        let text = format!("version = 1\n[llama-profile]\nmodel = {}\nctx-size = 8192\n[strata-profile]\nmodel = {}\nctx-size = 4096\n# nms-strata = {}\n",
            model.display(), model.display(), json!({"runConfig":"D:/preview.json","context":2048}));
        fs::write(root.join("config/models.ini"), text).unwrap();

        let profiles = configured_profiles(&root, "unloaded").unwrap();
        assert_eq!(profiles[0]["runtime"], "llama");
        assert_eq!(profiles[0]["configuredContext"], 8192);
        assert_eq!(profiles[1]["runtime"], "strata");
        assert_eq!(profiles[1]["configuredContext"], 2048);
    }
    #[test]
    fn configured_profiles_reports_missing_split_and_uses_strata_file_bindings() {
        let root = std::env::temp_dir().join(format!("nms-profile-files-{}", getrandom::u64().unwrap()));
        fs::create_dir_all(root.join("config")).unwrap();
        fs::create_dir_all(root.join("strata/profiles")).unwrap();
        let _cleanup = TempDir(root.clone());
        let main = root.join("model-00001-of-00002.gguf");
        let ple = root.join("ngram.gguf");
        let run_config = root.join("strata/profiles/test.json");
        fs::write(&main, []).unwrap();
        fs::write(&ple, []).unwrap();
        fs::write(&run_config, json!({"nmsBinding":{"files":[{"path":main},{"path":ple}]}}).to_string()).unwrap();
        let text = format!("[llama-profile]\nmodel = {}\n[strata-profile]\nmodel = {}\n# nms-strata = {}\n",
            main.display(), main.display(), json!({"runConfig":run_config}));
        fs::write(root.join("config/models.ini"), text).unwrap();

        let profiles = configured_profiles(&root, "unloaded").unwrap();
        assert_eq!(profiles[0]["fileMissing"], false);
        assert_eq!(profiles[0]["modelFileIssues"][0]["role"], "splitPart");
        assert_eq!(profiles[0]["modelFileIssues"][0]["blocking"], true);
        assert_eq!(profiles[1]["modelFileIssues"], json!([]));
        fs::remove_file(ple).unwrap();
        let profiles = configured_profiles(&root, "unloaded").unwrap();
        assert_eq!(profiles[1]["modelFileIssues"][0]["role"], "ple");
    }
    #[test]
    fn stopped_server_lists_edits_and_removes_only_missing_test_profiles() {
        let root=std::env::temp_dir().join(format!("nms-offline-{}",getrandom::u64().unwrap()));
        fs::create_dir_all(root.join("config")).unwrap();
        let _cleanup=TempDir(root.clone());
        test_network(&root);
        fs::write(root.join("launcher.ps1"),"throw 'must not start or stop this server'").unwrap();
        let existing=root.join("present.gguf");
        fs::write(&existing,b"GGUF").unwrap();
        let missing=root.join("missing.gguf");
        let text=format!("version = 1\n[present]\nmodel = {}\nctx-size = 8192\nn-gpu-layers = 99\n[missing]\nmodel = {}\nctx-size = 4096\nn-gpu-layers = 99\n",existing.display(),missing.display());
        let file=root.join("config/models.ini");
        fs::write(&file,&text).unwrap();
        let root_path=root.to_string_lossy().into_owned();
        tauri::async_runtime::block_on(async {
            let before=server_snapshot(root_path.clone()).await.unwrap();
            assert_eq!(before["apiAvailable"],false);
            assert_eq!(before["routerAvailable"],false);
            assert_eq!(before["profiles"][0]["id"],"present");
            assert_eq!(before["profiles"][0]["size"],4);
            assert_eq!(before["profiles"][0]["state"],"unloaded");
            assert_eq!(before["profiles"][0]["configuredContext"],8192);
            assert_eq!(before["profiles"][1]["fileMissing"],true);
            let original=profiles::get_profile_settings(root_path.clone(),"present".into()).unwrap();
            let mut changed=serde_json::to_value(&original).unwrap();
            changed["context"]=json!(16384);
            profiles::set_profile_settings(root_path.clone(),"present".into(),root_path.clone(),original,serde_json::from_value(changed).unwrap()).await.unwrap();
            let plan=removal::prepare_model_removal(root_path.clone(),root_path.clone(),"missing".into()).unwrap();
            removal::remove_model(root_path.clone(),root_path.clone(),"missing".into(),plan).await.unwrap();
            let after=server_snapshot(root_path.clone()).await.unwrap();
            assert_eq!(after["profiles"].as_array().unwrap().len(),1);
            assert_eq!(after["profiles"][0]["configuredContext"],16384);
            assert_eq!(after["apiAvailable"],false);
            assert_eq!(fs::read(&existing).unwrap(),b"GGUF");
            assert!(fs::read_dir(root.join("config")).unwrap().filter_map(Result::ok)
                .any(|entry|entry.file_name().to_string_lossy().starts_with("models.ini.nms-backup-")&&fs::read_to_string(entry.path()).unwrap()==text));
        });
    }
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
        let root=crate::test_paths::SERVER.as_str().to_owned();
        let test=std::panic::catch_unwind(|| tauri::async_runtime::block_on(async {
            let snap=server_snapshot(root.clone()).await.unwrap();
            assert_eq!(snap["profiles"].as_array().unwrap().iter().find(|p|p["id"]=="qwen3.8-27b-8k").unwrap()["state"],"loaded");
            model_action(root.clone(),"qwen3.8-27b-8k".into(),"unload".into(),None).await.unwrap();
            for _ in 0..90 {let s=server_snapshot(root.clone()).await.unwrap();if s["profiles"].as_array().unwrap().iter().all(|p|p["state"]!="loaded"&&p["state"]!="unloading"){break}tokio::time::sleep(Duration::from_millis(500)).await;}
            model_action(root.clone(),"qwen3.8-27b-16k".into(),"load".into(),None).await.unwrap();
            let mut loaded=false;for _ in 0..100 {let s=server_snapshot(root.clone()).await.unwrap();if s["profiles"].as_array().unwrap().iter().any(|p|p["id"]=="qwen3.8-27b-16k" && p["state"]=="loaded" && p["loadedContext"]==16384){loaded=true;break}tokio::time::sleep(Duration::from_millis(500)).await;} assert!(loaded,"16K profile did not load");
        }));
        let restored=tauri::async_runtime::block_on(async {
            model_action(root.clone(),"qwen3.8-27b-8k".into(),"load".into(),None).await?;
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
        let root=crate::test_paths::SERVER.as_str();let path=Path::new(root).join("config/api-network.json");assert!(!path.exists(),"Refusing to replace an existing network configuration");
        let original=fs::read(Path::new(root).join("launcher.ps1")).unwrap();
        struct RestoreNetwork {root:String,original:Vec<u8>}
        impl Drop for RestoreNetwork {fn drop(&mut self){let _=launcher(&self.root,"stop");let p=Path::new(&self.root).join("config/api-network.json");if p.exists(){let _=fs::remove_file(p);}let _=fs::write(Path::new(&self.root).join("launcher.ps1"),&self.original);let _=launcher(&self.root,"start");}}
        let _restore=RestoreNetwork{root:root.into(),original};
        let result=std::panic::catch_unwind(|| tauri::async_runtime::block_on(async {
            let c=network_control::NetworkSettings{local_enabled:true,lan_enabled:false,..Default::default()};network_control::apply(root,c.clone()).unwrap();
            let snap=server_snapshot(root.into()).await.unwrap();assert_eq!(snap["routerAvailable"],true);assert_eq!(snap["http"],true);assert_eq!(snap["https"],true);assert_eq!(snap["apiAvailable"],true);
            let client=client().unwrap();assert!(get_json(&client,&format!("http://{}:11111/health",crate::test_paths::LAN.as_str()),&None).await.is_err());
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
        let root=crate::test_paths::SERVER.as_str();let path=Path::new(root).join("config/api-network.json");assert!(!path.exists(),"Refusing to replace an existing network configuration");
        let original=fs::read(Path::new(root).join("launcher.ps1")).unwrap();
        struct Restore {root:String,original:Vec<u8>,commit:bool}
        impl Drop for Restore {fn drop(&mut self){if !self.commit{let _=launcher(&self.root,"stop");let p=Path::new(&self.root).join("config/api-network.json");if p.exists(){let _=fs::remove_file(p);}let _=fs::write(Path::new(&self.root).join("launcher.ps1"),&self.original);let _=launcher(&self.root,"start");}}}
        let mut restore=Restore{root:root.into(),original,commit:false};
        tauri::async_runtime::block_on(async {
            let both=network_control::NetworkSettings{lan_enabled:true,lan_address:crate::test_paths::LAN.to_string(),..Default::default()};network_control::apply(root,both.clone()).unwrap();
            let snap=server_snapshot(root.into()).await.unwrap();assert_eq!(snap["routerAvailable"],true);assert_eq!(snap["http"],true);assert_eq!(snap["https"],true);
            let http=client().unwrap();let cert=reqwest::Certificate::from_pem(&fs::read(Path::new(root).join("security/server-cert.pem")).unwrap()).unwrap();
            let tls=reqwest::Client::builder().no_proxy().add_root_certificate(cert).timeout(Duration::from_secs(5)).build().unwrap();
            for host in ["127.0.0.1",crate::test_paths::LAN.as_str()] {assert!(get_json(&http,&format!("http://{host}:11111/health"),&None).await.is_ok());assert!(get_json(&tls,&format!("https://{host}:11112/health"),&None).await.is_ok());}
            let mut network_only=both.clone();network_only.local_enabled=false;network_control::apply(root,network_only).unwrap();
            assert!(get_json(&http,"http://127.0.0.1:11111/health",&None).await.is_err());assert!(get_json(&http,&format!("http://{}:11111/health",crate::test_paths::LAN.as_str()),&None).await.is_ok());
            assert!(get_json(&tls,"https://127.0.0.1:11112/health",&None).await.is_err());assert!(get_json(&tls,&format!("https://{}:11112/health",crate::test_paths::LAN.as_str()),&None).await.is_ok());
            network_control::apply(root,both).unwrap();
            let snap=server_snapshot(root.into()).await.unwrap();assert_eq!(snap["routerAvailable"],true);assert_eq!(snap["http"],true);assert_eq!(snap["https"],true);assert_eq!(snap["apiAvailable"],true);
        });
        restore.commit=true;
    }
    #[test]
    #[ignore = "temporarily changes live external ports and restores them"]
    fn live_custom_ports_then_restore() {
        let root=crate::test_paths::SERVER.as_str();let original=network_control::read(root).unwrap().expect("network gateway must already be configured");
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
       let err=model_action(crate::test_paths::SERVER.as_str().into(),"qwen3.8-27b-16k".into(),"load".into(),None).await.unwrap_err();assert!(err.contains("bearbeitet gerade"),"unexpected message: {err}");
       while let Some(chunk)=response.chunk().await.unwrap(){output.push_str(&String::from_utf8_lossy(&chunk));}assert!(output.contains("[DONE]"));
       let snapshot=server_snapshot(crate::test_paths::SERVER.as_str().into()).await.unwrap();assert!(snapshot["profiles"].as_array().unwrap().iter().any(|p|p["id"]=="qwen3.8-27b-8k"&&p["state"]=="loaded"));
      });
    }
    #[test]
    #[ignore = "reads the running server and its loaded profile"]
    fn live_loaded_profile_reports_actual_context_and_server_capabilities(){
      let snap=tauri::async_runtime::block_on(server_snapshot(crate::test_paths::SERVER.as_str().into())).unwrap();
      let loaded=snap["profiles"].as_array().unwrap().iter().find(|p|p["id"]=="qwen3.8-27b-8k").unwrap();
      assert_eq!(loaded["state"],"loaded");assert_eq!(loaded["loadedContext"],8192);assert!(loaded["reported"]["vision"].is_boolean());assert!(loaded["reported"]["tools"].is_boolean());
    }
    struct RestoreMode { root: String, enabled: bool }
    impl Drop for RestoreMode {fn drop(&mut self){let _=apply_mode(&self.root,self.enabled);let _=launcher(&self.root,"start");}}
    #[test]
    #[ignore = "modifies live local server and temporarily enables authentication"]
    fn live_server_controls_and_http_https_authentication() {
        tauri::async_runtime::block_on(async {
            let root=crate::test_paths::SERVER.as_str().to_owned();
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
            self_install_machine::install_locked(&mut bundle,&target,app_updates::build_version(),None, |_| {})?;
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
        let mut locked=self_install_embedded::LockedBundle::open_for_setup(&executable)?;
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
