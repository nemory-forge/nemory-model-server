use serde::Deserialize;
use serde_json::Value;
use std::{collections::{BTreeMap, BTreeSet}, fs, path::{Path, PathBuf}, process::Stdio};

pub(crate) type Tuning = BTreeMap<String, Value>;
pub(crate) const CACHE_TYPES: &[&str] = &["f32", "f16", "bf16", "f8_e4m3", "q8_0", "q4_0", "q4_1", "iq4_nl", "q5_0", "q5_1"];
pub(crate) const LOAD_MODES: &[&str] = &["auto", "none", "mmap", "mlock", "mmap+mlock", "dio"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Field {
    pub(crate) key: String,
    #[serde(rename = "type")]
    kind: String,
    minimum: Option<f64>,
    maximum: Option<f64>,
    values: Option<Vec<String>>,
    max_length: Option<usize>,
}

pub(crate) fn fields() -> &'static BTreeMap<String, Field> {
    static SCHEMA: std::sync::OnceLock<BTreeMap<String, Field>> = std::sync::OnceLock::new();
    SCHEMA.get_or_init(|| serde_json::from_str(include_str!("../../network/runtime-profile-settings.json")).expect("Runtime fields"))
}

impl Field {
    pub(crate) fn decode(&self, value: &str) -> Option<Value> {
        match self.kind.as_str() {
            "integer" | "number" | "boolean" => serde_json::from_str(value).ok(),
            _ => Some(Value::String(value.to_owned())),
        }
    }

    fn valid(&self, value: &Value) -> bool {
        if self.kind == "boolean" { return value.is_boolean(); }
        if self.kind == "integer" || self.kind == "number" {
            return (self.kind != "integer" || value.is_i64())
                && value.as_f64().is_some_and(|n| n >= self.minimum.unwrap_or(0.0) && n <= self.maximum.unwrap_or(f64::MAX));
        }
        value.as_str().is_some_and(|s| !s.trim().is_empty() && !s.chars().any(|c| c.is_control() || matches!(c, '#' | ';'))
            && self.max_length.is_none_or(|max| s.len() <= max)
            && self.values.as_ref().is_none_or(|values| values.iter().any(|v| v == s)))
    }
}

pub(crate) fn validate(tuning: &Tuning, load_mode: Option<&str>) -> Result<(), String> {
    for (name, value) in tuning {
        if !fields().get(name).is_some_and(|field| field.valid(value)) {
            return Err(format!("Ungültige Laufzeiteinstellung ({name})."));
        }
    }
    let number = |name| tuning.get(name).and_then(Value::as_u64);
    let string = |name| tuning.get(name).and_then(Value::as_str);
    if number("batchSize").zip(number("microBatchSize")).is_some_and(|(batch, micro)| micro > batch) {
        return Err("Die physische Batch-Größe darf die logische Batch-Größe nicht überschreiten.".into());
    }
    if string("lazyMode") == Some("on") && matches!(load_mode, Some("none" | "mlock" | "dio")) {
        return Err("Verzögertes Lesen benötigt mmap.".into());
    }
    if string("speculativeType") == Some("draft-simple") && string("draftModel").is_none() {
        return Err("Wähle ein GGUF-Entwurfsmodell für spekulatives Decoding.".into());
    }
    Ok(())
}

pub(crate) fn validate_files(root: &str, tuning: &Tuning, previous: &Tuning) -> Result<(), String> {
    for name in ["extraShard", "draftModel"] {
        if tuning.get(name) == previous.get(name) { continue; }
        let Some(value) = tuning.get(name).and_then(Value::as_str) else { continue; };
        let root = dunce::canonicalize(root).map_err(|_| "Modellordner nicht lesbar.")?;
        let mut files = BTreeSet::new();
        for item in value.split(if name == "extraShard" { ',' } else { '\0' }) {
            if !Path::new(item.trim()).is_absolute() { return Err("Gib den vollständigen Pfad zur GGUF-Zusatzdatei an.".into()); }
            let file = dunce::canonicalize(item.trim()).map_err(|_| "Zusatzdatei zum Modell nicht lesbar.")?;
            if !file.starts_with(&root) || !file.is_file()
                || !(file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
                    || name == "extraShard" && crate::profiles::external_gguf_file(&file.to_string_lossy()))
                || !files.insert(file.clone()) {
                return Err("Wähle eindeutige GGUF-Zusatzdateien innerhalb des Modellordners.".into());
            }
            crate::profiles::validate_gguf(&file.to_string_lossy())?;
            if name == "draftModel" { crate::profiles::validate_shards(&file.to_string_lossy())?; }
        }
    }
    Ok(())
}

