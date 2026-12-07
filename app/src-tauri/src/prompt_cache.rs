use serde_json::{json, Value};
use std::{fs, path::Path, process::Stdio, time::Duration};

#[tauri::command]
pub async fn prompt_cache_action(
    server_root: String,
    action: String,
    id: Option<String>,
    limit_mib: Option<u32>,
) -> Result<Value, String> {
    if !matches!(action.as_str(), "status" | "clear" | "limit") || (action == "limit" && limit_mib.unwrap_or(0) == 0) {
        return Err("Die Cache-Größe ist ungültig.".into());
    }
    let _operation = if action == "status" { None } else { Some(crate::OperationGuard::acquire()?) };
    let root = Path::new(&server_root);
    if !root.join("launcher.ps1").is_file() || !root.join("config/models.ini").is_file() {
        return Err("Serververzeichnis ist nicht gültig.".into());
    }
    let owned = crate::ownership::inspect(&server_root)?;
    if let Some(conflict) = owned.conflict { return Err(conflict); }
    let input = json!({ "action": action, "id": id, "limitMiB": limit_mib });
    let managed = crate::gpu_runtime::read(root)?.managed();
    if owned.gateway && managed {
        let port = crate::network_control::read(&server_root)?
            .ok_or("Netzwerkeinstellungen sind nicht verfügbar.")?.internal_port;
        let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(60))
            .build().map_err(|_| "Prompt-Cache konnte nicht verwaltet werden.")?;
        let mut request = client.post(format!("http://127.0.0.1:{port}/nms/prompt-cache")).json(&input);
        if let Some(key) = crate::key(&server_root) { request = request.bearer_auth(key); }
        return request.send().await
            .and_then(reqwest::Response::error_for_status).map_err(|_| "Prompt-Cache konnte nicht verwaltet werden.")?
            .json().await.map_err(|_| "Prompt-Cache konnte nicht verwaltet werden.".into());
    }

    tauri::async_runtime::spawn_blocking(move || {
        let root = Path::new(&server_root);
        let script = root.join("prompt-cache.cjs");
        if !script.is_file() {
            fs::write(&script, include_bytes!("../../network/prompt-cache.cjs"))
                .map_err(|_| "Prompt-Cache konnte nicht verwaltet werden.")?;
        }
        let output = crate::background_command(&crate::network_control::node_path(&server_root).to_string_lossy())
            .arg(script).arg(root).arg(input.to_string()).current_dir(root).stdin(Stdio::null())
            .output().map_err(|_| "Prompt-Cache konnte nicht verwaltet werden.")?;
        if !output.status.success() { return Err("Prompt-Cache konnte nicht verwaltet werden.".into()); }
        serde_json::from_slice(&output.stdout).map_err(|_| "Prompt-Cache konnte nicht verwaltet werden.".into())
    }).await.map_err(|_| "Prompt-Cache konnte nicht verwaltet werden.".to_owned())?
}
