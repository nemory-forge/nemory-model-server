use serde_json::Value;
use std::{path::Path, process::Stdio};

async fn run(server_root: String, action: &'static str, settings: Vec<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = Path::new(&server_root);
        if !root.join("launcher.ps1").is_file() || !root.join("config").is_dir() {
            return Err("Serverkonfiguration ist nicht verfügbar.".into());
        }
        let node = crate::network_control::node_path(&server_root);
        // Use the bundled implementation even before a newly updated server has restarted.
        let script = concat!(
            include_str!("../../network/log-retention.cjs"),
            "\nmodule.exports.cli(process.argv.slice(1));",
        );
        let result = crate::background_command(&node.to_string_lossy())
            .arg("--eval").arg(script).arg("--").arg(action).arg(root).args(settings)
            .stdin(Stdio::null()).output().map_err(|_| "Log-Aktion fehlgeschlagen.".to_string())?;
        if !result.status.success() {
            return Err("Log-Aktion fehlgeschlagen.".into());
        }
        serde_json::from_slice(&result.stdout).map_err(|_| "Logstatus ist nicht lesbar.".into())
    }).await.map_err(|_| "Log-Aktion fehlgeschlagen.".to_string())?
}

#[tauri::command]
pub(crate) async fn get_log_retention(server_root: String) -> Result<Value, String> {
    run(server_root, "status", vec![]).await
}

#[tauri::command]
pub(crate) async fn set_log_retention(server_root: String, days: u32, limit_mib: u32) -> Result<Value, String> {
    if !(1..=365).contains(&days) || !(32..=10240).contains(&limit_mib) {
        return Err("Log-Aufbewahrung ist ungültig.".into());
    }
    let _guard = crate::OperationGuard::acquire()?;
    run(server_root, "save", vec![days.to_string(), limit_mib.to_string()]).await
}

#[tauri::command]
pub(crate) async fn clear_log_archives(server_root: String) -> Result<Value, String> {
    let _guard = crate::OperationGuard::acquire()?;
    run(server_root, "clear", vec![]).await
}