fn runtime_options(root: &str, gpu_slot: u32) -> Result<Value, String> {
    let (bin, _) = crate::gpu_runtime::preset_device(Path::new(root), gpu_slot)?;
    let exe = bin.join("llama-server.exe");
    if !exe.is_file() { return Ok(serde_json::json!({"available":false,"fields":[]})); }
    let output = crate::background_command(&exe.to_string_lossy()).arg("--help").current_dir(bin)
        .stdin(Stdio::null()).output().map_err(|_| "Laufzeitoptionen konnten nicht gelesen werden.")?;
    if !output.status.success() { return Err("Laufzeitoptionen konnten nicht gelesen werden.".into()); }
    let help = [String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)].join("\n");
    let flags: BTreeSet<&str> = help.lines().filter(|line| line.starts_with('-'))
        .flat_map(|line| line.split(|c: char| c.is_whitespace() || c == ','))
        .filter_map(|word| word.strip_prefix("--")).collect();
    let supported: Vec<&str> = fields().iter().filter_map(|(name, spec)| flags.contains(spec.key.as_str()).then_some(name.as_str())).collect();
    let values_after = |flag: &str, prefix: &str| -> Vec<&str> {
        let mut lines = help.lines().skip_while(|line| !line.split_whitespace().any(|token| token.trim_end_matches(',') == flag));
        let block: Vec<_> = lines.by_ref().take(7).collect();
        let Some(start) = block.iter().position(|line| line.contains(prefix)) else { return Vec::new(); };
        if prefix == flag {
            return block[start].split_whitespace().nth(1).into_iter().flat_map(|value| value.split(',')).collect();
        }
        block[start].split_once(prefix).into_iter().flat_map(|(_, data)| data.split(',').map(str::trim))
            .chain(block.get(start + 1).filter(|line| !line.contains('(')).into_iter().flat_map(|line| line.split(',').map(str::trim)))
            .filter(|value| CACHE_TYPES.contains(value)).collect()
    };
    Ok(serde_json::json!({
        "available":true, "fields":supported, "loadModes":if flags.contains("load-mode"){LOAD_MODES}else{&[]},
        "cacheTypeK":values_after("--cache-type-k", "allowed values:"),
        "cacheTypeV":values_after("--cache-type-v", "allowed values:"),
        "speculativeTypes":values_after("--spec-type","--spec-type"),
    }))
}

#[tauri::command]
pub(crate) async fn get_profile_runtime_options(server_root: String, gpu_slot: u32) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || runtime_options(&server_root, gpu_slot)).await
        .map_err(|_| "Laufzeitoptionen konnten nicht gelesen werden.".to_owned())?
}

fn reserve_file(server_root: &str) -> PathBuf { Path::new(server_root).join("config/memory-policy.json") }

#[tauri::command]
pub(crate) fn get_ram_reserve(server_root: String) -> Result<u32, String> {
    let bytes = match fs::read(reserve_file(&server_root)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(1536),
        Err(_) => return Err("Die Speicherreserve konnte nicht gelesen werden.".into()),
    };
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| "Die Speicherreserve konnte nicht gelesen werden.")?;
    value["ramReserveMiB"].as_u64().filter(|n| (1536..=1048576).contains(n)).map(|n| n as u32)
        .ok_or("Die Speicherreserve ist ungültig.".into())
}

#[tauri::command]
pub(crate) fn set_ram_reserve(server_root: String, ram_reserve_mib: u32) -> Result<(), String> {
    let _guard = crate::OperationGuard::acquire()?;
    if !(1536..=1048576).contains(&ram_reserve_mib) { return Err("Die Speicherreserve ist ungültig.".into()); }
    let path = reserve_file(&server_root);
    let staging = path.with_extension("nms-new");
    let result = fs::write(&staging, serde_json::json!({"ramReserveMiB":ram_reserve_mib}).to_string())
        .and_then(|_| fs::rename(&staging, &path));
    if result.is_err() { let _ = fs::remove_file(staging); }
    result.map_err(|_| "Die Speicherreserve konnte nicht gespeichert werden.".into())
}
