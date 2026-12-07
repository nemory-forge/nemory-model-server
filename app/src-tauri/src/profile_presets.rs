use crate::{background_command, gpu_runtime, network_control, profiles};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{io::Write, path::Path, process::Stdio};

const SCRIPT: &str = concat!(
    "const runtimeSettingsSchema = ",
    include_str!("../../network/runtime-profile-settings.json"),
    ";\nconst runtimeTuning = (module => {\n",
    include_str!("../../network/runtime-profile.cjs"),
    "\nreturn module.exports;\n})({exports:{}});\n",
    "const memory = (module => {\n",
    include_str!("../../network/model-memory.cjs"),
    "\nreturn module.exports;\n})({exports:{}});\n",
    "const planner = (module => {\n",
    include_str!("../../network/profile-presets.cjs"),
    "\nreturn module.exports;\n})({exports:{}});\n",
    "planner.main(memory, JSON.parse(process.argv[2]), runtimeSettingsSchema)",
    ".then(value => process.stdout.write(JSON.stringify(value)))",
    ".catch(() => { process.exitCode = 1; });\n",
);

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PresetDraft {
    gpu_slot: u32,
    gpu_split: Option<std::collections::BTreeMap<u32,u32>>,
    gpu_layers: String,
    fit_target_mib: Option<u32>,
    ram_budget_mib: Option<u32>,
    cache_type_k: Option<String>,
    cache_type_v: Option<String>,
    flash_attention: Option<String>,
    load_mode: Option<String>,
    projector: Option<String>,
    tuning: Option<crate::runtime_profile::Tuning>,
}

fn calculate(server_root: &str, id: &str, draft: PresetDraft) -> Result<Value, String> {
    let failure = "Hardware-Empfehlungen konnten nicht berechnet werden.";
    profiles::get_profile_settings(server_root.to_owned(), id.to_owned())?;
    let root = Path::new(server_root);
    let (bin, gpu) = gpu_runtime::preset_device(root, draft.gpu_slot)?;
    let device = if draft.gpu_layers == "0" {
        "none"
    } else {
        &gpu
    };
    let shared_slots = gpu_runtime::read(root)?.shared_slots();
    let input = serde_json::json!({"root":root,"id":id,"bin":bin,"device":device,"draft":draft,"sharedSlots":shared_slots});
    let mut child = background_command(&network_control::node_path(server_root).to_string_lossy())
        .args(["-", &input.to_string()])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| failure.to_owned())?;
    if child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(SCRIPT.as_bytes())
        .is_err()
    {
        let _ = child.wait();
        return Err(failure.into());
    }
    let output = child.wait_with_output().map_err(|_| failure.to_owned())?;
    if !output.status.success() {
        return Err(failure.into());
    }
    serde_json::from_slice(&output.stdout).map_err(|_| failure.into())
}

#[tauri::command]
pub(crate) async fn suggest_profile_presets(
    server_root: String,
    id: String,
    draft: PresetDraft,
) -> Result<Value, String> {
    // At most one tool process reads GGUF metadata and GPU counters at a time.
    static MEASURING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = MEASURING.lock().await;
    tauri::async_runtime::spawn_blocking(move || calculate(&server_root, &id, draft))
        .await
        .map_err(|_| "Hardware-Empfehlungen konnten nicht berechnet werden.".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads the chosen local model with its installed llama.cpp estimator"]
    fn calculates_presets_without_writing_the_profile() {
        let server = std::env::var("NMS_PRESET_TEST_ROOT").unwrap();
        let id = std::env::var("NMS_PRESET_TEST_MODEL").unwrap();
        let path = Path::new(&server).join("config/models.ini");
        let before = std::fs::read(&path).unwrap();
        let draft = serde_json::from_value(serde_json::json!({
            "gpuSlot":1, "gpuLayers":"auto", "cacheTypeK":"q8_0",
            "cacheTypeV":"q8_0", "flashAttention":"on"
        }))
        .unwrap();
        let suggestions = calculate(&server, &id, draft).unwrap();
        assert_eq!(suggestions["state"], "ready", "{suggestions}");
        assert!(suggestions["presets"].as_array().unwrap().len() >= 2);
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
}
