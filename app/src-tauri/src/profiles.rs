use crate::{hub,server_snapshot,OperationGuard};
use std::{fs,path::{Path,PathBuf},time::Duration};
#[cfg(test)]
use std::time::{SystemTime,UNIX_EPOCH};
use serde::{Deserialize,Serialize};
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StrataSettings {
    run_config: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parallel: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vision: Option<String>,
    #[serde(default)]
    env: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    options: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    server: std::collections::BTreeMap<String, serde_json::Value>,
}

fn valid_strata_server_setting(key: &str, value: &serde_json::Value) -> bool {
    use serde_json::Value;
    static FIELDS: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../network/strata-profile-settings.json")).expect("valid Strata fields")
    });
    let field = &FIELDS[key];
    match field["type"].as_str() {
        Some("boolean") => value.is_boolean(),
        Some("select") => field["values"].as_array().is_some_and(|values| values.contains(value)),
        Some("string") => value.as_str().is_some_and(|value| {
            value == "auto" || (!value.is_empty() && value.len() <= 64 && value.bytes().all(|c| c.is_ascii_digit() || c == b','))
        }),
        Some(kind @ ("number" | "integer")) => value.as_f64().is_some_and(|value| {
            (kind != "integer" || value.fract() == 0.0)
                && value >= field["min"].as_f64().unwrap_or(f64::INFINITY)
                && value <= field["max"].as_f64().unwrap_or(f64::NEG_INFINITY)
        }),
        _ => false,
    }
}

fn validate_strata(settings: &StrataSettings) -> Result<(), String> {
    let sane = |value: &str| value.len() <= 8192 && !value.chars().any(char::is_control);
    let valid_env = |name: &str| name.len() <= 128 && name.strip_prefix("STRATA_")
        .is_some_and(|name| !name.is_empty() && name.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'_'));
    let valid_option = |name: &str| name.len() <= 128 && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
    if !Path::new(&settings.run_config).is_absolute() || !sane(&settings.run_config)
        || settings.context.is_some_and(|n| n != 0 && !(512..=1048576).contains(&n))
        || settings.parallel.is_some_and(|n| !(1..=64).contains(&n))
        || settings.vision.as_deref().is_some_and(|v| !matches!(v, "on" | "off" | "gpu" | "cpu"))
        || settings.env.len() > 2000 || settings.options.len() > 1000
        || !settings.server.iter().all(|(key,value)| valid_strata_server_setting(key,value))
        || !settings.env.iter().all(|(key,value)| valid_env(key) && sane(value))
        || !settings.options.iter().all(|(key,value)| valid_option(key) && sane(value) && !value.starts_with("--"))
        || serde_json::to_string(settings).map_or(true, |s| s.len() > 65536)
    { return Err("Ungültige Strata-Modelleinstellungen.".into()); }
    Ok(())
}

#[derive(Clone,Serialize,Deserialize,PartialEq,Debug,Default)]
#[serde(rename_all="camelCase")]
pub struct ProfileSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    strata: Option<StrataSettings>,
    context: u32,
    gpu_layers: String,
    gpu_slot: Option<u32>,
    #[serde(default)]
    gpu_split: Option<std::collections::BTreeMap<u32,u32>>,
    temperature: Option<f64>,
    max_tokens: Option<i32>,
    reasoning: Option<String>,
    reasoning_default: Option<serde_json::Value>,
    flash_attention: Option<String>,
    pub(crate) projector: Option<String>,
    top_p: Option<f64>,
    top_k: Option<i32>,
    min_p: Option<f64>,
    repeat_penalty: Option<f64>,
    seed: Option<i32>,
    cache_type_k: Option<String>,
    cache_type_v: Option<String>,
    prompt_cache_mib: Option<i32>,
    save_prompt_cache: Option<bool>,
    prompt_cache_disk_mib: Option<u32>,
    fit_target_mib: Option<u32>,
    pub(crate) ram_budget_mib: Option<u32>,
    load_mode: Option<String>,
    #[serde(default)]
    pub(crate) tuning: crate::runtime_profile::Tuning,
}

fn read_optional<T: std::str::FromStr>(value: Option<String>, error: &str) -> Result<Option<T>, String> {
    value.map(|value| value.parse().map_err(|_| error.to_owned())).transpose()
}

fn validate_optional_settings(s: &ProfileSettings, actual: &ProfileSettings) -> Result<(), String> {
    if s.gpu_slot==Some(0) {
        return Err("Ungültige GPU-Zuordnung im Modellprofil.".into());
    }
    if s.gpu_split.as_ref().is_some_and(|split| !(2..=crate::gpu_runtime::MAX_GPUS).contains(&split.len()) ||
        split.iter().any(|(slot,weight)|*slot==0 || !(1..=1000).contains(weight))) {
        return Err("Die GPU-Aufteilung ist ungültig.".into());
    }
    if s.fit_target_mib != actual.fit_target_mib && s.fit_target_mib.is_some_and(|v| v > 1_048_576) {
        return Err("Die VRAM-Reserve muss zwischen 0 und 1024 GiB liegen.".into());
    }
    if s.fit_target_mib != actual.fit_target_mib && s.fit_target_mib.is_some() && s.gpu_layers != "auto" {
        return Err("Die VRAM-Reserve setzt eine automatische GPU-Aufteilung voraus.".into());
    }
    if s.ram_budget_mib.is_some_and(|v| !(128..=1_048_576).contains(&v)) {
        return Err("Das RAM-Budget muss zwischen 0,125 und 1024 GiB liegen.".into());
    }
    if s.prompt_cache_mib.is_some_and(|value| value < -1) || s.prompt_cache_disk_mib == Some(0) {
        return Err("Die Cache-Größe ist ungültig.".into());
    }
    if s.load_mode != actual.load_mode && s.load_mode.as_deref().is_some_and(|mode| !crate::runtime_profile::LOAD_MODES.contains(&mode)) {
        return Err("Ungültige Einstellung für den Dateizugriff.".into());
    }
    if s.top_p.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
        return Err("Top-P muss zwischen 0 und 1 liegen.".into());
    }
    if s.min_p.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
        return Err("Min-P muss zwischen 0 und 1 liegen.".into());
    }
    if s.repeat_penalty.is_some_and(|v| !(0.01..=5.0).contains(&v)) {
        return Err("Die Wiederholungsstrafe muss zwischen 0,01 und 5 liegen.".into());
    }
    if s.top_k.is_some_and(|v| v < -1) {
        return Err("Top-K muss -1 oder eine nichtnegative ganze Zahl sein.".into());
    }
    if s.seed.is_some_and(|v| v < -1) {
        return Err("Der Seed muss -1 oder eine nichtnegative ganze Zahl sein.".into());
    }
    for (desired, previous) in [
        (&s.cache_type_k, &actual.cache_type_k),
        (&s.cache_type_v, &actual.cache_type_v),
    ] {
        if desired != previous && desired.as_deref().is_some_and(|kind| !crate::runtime_profile::CACHE_TYPES.contains(&kind)) {
            return Err("Ungültiger Typ für den Kontextspeicher.".into());
        }
    }
    if (s.cache_type_k != actual.cache_type_k || s.cache_type_v != actual.cache_type_v ||
        s.flash_attention != actual.flash_attention) &&
        s.cache_type_v.as_deref().is_some_and(|kind| !matches!(kind, "f32" | "f16" | "bf16")) &&
        s.flash_attention.as_deref() == Some("off") {
        return Err("Quantisierter V-Kontextspeicher benötigt Flash Attention.".into());
    }
    if s.tuning != actual.tuning || s.load_mode != actual.load_mode {
        crate::runtime_profile::validate(&s.tuning, s.load_mode.as_deref())?;
    }
    Ok(())
}

fn valid_profile_id(id:&str)->bool {id.len()>=3&&id.len()<=96&&id.chars().all(|c|c.is_ascii_alphanumeric()||"-_ .".contains(c))&&!id.contains(' ')&&id.chars().next().is_some_and(|c|c.is_ascii_alphanumeric())}
fn valid_gpu(value:&str)->bool {value=="auto"||value=="all"||value.parse::<u32>().is_ok_and(|n|n<=999)}
fn validate_reasoning_change(actual:Option<&str>,desired:Option<&str>)->Result<(),String>{if desired!=actual&&matches!(desired,Some("on"|"off")){return Err("Reasoning fest An/Aus kann Nemorys Anfrageeinstellung blockieren. Bitte Modell-/Serverstandard oder Automatisch wählen.".into())}Ok(())}
#[derive(serde::Deserialize)]
struct ContextSettings { minimum: u32, maximum: u32 }

fn context_settings() -> &'static ContextSettings {
    static SETTINGS: std::sync::OnceLock<ContextSettings> = std::sync::OnceLock::new();
    SETTINGS.get_or_init(|| serde_json::from_str(include_str!("../../network/context-settings.json"))
        .expect("Bundled context settings"))
}

fn edit_settings(text:&str,id:&str,change:Option<&ProfileSettings>)->Result<(ProfileSettings,String),String>{
 if !valid_profile_id(id){return Err("Ungültige Modell-ID.".into())}
 if let Some(s)=change {
  let limits = context_settings();
  if s.context!=0&&!(limits.minimum..=limits.maximum).contains(&s.context){return Err(format!("Kontextgröße: 0 (Modellstandard) oder {} bis {}.",limits.minimum,limits.maximum))}
  if !valid_gpu(&s.gpu_layers){return Err("GPU-Schichten: 0 bis 999, auto oder all verwenden.".into())}
  if s.temperature.is_some_and(|v|!v.is_finite()||!(0.0..=5.0).contains(&v)){return Err("Temperatur muss zwischen 0 und 5 liegen.".into())}
  if s.max_tokens.is_some_and(|v|!(-1..=1048576).contains(&v)){return Err("Antwortlimit: -1 bis 1048576 Token.".into())}
  if s.reasoning.as_deref().is_some_and(|v|!matches!(v,"auto"|"on"|"off")){return Err("Ungültiger Reasoning-Standard.".into())}
  if s.reasoning_default.as_ref().is_some_and(|v| !v.is_boolean() && !v.as_str().is_some_and(|s|
      matches!(s,"none"|"off"|"on"|"minimal"|"low"|"medium"|"high"|"xhigh"|"auto"))) {
      return Err("Ungültiger Reasoning-Standard.".into());
  }
  if s.flash_attention.as_deref().is_some_and(|v|!matches!(v,"auto"|"on"|"off")){return Err("Ungültige Flash-Attention-Einstellung.".into())}
  if s.projector.as_deref().is_some_and(|v|v.is_empty()||v.contains(['\r','\n','#',';'])){return Err("Ungültiger Pfad zur Vision-Zusatzdatei.".into())}
 }
 let tuning_fields=crate::runtime_profile::fields();
 let names = ["ctx-size", "n-gpu-layers", "temp", "n-predict", "reasoning", "flash-attn", "mmproj",
              "top-p", "top-k", "min-p", "repeat-penalty", "seed", "cache-type-k", "cache-type-v",
              "fit", "fit-target", "load-mode", "cache-ram", "# nms-ram-budget-mib", "# nms-gpu-slot",
              "# nms-save-prompt-cache", "# nms-prompt-cache-limit-mib", "# nms-reasoning-default", "# nms-gpu-split", "# nms-strata"];
 let mut values=std::collections::HashMap::<String,(usize,String)>::new();let mut lines:Vec<String>=text.split_inclusive('\n').map(str::to_owned).collect();
 let mut found=0;let mut inside=false;let mut end=lines.len();
 for (index,raw) in lines.iter().enumerate(){let trimmed=raw.trim();if let Some(section)=trimmed.strip_prefix('[').and_then(|v|v.strip_suffix(']')) {if inside{end=index;}inside=section.eq_ignore_ascii_case(id);if inside{found+=1;end=lines.len();}continue}
  if !inside {continue}if let Some((key,val))=trimmed.split_once('='){let key=key.trim().to_ascii_lowercase();let key=match key.as_str(){"temperature"=>"temp".to_owned(),"predict"=>"n-predict".to_owned(),"gpu-layers"=>"n-gpu-layers".to_owned(),"ple"=>"shard".to_owned(),_=>key};if names.contains(&key.as_str()) || tuning_fields.values().any(|field|field.key==key) {let value=if matches!(key.as_str(),"mmproj"|"shard"|"spec-draft-model"|"override-tensor"|"# nms-strata"){val.trim()}else{val.split(['#',';']).next().unwrap_or("").trim()};if values.insert(key,(index,value.to_owned())).is_some(){return Err("Profileinstellung ist mehrfach definiert.".into())}}}
 }
 if found!=1{return Err("Modellprofil wurde nicht eindeutig in der Konfiguration gefunden.".into())}
 let get=|key:&str|values.get(key).map(|x|x.1.clone());
 let strata = get("# nms-strata").map(|v|serde_json::from_str::<StrataSettings>(&v).map_err(|_|"Ungültige Strata-Modelleinstellungen.")).transpose()?;
 let context = get("ctx-size").map(|value|value.parse().map_err(|_|"Kontextgröße im Profil ist ungültig.")).transpose()?
    .or_else(||strata.as_ref().map(|_|0)).ok_or("Kontextgröße im Profil nicht gesetzt.")?;
 let gpu_layers = get("n-gpu-layers").or_else(||strata.as_ref().map(|_|"auto".to_owned()))
    .ok_or("GPU-Schichten im Profil nicht gesetzt.")?;
 let actual=ProfileSettings{
  strata,context,gpu_layers,
  gpu_slot:read_optional(get("# nms-gpu-slot"), "GPU-Zuordnung im Profil ist ungültig.")?,
  gpu_split:get("# nms-gpu-split").map(|value|serde_json::from_str(&value).map_err(|_|"Die GPU-Aufteilung ist ungültig.")).transpose()?,
  temperature:get("temp").map(|v|v.parse::<f64>().map_err(|_|"Temperatur im Profil ist ungültig.")).transpose()?,
  max_tokens:get("n-predict").map(|v|v.parse::<i32>().map_err(|_|"Antwortlimit im Profil ist ungültig.")).transpose()?,
  reasoning:get("reasoning"),
  reasoning_default:get("# nms-reasoning-default").map(|v|serde_json::from_str(&v).map_err(|_|"Ungültiger Reasoning-Standard.")).transpose()?,
  flash_attention:get("flash-attn"),projector:get("mmproj"),
  top_p: read_optional(get("top-p"), "Top-P im Profil ist ungültig.")?,
  top_k: read_optional(get("top-k"), "Top-K im Profil ist ungültig.")?,
  min_p: read_optional(get("min-p"), "Min-P im Profil ist ungültig.")?,
  repeat_penalty: read_optional(get("repeat-penalty"), "Wiederholungsstrafe im Profil ist ungültig.")?,
  seed: read_optional(get("seed"), "Seed im Profil ist ungültig.")?,
  cache_type_k: get("cache-type-k"),
  cache_type_v: get("cache-type-v"),
  prompt_cache_mib: read_optional(get("cache-ram"), "Die Cache-Größe ist ungültig.")?,
  save_prompt_cache: read_optional(get("# nms-save-prompt-cache"), "Die Cache-Größe ist ungültig.")?,
  prompt_cache_disk_mib: read_optional(get("# nms-prompt-cache-limit-mib"), "Die Cache-Größe ist ungültig.")?,
  fit_target_mib: get("fit-target").and_then(|v| v.parse().ok()),
  ram_budget_mib: read_optional(get("# nms-ram-budget-mib"), "RAM-Budget im Profil ist ungültig.")?,
  load_mode: get("load-mode"),
  tuning: tuning_fields.iter().filter_map(|(name,field)|Some((name.clone(),field.decode(&get(&field.key)?)?))).collect(),
 };
 if !valid_gpu(&actual.gpu_layers){return Err("GPU-Einstellung im Profil wird hier noch nicht unterstützt.".into())}
 if let Some(s)=change {
  validate_optional_settings(s, &actual)?;
  if let Some(strata) = &s.strata { validate_strata(strata)?; }
  let mut desired = vec![
      ("ctx-size", Some(s.context.to_string())),
      ("n-gpu-layers", Some(s.gpu_layers.clone())),
      ("temp", s.temperature.map(|v| v.to_string())),
      ("n-predict", s.max_tokens.map(|v| v.to_string())),
      ("reasoning", s.reasoning.clone()),
      ("# nms-reasoning-default", s.reasoning_default.as_ref().map(ToString::to_string)),
      ("flash-attn", s.flash_attention.clone()),
      ("mmproj", s.projector.as_ref().map(|v| v.replace('\\', "/"))),
      ("top-p", s.top_p.map(|v| v.to_string())),
      ("top-k", s.top_k.map(|v| v.to_string())),
      ("min-p", s.min_p.map(|v| v.to_string())),
      ("repeat-penalty", s.repeat_penalty.map(|v| v.to_string())),
      ("seed", s.seed.map(|v| v.to_string())),
      ("cache-type-k", s.cache_type_k.clone()),
      ("cache-type-v", s.cache_type_v.clone()),
  ];
  if s.strata != actual.strata {
      desired.push(("# nms-strata", s.strata.as_ref().map(serde_json::to_string).transpose().map_err(|_|"Ungültige Strata-Modelleinstellungen.")?));
  }
  if s.fit_target_mib != actual.fit_target_mib {
      desired.push(("fit-target", s.fit_target_mib.map(|v| v.to_string())));
  }
  if s.gpu_layers == "auto" && (s.gpu_layers != actual.gpu_layers || s.fit_target_mib != actual.fit_target_mib)
      && get("fit").as_deref() == Some("off") {
      desired.push(("fit", Some("on".into())));
  }
  if s.load_mode != actual.load_mode {
      desired.push(("load-mode", s.load_mode.clone()));
  }
  for (name, field) in tuning_fields {
      if s.tuning.get(name) != actual.tuning.get(name) {
          desired.push((&field.key, s.tuning.get(name).map(|value| {
              if let Some(value) = value.as_str() {
                  if matches!(name.as_str(), "draftModel" | "extraShard") { return value.replace('\\', "/"); }
                  value.to_owned()
              } else { value.to_string() }
          })));
      }
  }
  if s.gpu_slot != actual.gpu_slot {
      desired.push(("# nms-gpu-slot", s.gpu_slot.map(|v| v.to_string())));
  }
  if s.gpu_split!=actual.gpu_split {
      desired.push(("# nms-gpu-split", s.gpu_split.as_ref().map(|value|serde_json::to_string(value)).transpose().map_err(|_|"Die GPU-Aufteilung ist ungültig.")?));
  }
  if s.ram_budget_mib != actual.ram_budget_mib {
      desired.push(("# nms-ram-budget-mib", s.ram_budget_mib.map(|v| v.to_string())));
  }
  if s.prompt_cache_mib != actual.prompt_cache_mib {
      desired.push(("cache-ram", s.prompt_cache_mib.map(|v| v.to_string())));
  }
  if s.save_prompt_cache != actual.save_prompt_cache {
      desired.push(("# nms-save-prompt-cache", s.save_prompt_cache.map(|v| v.to_string())));
  }
  if s.prompt_cache_disk_mib != actual.prompt_cache_disk_mib {
      desired.push(("# nms-prompt-cache-limit-mib", s.prompt_cache_disk_mib.map(|v| v.to_string())));
  }
  let newline=if text.contains("\r\n"){"\r\n"}else{"\n"};let mut additions=String::new();
  for (key,value) in desired {if let Some((idx,_))=values.get(key) {if let Some(value)=value {let original=&lines[*idx];let line=original.trim_end_matches(['\r','\n']);let ending=&original[line.len()..];let comment=if matches!(key, "mmproj" | "# nms-strata"){None}else{line.split_once('=').and_then(|(_,v)|v.find(['#',';']).map(|n|v[n..].trim_end().to_owned()))};lines[*idx]=format!("{key} = {value}{}{ending}",comment.map(|v|format!(" {v}")).unwrap_or_default());}else{lines[*idx].clear()}}else if let Some(value)=value{additions.push_str(&format!("{key} = {value}{newline}"));}}
  if !additions.is_empty(){if end>0&&!lines[end-1].is_empty()&&!lines[end-1].ends_with('\n'){lines[end-1].push_str(newline)}lines.insert(end,additions);}
 }
 Ok((actual,lines.concat()))
}
#[tauri::command]
pub fn get_strata_runtime_status(server_root: String) -> Result<serde_json::Value, String> {
    let root = Path::new(&server_root);
    if !root.is_absolute() || !root.join("launcher.ps1").is_file() {
        return Err("Der Serverordner ist ungültig.".into());
    }
    let strata = root.join("strata");
    let control = crate::strata_updates::control_dir(&strata);
    let found = control.join("python/python.exe").is_file() && control.join("serve/server.py").is_file();
    let version = found.then(|| fs::read_to_string(control.join("VERSION")).ok()).flatten()
        .map(|value| value.trim().to_owned()).filter(|value| !value.is_empty() && value.len() <= 64);
    let managed = crate::strata_updates::installed(&strata);
    let runtime_ready = managed.as_ref().is_some_and(|record| record.ready(&strata));
    Ok(serde_json::json!({"controlFound":found,"controlVersion":version,
        "runtimeReady":runtime_ready,"repairRequired":managed.is_some() && !runtime_ready,
        "managed":managed,
        "directory":strata,"profilesDirectory":strata.join("profiles")}))
}

#[tauri::command]
pub fn get_profile_settings(server_root:String,id:String)->Result<ProfileSettings,String>{let text=fs::read_to_string(Path::new(&server_root).join("config/models.ini")).map_err(|_|"Profilkonfiguration nicht lesbar.")?;Ok(edit_settings(&text,&id,None)?.0)}
pub(crate) fn uses_strata(server_root: &str, id: &str) -> bool {
    get_profile_settings(server_root.to_owned(), id.to_owned()).is_ok_and(|settings| settings.strata.is_some())
}

#[tauri::command]
pub fn prepared_strata_features(server_root: String, id: String) -> Result<serde_json::Value, String> {
    let settings = get_profile_settings(server_root.clone(), id)?.strata.ok_or("Das Profil verwendet kein Strata.")?;
    let mut features = crate::strata_import::profile_features(Path::new(&server_root), &settings.run_config)?;
    if settings.vision.as_deref() == Some("off") { features["vision"] = serde_json::Value::Bool(false); }
    if settings.server.get("mtp").and_then(serde_json::Value::as_bool) == Some(false) { features["mtp"] = serde_json::Value::Bool(false); }
    if settings.server.get("loop").and_then(serde_json::Value::as_bool) == Some(false) { features["loop"] = serde_json::Value::Bool(false); }
    Ok(features)
}

pub(crate) fn existing_strata(root: &Path, model: &Path, assets: Option<&[PathBuf]>) -> Option<(String, serde_json::Value)> {
    let text=fs::read_to_string(root.join("config/models.ini")).ok()?;
    for (name, section) in crate::removal::sections(&text).ok()? {
        let Some(id)=name else {continue};
        let Some(path)=crate::removal::section_model(&section).ok().flatten() else {continue};
        if dunce::canonicalize(path).ok().as_deref()!=Some(model) {continue;}
        let Ok((settings,_))=edit_settings(&text,&id,None) else {continue};
        let Some(settings) = settings.strata else {continue};
        let Ok(bytes) = fs::read(settings.run_config) else {continue};
        let Ok(config) = serde_json::from_slice::<serde_json::Value>(&bytes) else {continue};
        if !assets.is_none_or(|assets| config.pointer("/nmsBinding/packageAssets") == Some(&serde_json::json!(assets))) {
            continue;
        }
        let bound = config.pointer("/nmsBinding/files").and_then(serde_json::Value::as_array);
        if bound.is_some_and(|files| !files.is_empty() && files.iter().all(|file| {
            file["path"].as_str().and_then(|path|fs::metadata(path).ok())
                .is_some_and(|meta|meta.is_file() && Some(meta.len()) == file["size"].as_u64())
        })) {return Some((id, config));}
    }
    None
}

#[cfg(test)]
#[test]
fn strata_profile_settings_can_open_without_llama_options() {
    let profile = "[strata]\nmodel = model.strata\n# nms-strata = {\"runConfig\":\"C:/test/run.json\",\"env\":{},\"options\":{}}\n";
    let (settings, _) = edit_settings(profile,"strata",None).unwrap();
    assert!(settings.strata.is_some());
    assert_eq!(settings.context,0);
    assert_eq!(settings.gpu_layers,"auto");
}

pub(crate) async fn register_strata(server_root: String, model: &Path, config: &Path) -> Result<String, String> {
    let _guard = OperationGuard::acquire()?;
    let root = Path::new(&server_root);
    let file = root.join("config/models.ini");
    let old = fs::read(&file).map_err(|_| "Profilkonfiguration nicht lesbar.")?;
    let text = std::str::from_utf8(&old).map_err(|_| "Profilkonfiguration ist nicht UTF-8.")?;
    let sections = crate::removal::sections(text)?;
    let base = format!("{}-strata", profile_base(&model.to_string_lossy()));
    let id = (1..=999).map(|suffix| if suffix == 1 {base.clone()} else {format!("{base}-{suffix}")})
        .find(|id| !sections.iter().any(|(name, _)| name.as_ref().is_some_and(|name|name.eq_ignore_ascii_case(id))))
        .ok_or("Keine freie Modell-ID gefunden.")?;
    let path = model.to_str().filter(|path| !path.contains(['\n','\r','#',';'])).ok_or("Ungültiger Modellpfad.")?.replace('\\', "/");
    let settings = serde_json::json!({"runConfig":config,"env":{},"options":{}});
    let updated = format!("{}\n\n[{id}]\nmodel = {path}\n# nms-strata = {settings}\nload-on-startup = false\n", text.trim_end());
    let owner = crate::ownership::check(server_root.clone()).await?;
    if let Some(conflict) = owner.conflict { return Err(conflict); }
    if owner.router {
        apply_local_profile_change(&server_root, &old, &updated, std::slice::from_ref(&id), &[], None).await?;
    } else {
        crate::bulk_planner::commit_config(&file, &old, updated.as_bytes())?;
    }
    Ok(id)
}

#[tauri::command]
pub async fn set_profile_settings(server_root:String,id:String,model_root:String,expected:ProfileSettings,settings:ProfileSettings)->Result<String,String>{
 let _guard=OperationGuard::acquire()?;
 let file=Path::new(&server_root).join("config/models.ini");let old=fs::read(&file).map_err(|_|"Profilkonfiguration nicht lesbar.")?;let text=std::str::from_utf8(&old).map_err(|_|"Profilkonfiguration ist nicht UTF-8.")?;
 let (actual,updated)=edit_settings(text,&id,Some(&settings))?;if actual!=expected{return Err("Die Einstellungen wurden zwischenzeitlich geändert. Bitte erneut öffnen.".into())}if actual==settings{return Ok("Keine Änderung erforderlich.".into())}
 let gpu=crate::gpu_runtime::read(Path::new(&server_root))?;
 if let Some(strata) = &settings.strata {
     let folder = dunce::canonicalize(Path::new(&server_root).join("strata/profiles"))
         .map_err(|_| "Der Strata-Profilordner fehlt.")?;
     let source = dunce::canonicalize(&strata.run_config).map_err(|_| "Strata-Konfiguration nicht gefunden.")?;
     if !source.starts_with(&folder) || !source.is_file() || !source.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
         return Err("Wähle eine JSON-Konfiguration innerhalb des NMS-Strata-Profilordners.".into());
     }
     if !gpu.managed() || gpu.mode() != crate::gpu_runtime::Mode::Single || !gpu.uses(crate::gpu_runtime::Backend::Cuda) {
         return Err("Strata benötigt in dieser Version den Einzel-GPU-Modus mit NVIDIA CUDA.".into());
     }
     let enable = |key| strata.server.get(key).and_then(serde_json::Value::as_bool) == Some(true);
     let drafting = strata.server.get("drafting").and_then(serde_json::Value::as_str);
     if drafting == Some("dflash2") && (strata.parallel.is_some_and(|slots| slots > 1) || enable("loop")) {
         return Err("DFlash2 benötigt bei diesem Profil eine Anfrage gleichzeitig und ausgeschalteten Strata Loop.".into());
     }
     if drafting == Some("dflash2") && strata.options.get("draft-conf").is_some_and(|value|
         !value.parse::<f64>().is_ok_and(|number| (0.0..=1.0).contains(&number))) {
         return Err("DFlash2-Mindestvertrauen muss zwischen 0 und 1 liegen.".into());
     }
     if strata.vision.as_deref().is_some_and(|value| value != "off")
         || enable("mtp") || matches!(drafting, Some("mtp"|"dflash2")) || enable("loop")
         || strata.server.contains_key("effort") || strata.server.contains_key("resource_profile") || enable("automatic_context") {
         let features = crate::strata_import::profile_features(Path::new(&server_root), &strata.run_config)?;
         if strata.vision.as_deref().is_some_and(|value| value != "off") && features["vision"] != true {
             return Err("Vision-Zusatzdatei fehlt oder wurde nicht zugeordnet.".into());
         }
         if matches!(strata.vision.as_deref(), Some("cpu" | "gpu")) && features["visionDevice"] != true {
             return Err("Das Vision-Gerät kann für dieses Strata-Profil nicht gewählt werden.".into());
         }
         if enable("automatic_context") && features["resourceProfiles"] != true {
             return Err("Die automatische Kontextwahl ist für dieses Strata-Profil nicht verfügbar.".into());
         }
         if (drafting == Some("mtp") || drafting.is_none() && enable("mtp")) && features["mtp"] != true {
             return Err("Keine vorbereitete MTP-Zusatzdatei zugeordnet.".into());
         }
         if drafting == Some("dflash2") && features["dflash2"] != true {
             return Err("DFlash2 benötigt eine passende Strata-Engine und ein vollständiges Draft-Paket im Modellordner.".into());
         }
         if strata.server.contains_key("resource_profile") && features["resourceProfiles"] != true {
             return Err("Ressourcen-Vorauswahlen sind für dieses Strata-Profil nicht verfügbar.".into());
         }
         if enable("loop") && features["loop"] != true {
             return Err("Keine vorbereitete Loop-Zusatzdatei zugeordnet.".into());
         }
         if strata.server.contains_key("effort") && features["effort"] != true {
             return Err("Dieses Strata-Profil unterstützt die Auswahl der Reasoning-Stufe nicht.".into());
         }
     }
 }

 if settings.gpu_slot != actual.gpu_slot && settings.gpu_slot.is_some_and(|slot|!gpu.active_slots().contains(&slot)) {
     return Err("Der gewählte GPU-Platz ist nicht eingerichtet.".into());
 }
 if settings.gpu_split!=actual.gpu_split {
     let selected=gpu.shared_slots();
     if settings.gpu_split.as_ref().is_some_and(|split| split.len()!=selected.len() || selected.iter().any(|slot|!split.contains_key(slot))) {
         return Err("Die GPU-Aufteilung passt nicht zur aktuellen Geräteauswahl.".into());
     }
 }
 crate::runtime_profile::validate_files(&model_root,&settings.tuning,&actual.tuning)?;
 if settings.ram_budget_mib != actual.ram_budget_mib && settings.ram_budget_mib.is_some() {
     crate::network_control::require_memory_estimator(&server_root)?;
 }
 if settings.save_prompt_cache == Some(true) && settings.save_prompt_cache != actual.save_prompt_cache
     && !crate::gpu_runtime::read(Path::new(&server_root))?.managed() {
     return Err("Die Cache-Sicherung benötigt eine verwaltete GPU-Laufzeit.".into());
 }
 validate_reasoning_change(actual.reasoning.as_deref(),settings.reasoning.as_deref())?;
 if settings.projector!=actual.projector {if let Some(p)=&settings.projector {let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner nicht lesbar.")?;let file=dunce::canonicalize(p).map_err(|_|"Vision-Zusatzdatei nicht lesbar.")?;if !file.starts_with(&root)||!file.is_file()||!file.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.to_ascii_lowercase().contains("mmproj")){return Err("Bitte eine mmproj-Datei innerhalb des Modellordners wählen.".into())}validate_gguf(&file.to_string_lossy())?;}}
 let ownership=crate::ownership::check(server_root.clone()).await?;
 if let Some(conflict)=ownership.conflict{return Err(conflict)}
 if !ownership.router {
     crate::bulk_planner::commit_config(&file,&old,updated.as_bytes())?;
     return Ok("Modelleinstellungen gespeichert. Sie gelten ab dem nächsten Serverstart.".into());
 }
 let result=apply_local_profile_change(&server_root,&old,&updated,&[id],&[],None).await?;
 if result.unloaded.is_empty() {
     Ok("Modelleinstellungen gespeichert.".into())
 } else {
     Ok("Modelleinstellungen gespeichert. Das Profil wurde entladen und verwendet beim nächsten Laden die neuen Werte.".into())
 }
}

#[derive(Deserialize)]
pub(crate) struct LocalProfileResult {
    unloaded: Vec<String>,
    pub(crate) retained: Vec<String>,
}

pub(crate) async fn apply_local_profile_change(
    root: &str,
    original: &[u8],
    updated: &str,
    ids: &[String],
    files: &[String],
    model_root: Option<&str>,
) -> Result<LocalProfileResult,String> {
    use sha2::{Digest,Sha256};
    let network=crate::network_control::read(root)?
        .ok_or("Gezielte Modelländerungen benötigen den aktuellen laufenden Nemory-Gateway.")?;
    crate::ownership::require_router(root).await?;
    let token=fs::read_to_string(Path::new(root).join("security/local-profile-control.token"))
        .map_err(|_|"Gezielte Modelländerungen benötigen den aktuellen laufenden Nemory-Gateway.")?;
    let token=token.trim();
    if token.len()!=64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Die lokale Modellverwaltung ist nicht erreichbar.".into());
    }
    let endpoint=format!("http://127.0.0.1:{}/nms/local/profile-files",network.internal_port);
    let response=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(90)).build().map_err(|_|"Die lokale Modellverwaltung ist nicht erreichbar.")?
        .post(endpoint).bearer_auth(token).json(&serde_json::json!({
            "expected": Sha256::digest(original).iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
            "updated":updated,"ids":ids,"files":files,"modelRoot":model_root,
        })).send().await.map_err(|_|"Die lokale Modelländerung konnte nicht bestätigt werden. Bitte aktualisieren.")?;
    let status=response.status();
    if status.as_u16()==404 {
        return Err("Gezielte Modelländerungen benötigen den aktuellen laufenden Nemory-Gateway.".into());
    }
    let body:serde_json::Value=response.json().await.map_err(|_|"Die lokale Modellverwaltung lieferte eine ungültige Antwort.")?;
    if !status.is_success() {
        return Err(body.pointer("/error/message").and_then(serde_json::Value::as_str)
            .unwrap_or("Die lokale Modelländerung konnte nicht übernommen werden.").into());
    }
    serde_json::from_value(body).map_err(|_|"Die lokale Modellverwaltung lieferte eine ungültige Antwort.".into())
}

pub(crate) fn appended(original:&str,id:&str,context:u32,file:&str,projector:Option<&str>)->Result<String,String>{
 if id.len()<3||id.len()>96||!id.chars().all(|c|c.is_ascii_alphanumeric()||"-_.".contains(c))||!id.chars().next().is_some_and(|c|c.is_ascii_alphanumeric()){return Err("Profil-ID: 3 bis 96 Zeichen, nur Buchstaben, Ziffern, Punkt, Bindestrich oder Unterstrich.".into())}
 if !(512..=131072).contains(&context){return Err("Kontextgröße muss zwischen 512 und 131072 liegen.".into())}
 if original.lines().filter_map(|l|l.trim().strip_prefix('[').and_then(|v|v.strip_suffix(']'))).any(|x|x.eq_ignore_ascii_case(id)){return Err("Diese Profil-ID existiert bereits.".into())}
 if file.contains(['\r','\n'])||!file.to_ascii_lowercase().ends_with(".gguf"){return Err("Ungültige Modelldatei.".into())}
  let lower=file.to_ascii_lowercase();let name=Path::new(&lower).file_name().and_then(|x|x.to_str()).unwrap_or("");
 if name.contains("mmproj"){return Err("Eine Vision-Zusatzdatei kann nicht allein als Modell verwendet werden.".into())}
 if external_weight_file(name){return Err("Externe GGUF-Gewichte benötigen ein Hauptmodell.".into())}
 if draft_model_file(name){return Err("Diese GGUF sieht nach einem Zusatzmodell für spekulative Dekodierung aus und kann nicht als eigenständiges Chatmodell eingerichtet werden.".into())}
 if auxiliary_gguf_file(file) {return Err("Diese Datei ist eine Zusatzdatei und kein eigenständiges Modell.".into())}
 if let Some(projector)=projector {if projector.contains(['\r','\n']){return Err("Ungültige Zusatzdatei.".into())}}
  let path=file.replace('\\',"/");let projector_line=projector.map(|p|format!("mmproj = {}\n",p.replace('\\',"/"))).unwrap_or_default();Ok(format!("{}\n\n[{}]\nmodel = {}\n{}ctx-size = {}\nparallel = 1\nn-gpu-layers = auto\njinja = true\nload-on-startup = false\n",original.trim_end(),id,path,projector_line,context))
}
pub(crate) fn validate_gguf(file:&str)->Result<(),String>{use std::io::Read;let mut magic=[0u8;4];fs::File::open(file).and_then(|mut f|f.read_exact(&mut magic)).map_err(|_|"GGUF-Datei nicht lesbar.")?;if &magic!=b"GGUF"{return Err("Zusatzdatei ist keine unterstützte GGUF-Datei.".into())}Ok(())}
pub(crate) fn validate_shards(file:&str)->Result<(),String>{
 if crate::model_package_recipe::ista_local(Path::new(file)) {
     return crate::model_package_recipe::check(Path::new(file));
 }
 let path=Path::new(file);let name=path.file_name().and_then(|n|n.to_str()).ok_or("Ungültiger Dateiname.")?;
 let Some(parts) = crate::model_package_recipe::split_parts(name)? else {return Ok(())};
 let parent = path.parent().ok_or("Modellordner fehlt.")?;
 let resolved_parent = dunce::canonicalize(parent).map_err(|_| "Modellordner nicht lesbar.")?;
 let total = parts.len() as u64;
 let mut tensor_count = None;
 for (index, part) in parts.into_iter().enumerate() {
     let file = parent.join(&part);
     if !file.is_file() {return Err(format!("Modell ist unvollständig: {part} fehlt."))}
     let file = dunce::canonicalize(file).map_err(|_| "Modellteil nicht lesbar.")?;
     if file.parent() != Some(resolved_parent.as_path()) {
         return Err("Ein Modellteil liegt außerhalb des Modellordners.".into());
     }
     validate_gguf(file.to_str().ok_or("Dateiname nicht lesbar.")?)?;
     if let Ok(Some([number, count, tensors])) = crate::gguf_metadata::split_identity(&file) {
         if number != index as u64 || count != total || tensor_count.is_some_and(|prior| prior != tensors) {
             return Err(format!("GGUF-Metadaten von {part} passen nicht zu den übrigen Modellteilen."));
         }
         tensor_count = Some(tensors);
     }
 }
 Ok(())
}
#[derive(Debug,PartialEq)]
pub(crate) enum AutoOutcome {Auxiliary,AwaitingParts,Ready(String)}
pub(crate) fn requires_external_weights(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
    name.split(['-', '_', '.']).collect::<Vec<_>>().windows(2).any(|parts| parts == ["no", "ple"])
}

pub(crate) fn external_weight_file(path: &str) -> bool {
    let mut parts = path.rsplit(['/', '\\']);
    let name = parts.next().unwrap_or(path).to_ascii_lowercase();
    let directory = parts.next().unwrap_or("").to_ascii_lowercase();
    !requires_external_weights(&name) && (matches!(directory.as_str(), "ple" | "engram" | "ngram" | "n-gram")
        || name.replace("n-gram", "ngram").split(['-', '_', '.']).any(|part| matches!(part,"ple"|"engram"|"ngram")))
}

pub(crate) fn external_gguf_file(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.ends_with(".gguf_file") && external_weight_file(&path)
}

fn draft_model_file(path: &str) -> bool {
    crate::model_package_recipe::file_role(path) == crate::model_package_recipe::FileRole::Draft
}

pub(crate) fn auxiliary_gguf_file(path: &str) -> bool {
    crate::model_package_recipe::file_role(path).is_auxiliary()
}

pub(crate) fn auto_candidate(file: &str) -> Result<Option<String>, String> {
    use crate::model_package_recipe::{FileRole, file_role, native_strata, split_main};
    if native_strata(file) || !matches!(file_role(file), FileRole::Main | FileRole::SplitPart) {
        return Ok(None);
    }
    Ok(Some(split_main(Path::new(file))?.map_or_else(
        || file.to_owned(), |path| path.to_string_lossy().into_owned(),
    )))
}
pub(crate) fn profile_base(file: &str) -> String {
    let stem = Path::new(file).file_stem().and_then(|name| name.to_str()).unwrap_or("modell").to_ascii_lowercase();
    let name = stem.rsplit_once("-of-").and_then(|(left, total)| {
        let (prefix, part) = left.rsplit_once('-')?;
        (total.len() == 5 && part.len() == 5 &&
            total.bytes().chain(part.bytes()).all(|byte| byte.is_ascii_digit())).then_some(prefix)
    }).unwrap_or(&stem);
    let name = name.rsplit_once(['-', '_']).and_then(|(prefix, suffix)| {
        let count = suffix.strip_suffix('k')?;
        (!count.is_empty() && count.bytes().all(|byte| byte.is_ascii_digit())).then_some(prefix)
    }).unwrap_or(name);
    let mut slug: String = name.chars().map(|ch| {
        if ch.is_ascii_alphanumeric() || "-_.".contains(ch) { ch } else { '-' }
    }).collect();
    slug.truncate(78);
    let slug = slug.trim_matches(['-', '_', '.']);
    if slug.len() < 3 {
        if slug.is_empty() { "modell".into() } else { format!("modell-{slug}") }
    } else {
        slug.to_owned()
    }
}
pub(crate) async fn auto_register(server_root:String,model_root:String,file:String,projector:Option<String>)->Result<AutoOutcome,String>{
 auto_register_package(server_root,model_root,file,projector,None,None).await
}
pub(crate) async fn auto_register_package(server_root:String,model_root:String,file:String,projector:Option<String>,shards:Option<String>,table:Option<String>)->Result<AutoOutcome,String>{
 let Some(candidate)=auto_candidate(&file)? else{return Ok(AutoOutcome::Auxiliary)};
 if !Path::new(&candidate).is_file(){return Ok(AutoOutcome::AwaitingParts)}
 if crate::model_package_recipe::local_file_role(Path::new(&candidate)).is_auxiliary() {return Ok(AutoOutcome::Auxiliary)}
 if table.is_none() {
     if let Err(e)=validate_shards(&candidate){
         if e.contains("unvollständig") && !crate::model_package_recipe::ista_local(Path::new(&candidate)) {
             return Ok(AutoOutcome::AwaitingParts)
         }
         return Err(e)
     }
 }
 let candidate=dunce::canonicalize(&candidate).map_err(|_|"Modelldatei nicht lesbar.")?.to_string_lossy().into_owned();
 let snapshot=server_snapshot(server_root.clone()).await?;let entries=snapshot["profiles"].as_array().ok_or("Serverprofil-Liste nicht verfügbar.")?;
 for p in entries.iter().filter(|profile| profile["runtime"] != "strata") {if let Some(path)=p["path"].as_str(){if let Ok(resolved)=dunce::canonicalize(path){if resolved.to_string_lossy().eq_ignore_ascii_case(&candidate){
  let id=p["id"].as_str().unwrap_or("").to_owned();
  if let Some(projector)=&projector {
   let actual=get_profile_settings(server_root.clone(),id.clone())?;
   let configured=actual.projector.as_deref().and_then(|path|dunce::canonicalize(path).ok());
   if configured.as_ref()!=dunce::canonicalize(projector).ok().as_ref() || configured.is_none() {
    return Err("Das Modell ist bereits vorhanden. Ordne die Vision-Zusatzdatei in den Modelleinstellungen zu.".into());
   }
  }
  let required_shards = if crate::model_package_recipe::ista_local(&resolved) {
      if let Some(selected)=table.as_deref() {
          let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner nicht lesbar.")?;
          let selected=dunce::canonicalize(selected).map_err(|_|"n-Gram-Datei nicht lesbar.")?;
          if !selected.starts_with(root) {return Err("Die PLE-Datei liegt außerhalb des Modellordners.".into())}
          let main=resolved.clone();
          tauri::async_runtime::spawn_blocking(move||crate::model_package_recipe::prepare(&main,Some(&selected)))
              .await.map_err(|_|"Paketprüfung konnte nicht abgeschlossen werden.")??;
      }
      shards.clone()
  } else if let Some(selected) = table.as_deref()
      && crate::model_package_recipe::split_main(&resolved)?.is_some() {
      let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner nicht lesbar.")?;
      let selected=dunce::canonicalize(selected).map_err(|_|"n-Gram-Datei nicht lesbar.")?;
      let main=resolved.clone();
      tauri::async_runtime::spawn_blocking(move||crate::model_package_recipe::prepare_detected_split(&root,&main,&selected))
          .await.map_err(|_| "Paketprüfung konnte nicht abgeschlossen werden.")??;
      None
  } else {
      let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner nicht lesbar.")?;
      crate::model_package_recipe::resolve_external_ple(&root, &resolved, shards.as_deref(),table.as_deref())?
  };
  if let Some(shards)=&required_shards {
   let actual=get_profile_settings(server_root.clone(),id.clone())?;
   if actual.tuning.get("extraShard").and_then(serde_json::Value::as_str)!=Some(shards) {
    return Err("Das Modell ist bereits vorhanden. Ordne die externen Gewichte in den Modelleinstellungen zu.".into());
   }
  }
  return Ok(AutoOutcome::Ready(id))
 }}}}
 let base=profile_base(&candidate);let mut id=base.clone();let mut suffix=2;
 while entries.iter().any(|p|p["id"].as_str().is_some_and(|v|v.eq_ignore_ascii_case(&id))){id=format!("{base}-{suffix}");suffix+=1;if suffix>999{return Err("Keine freie Modell-ID gefunden.".into())}}
 create_local_package(server_root,id.clone(),8192,model_root,candidate,projector,shards,table).await?;Ok(AutoOutcome::Ready(id))
}
#[tauri::command]
pub async fn add_local_model(server_root:String,model_root:String,model_file:String,projector:Option<String>,ngram_file:Option<String>)->Result<String,String>{
 hub::check_manual_chat(Path::new(&model_file))?;
 match auto_register_package(server_root,model_root,model_file,projector,None,ngram_file).await? {
  AutoOutcome::Auxiliary=>Err("Diese Datei ist eine Zusatzdatei und kein eigenständiges Modell.".into()),
  AutoOutcome::AwaitingParts=>Err("Das mehrteilige Modell ist noch unvollständig.".into()),
  AutoOutcome::Ready(id)=>Ok(format!("Modell hinzugefügt. API-Modell-ID: {id}")),
 }
}
#[tauri::command]
pub async fn create_download_profile(server_root:String,id:String,context:u32)->Result<String,String>{
 let model=hub::completed_file()?;create_profile(server_root,id,context,model,None,None,None,None).await
}
#[tauri::command]
pub async fn create_local_profile(server_root:String,id:String,context:u32,model_root:String,model_file:String,projector:Option<String>)->Result<String,String>{
 create_local_package(server_root,id,context,model_root,model_file,projector,None,None).await
}
async fn create_local_package(server_root:String,id:String,context:u32,model_root:String,model_file:String,projector:Option<String>,shards:Option<String>,table:Option<String>)->Result<String,String>{
 let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner nicht lesbar.")?;let file=dunce::canonicalize(&model_file).map_err(|_|"Modelldatei nicht lesbar.")?;
 if !file.starts_with(&root)||!file.is_file(){return Err("Die Modelldatei liegt nicht im gewählten Modellordner.".into())}
 if crate::model_package_recipe::local_file_role(&file).is_auxiliary(){return Err("Diese Datei ist eine Zusatzdatei und kein eigenständiges Modell.".into())}
 hub::check_manual_chat(&file)?;
 let projector=match projector {Some(p) if !p.is_empty()=>{let value=dunce::canonicalize(p).map_err(|_|"Zusatzdatei nicht lesbar.")?;if !value.starts_with(&root)||!value.is_file(){return Err("Die Zusatzdatei liegt nicht im gewählten Modellordner.".into())}if !value.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.to_ascii_lowercase().contains("mmproj")){return Err("Bitte eine mmproj-Zusatzdatei wählen.".into())}Some(value.to_string_lossy().into_owned())},_=>None};
 let (shards,table) = if crate::model_package_recipe::ista_local(&file) {
     (shards,table)
 } else if let Some(selected) = table.as_deref()
     && crate::model_package_recipe::split_main(&file)?.is_some() {
     let selected=dunce::canonicalize(selected).map_err(|_|"n-Gram-Datei nicht lesbar.")?;
     let main=file.clone();
     let root_for_split=root.clone();
     tauri::async_runtime::spawn_blocking(move||crate::model_package_recipe::prepare_detected_split(&root_for_split,&main,&selected))
         .await.map_err(|_| "Paketprüfung konnte nicht abgeschlossen werden.")??;
     (None,None)
 } else {
     let resolved = crate::model_package_recipe::resolve_external_ple(&root,&file,shards.as_deref(),table.as_deref())?;
     if resolved.is_none() && requires_external_weights(&file.to_string_lossy()) {
         return Err("Dieses Modell benötigt eine externe PLE-GGUF-Datei.".into());
     }
     (resolved,None)
 };
 if let Some(shards)=&shards {
     let tuning=crate::runtime_profile::Tuning::from([("extraShard".into(), serde_json::Value::String(shards.clone()))]);
     crate::runtime_profile::validate(&tuning,None)?;
     crate::runtime_profile::validate_files(&model_root,&tuning,&Default::default())?;
 }
 let table = table.map(|table| {
     let candidate = dunce::canonicalize(table).map_err(|_| "n-Gram-Datei nicht lesbar.")?;
     if !candidate.starts_with(&root) || !candidate.is_file()
         || !crate::model_package_recipe::ista_local(&file) {
         return Err("Wähle eine passende n-Gram-Datei innerhalb des Modellordners.");
     }
     Ok(candidate)
 }).transpose()?;
 create_profile(server_root,id,context,file.to_string_lossy().into_owned(),projector,shards,table,None).await
}
pub(crate) async fn ensure_idle(root:&str)->Result<(),String>{
 crate::ownership::require_router(root).await?;
 let port=crate::network_control::read(root)?.as_ref().map(|n|n.internal_port).unwrap_or(11111);let base=format!("http://127.0.0.1:{port}");let client=crate::client()?;let token=crate::key(root);
 for _ in 0..60 {
  let models=crate::get_json(&client,&format!("{base}/v1/models"),&token).await.map_err(|_|"Serverstatus nicht verfügbar. Bitte den Server starten und erneut versuchen.")?;
  let mut busy=false;
  for model in models["data"].as_array().ok_or("Modellstatus unbekannt.")? {
   let status=model.pointer("/status/value").and_then(serde_json::Value::as_str).unwrap_or("unknown");
   if status=="loading"||status=="unloading" {busy=true;break}
   if status=="loaded" {let id=model["id"].as_str().ok_or("Profil-ID unbekannt.")?;let mut url=reqwest::Url::parse(&format!("{base}/slots")).map_err(|_|"Serveradresse ungültig.")?;url.query_pairs_mut().append_pair("model",id).append_pair("autoload","false");
    let slots=match crate::get_json(&client,url.as_str(),&token).await {Ok(s)=>s,Err(_)=>{busy=true;break}};
    if slots.as_array().ok_or("Der Belegungsstatus ist unbekannt.")?.iter().any(|s|s.get("is_processing").and_then(serde_json::Value::as_bool)!=Some(false)){busy=true;break}
   }
  }
  if !busy{return Ok(())}tokio::time::sleep(Duration::from_millis(500)).await;
 }
 Err("Der Server bearbeitet noch Anfragen oder lädt ein Modell. Bitte später erneut versuchen.".into())
}

pub(crate) async fn create_registry_profile(
    server_root: String, main: PathBuf, projector: Option<PathBuf>,
    ple: Option<PathBuf>, draft: Option<PathBuf>,
) -> Result<String, String> {
    let path_value = |path: PathBuf| -> Result<String, String> {
        let path = path.to_str().ok_or("Dateipfad ist nicht UTF-8.")?.replace('\\', "/");
        if path.contains(['\n', '\r', ',', ';', '#']) {
            return Err("Dateipfad kann nicht sicher im Profil gespeichert werden.".into());
        }
        Ok(path)
    };
    let model = path_value(main.clone())?;
    let projector = projector.map(path_value).transpose()?;
    let draft = draft.map(path_value).transpose()?;
    let (shards, table) = if crate::model_package_recipe::ista_local(&main) {
        (None, ple)
    } else {
        (ple.map(path_value).transpose()?, None)
    };
    let snapshot = server_snapshot(server_root.clone()).await?;
    let entries = snapshot["profiles"].as_array().ok_or("Serverprofil-Liste nicht verfügbar.")?;
    for profile in entries.iter().filter(|profile| profile["runtime"] != "strata") {
        if profile["path"].as_str().and_then(|path| dunce::canonicalize(path).ok()).as_ref() != Some(&main) {
            continue;
        }
        let Some(id) = profile["id"].as_str() else { continue };
        let settings = get_profile_settings(server_root.clone(), id.to_owned())?;
        let tuning_path = |key| settings.tuning.get(key).and_then(serde_json::Value::as_str);
        if settings.projector.as_deref() == projector.as_deref()
            && tuning_path("extraShard") == shards.as_deref()
            && tuning_path("draftModel") == draft.as_deref()
            && table.is_none()
        {
            return Ok(id.to_owned());
        }
    }
    let base = profile_base(&model);
    let id = (1..=999).map(|suffix| if suffix == 1 { base.clone() } else { format!("{base}-{suffix}") })
        .find(|candidate| !entries.iter().any(|entry| entry["id"].as_str().is_some_and(|id| id.eq_ignore_ascii_case(candidate))))
        .ok_or("Keine freie Modell-ID gefunden.")?;
    create_profile(server_root, id.clone(), 8192, model, projector, shards, table, draft).await?;
    Ok(id)
}

async fn create_profile(server_root:String,id:String,context:u32,model:String,projector:Option<String>,shards:Option<String>,table:Option<PathBuf>,draft:Option<String>)->Result<String,String>{
 let _guard=OperationGuard::acquire()?;
 if !Path::new(&model).is_file(){return Err("Die Modelldatei wurde nicht gefunden.".into())}
 if table.is_none() { validate_shards(&model)?; }
 hub::check_manual_chat(Path::new(&model))?;
 if let Some(ref path)=projector {validate_gguf(path)?;}
 validate_gguf(&model).map_err(|_|"Die Modelldatei ist keine lesbare GGUF-Datei.")?;
 if crate::model_package_recipe::ista_local(Path::new(&model)) {
     let path = PathBuf::from(&model);
     tauri::async_runtime::spawn_blocking(move || crate::model_package_recipe::prepare(&path, table.as_deref()))
         .await.map_err(|_| "Paketprüfung konnte nicht abgeschlossen werden.")??;
 }

 let root=Path::new(&server_root);
 let file=root.join("config/models.ini");
 let old=fs::read(&file).map_err(|_|"Profilkonfiguration nicht lesbar.")?;
 let text=std::str::from_utf8(&old).map_err(|_|"Profilkonfiguration ist nicht UTF-8.")?;
 let mut updated=appended(text,&id,context,&model,projector.as_deref())?;
 if let Some(shards)=shards {
     updated.push_str(&format!("shard = {}\n",shards.replace('\\',"/")));
 }
 if let Some(draft)=draft {
     validate_gguf(&draft)?;
     updated.push_str(&format!("spec-type = draft-simple\nspec-draft-model = {draft}\n"));
 }
 let ownership=crate::ownership::check(server_root.clone()).await?;
 if let Some(conflict)=ownership.conflict{return Err(conflict)}
 if ownership.router && crate::gpu_runtime::read(root)?.managed() {
     apply_local_profile_change(&server_root,&old,&updated,std::slice::from_ref(&id),&[],None).await?;
 } else {
     crate::bulk_planner::commit_config(&file,&old,updated.as_bytes())?;
     if !ownership.router {
         return Ok(format!("Profil {id} ist gespeichert und nach dem nächsten Serverstart verfügbar."));
     }
     crate::bulk_planner::reload_added_profiles(&server_root,std::slice::from_ref(&id)).await?;
 }
 Ok(format!("Profil {id} ist angelegt und über die Modell-API verfügbar."))
}

#[cfg(test)] mod tests {use super::*;#[test]fn validates_and_preserves_existing_profiles(){let original="[existing]\nmodel = D:/x.gguf\n";let result=appended(original,"new-8k",8192,"D:/Models/a.gguf",None).unwrap();assert!(result.contains("[existing]"));assert!(result.contains("[new-8k]"));assert!(appended(original,"existing",8192,"D:/x.gguf",None).is_err());assert!(appended(original,"bad]id",8192,"D:/x.gguf",None).is_err());assert!(appended(original,"ok-id",8192,"D:/mmproj.gguf",None).is_err());assert!(appended(original,"ok-id",8192,"D:/eagle3-gpt-oss-20b-BF16.gguf",None).is_err());assert!(appended(original,"ok-id",8192,"D:/split-00001-of-00002.gguf",None).is_ok());}}#[cfg(test)] mod shard_tests {
 use super::*;
 use serde_json::json;
 #[test]
 fn cannot_register_a_dflash_drafter_as_a_chat_profile() {
  let draft = "D:/models/MTP/dflash-Qwen4-35B-A3B-Q4_K_M.gguf";
  assert!(appended("version = 1", "draft-8k", 8192, draft, None).is_err());
 }
 #[test] fn automatic_selection_excludes_auxiliary_and_maps_shards(){
  assert_eq!(auto_candidate("D:/m/eagle3-model.gguf").unwrap(),None);assert_eq!(auto_candidate("D:/m/mmproj-model.gguf").unwrap(),None);
  assert!(auto_candidate("D:/m/model-00002-of-00003.gguf").unwrap().unwrap().ends_with("model-00001-of-00003.gguf"));
  assert_eq!(profile_base("D:/m/Qwen2.5-0.5B-Instruct-Q4_K_M.gguf"),"qwen2.5-0.5b-instruct-q4_k_m");
  assert_eq!(profile_base("D:/m/Qwen3.8-27B-UD-IQ3_S.gguf"),"qwen3.8-27b-ud-iq3_s");
  assert_eq!(profile_base("D:/m/Qwen3.8-27B-Q4_K_M-8K-00001-of-00002.gguf"),"qwen3.8-27b-q4_k_m");
  assert_eq!(profile_base("D:/m/A.gguf"),"modell-a");
 }
 #[test] fn requires_all_shards_and_rejects_a_later_shard(){
  let dir=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("shard-test-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&dir).unwrap();
  struct Cleanup(std::path::PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(dir.clone());
  let first=dir.join("model-00001-of-00002.gguf");let second=dir.join("model-00002-of-00002.gguf");fs::write(&first,b"GGUFtest").unwrap();assert!(validate_shards(first.to_str().unwrap()).is_err());fs::write(&second,b"GGUFtest").unwrap();assert!(validate_shards(first.to_str().unwrap()).is_ok());assert!(validate_shards(second.to_str().unwrap()).is_err());
 }
 #[test] fn records_selected_projector_without_claiming_vision_support(){let r=appended("[old]\nmodel = x", "new-model",8192,"D:/model.gguf",Some("D:/mmproj.gguf")).unwrap();assert!(r.contains("mmproj = D:/mmproj.gguf"));}
 #[test] fn edits_only_selected_profile_and_checks_values(){
  let input="version = 1\r\n[a-model]\r\nmodel = x\r\nctx-size = 8192 # keep\r\nn-gpu-layers = 99\r\n\r\n[b-model]\r\nctx-size = 16384\r\nn-gpu-layers = 99\r\n";
  let next=ProfileSettings{context:4096,gpu_layers:"auto".into(),..Default::default()};let (old,out)=edit_settings(input,"a-model",Some(&next)).unwrap();assert_eq!(old,ProfileSettings{context:8192,gpu_layers:"99".into(),..Default::default()});assert!(out.contains("ctx-size = 4096 # keep\r\nn-gpu-layers = auto"));assert!(out.ends_with("[b-model]\r\nctx-size = 16384\r\nn-gpu-layers = 99\r\n"));
  assert!(edit_settings(input,"missing",Some(&next)).is_err());assert!(edit_settings(input,"a-model",Some(&ProfileSettings{context:10,gpu_layers:"99".into(),..Default::default()})).is_err());assert!(edit_settings(input,"a-model",Some(&ProfileSettings{context:4096,gpu_layers:"99\nmodel = unsafe".into(),..Default::default()})).is_err());assert!(edit_settings("[a-model]\nctx-size = 8192\nctx-size = 1024\nn-gpu-layers = 99\n","a-model",None).is_err());
 }
 #[test]
 fn runtime_settings_round_trip_without_changing_other_profiles() {
     let config="[test-model]\nctx-size = 8192\nn-gpu-layers = auto\n[second]\nctx-size = 4096\nn-gpu-layers = all\n";
     let mut settings=edit_settings(config,"test-model",None).unwrap().0;
     settings.tuning=serde_json::from_value(serde_json::json!({
         "cpuMoeLayers":4,"expertCacheMiB":256,"expertCacheCpuShare":0.25,
         "batchSize":256,"microBatchSize":128,"lazyMode":"on",
         "extraShard":"D:/Models/model-ple.gguf","speculativeType":"draft-mtp"
     })).unwrap();
     settings.load_mode=Some("mmap".into());
     let (_,updated)=edit_settings(config,"test-model",Some(&settings)).unwrap();
     assert_eq!(edit_settings(&updated,"test-model",None).unwrap().0,settings);
     assert!(updated.ends_with("[second]\nctx-size = 4096\nn-gpu-layers = all\n"));
     settings.tuning.insert("microBatchSize".into(),serde_json::json!(512));
     assert!(edit_settings(config,"test-model",Some(&settings)).is_err());
 }
 #[test]
 fn strata_profile_round_trip_keeps_llama_values_and_preserves_comment_characters() {
     let input = "[test-model]\nctx-size = 8192\nn-gpu-layers = auto\n";
     let (old, _) = edit_settings(input, "test-model", None).unwrap();
     let mut settings = old.clone();
     settings.strata = Some(StrataSettings {
         run_config: "D:/NMS/strata/profiles/model #1.json".into(),
         context: Some(4096),
         parallel: Some(1),
         vision: None,
         env: std::collections::BTreeMap::from([("STRATA_EXAMPLE".into(),"value;#".into())]),
         options: Default::default(),
         server: std::collections::BTreeMap::from([("mtp".into(), serde_json::Value::Bool(false))]),
     });
     let (_, text) = edit_settings(input, "test-model", Some(&settings)).unwrap();
     assert_eq!(edit_settings(&text, "test-model", None).unwrap().0, settings);
     let (_, reset) = edit_settings(&text, "test-model", Some(&old)).unwrap();
     assert!(!reset.contains("# nms-strata"));
 }
 #[test] fn model_defaults_round_trip_and_preserve_other_profiles(){
  let text="version = 1\n[first-model]\nmodel = D:/first.gguf\nctx-size = 8192\nn-gpu-layers = 99\nreasoning-format = deepseek\n[other-model]\nctx-size = 16384\nn-gpu-layers = 99\n";
  let initial=edit_settings(text,"first-model",None).unwrap().0;let changed=ProfileSettings{context:4096,gpu_layers:"auto".into(),temperature:Some(0.3),max_tokens:Some(80),reasoning:Some("off".into()),flash_attention:Some("auto".into()),projector:Some("D:/models/mmproj.gguf".into()),
    top_p: Some(0.9), top_k: Some(25), min_p: Some(0.06), repeat_penalty: Some(1.12), seed: Some(42),
    cache_type_k: Some("q8_0".into()), cache_type_v: Some("q8_0".into()), ..Default::default()};
  let (_,updated)=edit_settings(text,"first-model",Some(&changed)).unwrap();assert_eq!(edit_settings(&updated,"first-model",None).unwrap().0,changed);assert!(updated.contains("reasoning-format = deepseek"));assert!(updated.ends_with("[other-model]\nctx-size = 16384\nn-gpu-layers = 99\n"));
  let reset=ProfileSettings{context:0,gpu_layers:"auto".into(),..Default::default()};let (_,reset_text)=edit_settings(&updated,"first-model",Some(&reset)).unwrap();let read=edit_settings(&reset_text,"first-model",None).unwrap().0;assert_eq!(read,reset);assert!(reset_text.contains("reasoning-format = deepseek"));assert!(reset_text.contains("[other-model]\nctx-size = 16384"));assert_ne!(initial,changed);
  let invalid=ProfileSettings{projector:Some("D:/mmproj.gguf\nmodel = bad".into()),..changed.clone()};assert!(edit_settings(text,"first-model",Some(&invalid)).is_err());
  let alias="[first-model]\nctx-size = 8192\nn-gpu-layers = 99\ntemperature = 0.4\n";assert_eq!(edit_settings(alias,"first-model",None).unwrap().0.temperature,Some(0.4));assert!(edit_settings(&format!("{alias}temp = 0.5\n"),"first-model",None).is_err());
 }
 #[test]
 fn memory_settings_round_trip_and_legacy_multi_gpu_target_is_preserved() {
     let original = "[my-model]\nctx-size = 8192\nn-gpu-layers = 99\nfit = off\n";
     let before = edit_settings(original, "my-model", None).unwrap().0;
     let manual = ProfileSettings {
         gpu_layers: "auto".into(), fit_target_mib: Some(1536), ram_budget_mib: Some(4096),
         prompt_cache_mib: Some(8192), save_prompt_cache: Some(true), prompt_cache_disk_mib: Some(512),
         load_mode: Some("mmap".into()), ..before.clone()
     };
     let (_, updated) = edit_settings(original, "my-model", Some(&manual)).unwrap();
     assert_eq!(edit_settings(&updated, "my-model", None).unwrap().0, manual);
     assert!(updated.contains("fit = on"));
     assert!(updated.contains("# nms-ram-budget-mib = 4096"));
     assert!(updated.contains("load-mode = mmap"));
     assert!(updated.contains("cache-ram = 8192"));
     assert!(updated.contains("# nms-save-prompt-cache = true"));
     assert!(updated.contains("# nms-prompt-cache-limit-mib = 512"));
     let (_, reset) = edit_settings(&updated, "my-model", Some(&before)).unwrap();
     assert!(!reset.contains("nms-ram-budget-mib"));
     assert!(!reset.contains("load-mode"));
     assert!(!reset.contains("fit-target"));
     assert!(!reset.contains("cache-ram =") && !reset.contains("# nms-save-prompt-cache") && !reset.contains("# nms-prompt-cache-limit-mib"));
     let legacy = format!("{original}fit-target = 4096,2048\n");
     let mut desired = edit_settings(&legacy, "my-model", None).unwrap().0;
     desired.temperature = Some(0.25);
     assert!(edit_settings(&legacy,"my-model",Some(&desired)).unwrap().1.contains("fit-target = 4096,2048"));
 }
 #[test]
 fn rejects_invalid_sampling_and_preserves_existing_custom_cache() {
     let text = "[test-model]\nctx-size = 8192\nn-gpu-layers = auto\ncache-type-k = q4_0\ncache-type-v = f16\n";
     let (existing, _) = edit_settings(text, "test-model", None).unwrap();
     let updated = ProfileSettings { temperature: Some(0.4), ..existing.clone() };
     let (_, result) = edit_settings(text, "test-model", Some(&updated)).unwrap();
     assert!(result.contains("cache-type-k = q4_0\ncache-type-v = f16"));
     let bad_top_p = ProfileSettings { top_p: Some(1.5), ..existing.clone() };
     assert!(edit_settings(text, "test-model", Some(&bad_top_p)).is_err());
     let incompatible = ProfileSettings { cache_type_k: Some("q8_0".into()), cache_type_v: Some("q8_0".into()),
         flash_attention: Some("off".into()), ..existing };
     assert!(edit_settings(text, "test-model", Some(&incompatible)).unwrap_err().contains("Flash Attention"));
 }
 #[test] fn preserves_existing_reasoning_but_rejects_new_forced_modes(){assert!(validate_reasoning_change(None,Some("off")).is_err());assert!(validate_reasoning_change(Some("auto"),Some("on")).is_err());assert!(validate_reasoning_change(Some("off"),Some("off")).is_ok());assert!(validate_reasoning_change(Some("off"),Some("auto")).is_ok());assert!(validate_reasoning_change(None,None).is_ok());}
 #[test] #[ignore="starts an isolated CPU-only llama server on port 12763 and removes only its temporary test directory"]
 fn isolated_settings_save_response_override_and_reset(){
  let port=12763;let probe=std::net::TcpListener::bind(("127.0.0.1",port)).expect("isolated test port already in use");drop(probe);
  let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let dir=base.join(format!("isolated-modal-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(dir.join("config")).unwrap();assert_eq!(dir.parent().unwrap(),base);
  struct Cleanup(std::path::PathBuf);impl Drop for Cleanup{fn drop(&mut self){let root=self.0.to_string_lossy().into_owned();let _=crate::launcher(&root,"stop");let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");if let (Ok(base),Ok(dir))=(dunce::canonicalize(base),dunce::canonicalize(&self.0)){if dir.parent()==Some(base.as_path())&&dir.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.starts_with("isolated-modal-")){let _=fs::remove_dir_all(dir);}}}}let _cleanup=Cleanup(dir.clone());
  fs::write(dir.join("config/api-network.json"),json!({"localEnabled":false,"lanEnabled":false,"lanAddress":"127.0.0.1","httpPort":12761,"httpsPort":12762,"internalPort":port}).to_string()).unwrap();
  fs::write(dir.join("config/server-access.json"),r#"{"apiKeyEnabled":false}"#).unwrap();
  fs::write(dir.join("config/models.ini"),format!("version = 1\n[isolated-qwen]\nmodel = {}\nctx-size = 1024\nn-gpu-layers = 0\nparallel = 1\njinja = true\nload-on-startup = false\n", Path::new(crate::test_paths::MODELS.as_str()).join("Qwen/Qwen2.5-0.5B-Instruct-GGUF/qwen2.5-0.5b-instruct-q4_k_m.gguf").display())).unwrap();
  let script=r#"param([string]$Action)
$ErrorActionPreference='Stop'
$pidFile=Join-Path $PSScriptRoot 'config\router.pid'
if($Action -eq 'stop') { if(Test-Path -LiteralPath $pidFile) { $testPid=[int](Get-Content -LiteralPath $pidFile -Raw); $p=Get-CimInstance Win32_Process -Filter "ProcessId=$testPid"; if($p -and $p.CommandLine.Contains($PSScriptRoot) -and $p.Name -eq 'llama-server.exe') {Stop-Process -Id $testPid -Force; Wait-Process -Id $testPid -ErrorAction SilentlyContinue -Timeout 10}; Remove-Item -LiteralPath $pidFile -Force }; exit 0 }
$ini=Join-Path $PSScriptRoot 'config\models.ini'
$args=@('--host','127.0.0.1','--port','12763','--models-preset',('"'+$ini+'"'),'--models-max','1','--no-webui')
$p=Start-Process -FilePath (Join-Path $env:NMS_TEST_SERVER_ROOT 'bin\llama-server.exe') -ArgumentList $args -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $PSScriptRoot 'router-out.log') -RedirectStandardError (Join-Path $PSScriptRoot 'router-error.log')
Set-Content -LiteralPath $pidFile -Value $p.Id
for($i=0;$i -lt 120;$i++){try {$r=Invoke-WebRequest -Uri 'http://127.0.0.1:12763/health' -TimeoutSec 1 -UseBasicParsing;if($r.StatusCode -eq 200){exit 0}}catch{}; Start-Sleep -Milliseconds 250};exit 1
"#;fs::write(dir.join("launcher.ps1"),script).unwrap();let root=dir.to_string_lossy().into_owned();crate::launcher(&root,"start").unwrap();
  tauri::async_runtime::block_on(async{
   let id="isolated-qwen".to_owned();let before=get_profile_settings(root.clone(),id.clone()).unwrap();let changed=ProfileSettings{context:1024,gpu_layers:"0".into(),temperature:Some(0.2),max_tokens:Some(8),reasoning:Some("auto".into()),flash_attention:Some("off".into()),projector:None,..Default::default()};
   set_profile_settings(root.clone(),id.clone(),crate::test_paths::MODELS.as_str().into(),before,changed.clone()).await.unwrap();let c=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(90)).build().unwrap();let messages=json!([{"role":"user","content":"Count from 1 to 30 in order, then stop."}]);
   let response=c.post("http://127.0.0.1:12763/v1/chat/completions").json(&json!({"model":id,"messages":messages})).send().await.unwrap();assert!(response.status().is_success());let first:serde_json::Value=response.json().await.unwrap();assert!(first["usage"]["completion_tokens"].as_u64().unwrap()<=8);
   let response=c.post("http://127.0.0.1:12763/v1/chat/completions").json(&json!({"model":id,"messages":messages,"max_tokens":20,"temperature":0})).send().await.unwrap();assert!(response.status().is_success());let second:serde_json::Value=response.json().await.unwrap();assert!(second["usage"]["completion_tokens"].as_u64().unwrap()>8,"{second}");
   let reset=ProfileSettings{context:0,gpu_layers:"auto".into(),..Default::default()};set_profile_settings(root.clone(),id.clone(),crate::test_paths::MODELS.as_str().into(),changed,reset.clone()).await.unwrap();assert_eq!(get_profile_settings(root,id).unwrap(),reset);
  });
 }
 #[test] #[ignore="temporarily changes a test model profile and restarts the live server; restores the original configuration"]
 fn live_profile_settings_are_applied_and_restore_original(){
  let root=crate::test_paths::SERVER.as_str().to_owned();let id="qwen2.5-0.5b-instruct-q4_k_m-8k".to_owned();let path=Path::new(&root).join("config/models.ini");let old=fs::read(&path).unwrap();let before=get_profile_settings(root.clone(),id.clone()).unwrap();
  struct Restore{root:String,path:std::path::PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}let restore=Restore{root:root.clone(),path:path.clone(),bytes:old.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let settings=ProfileSettings{context:4096,gpu_layers:before.gpu_layers.clone(),temperature:Some(0.2),max_tokens:Some(8),reasoning:Some("auto".into()),flash_attention:Some("off".into()),..before.clone()};assert_ne!(before,settings);set_profile_settings(root.clone(),id.clone(),crate::test_paths::MODELS.as_str().into(),before.clone(),settings.clone()).await.unwrap();assert_eq!(get_profile_settings(root.clone(),id.clone()).unwrap(),settings);
   let s=crate::server_snapshot(root.clone()).await.unwrap();let p=s["profiles"].as_array().unwrap().iter().find(|v|v["id"]==id).unwrap();assert_eq!(p["configuredContext"],4096);assert_eq!(p["gpuLayers"],settings.gpu_layers);
   let mut requested=false;for _ in 0..120{match crate::model_action(root.clone(),id.clone(),"load".into(),None).await{Ok(_)=>{requested=true;break},Err(e) if e.contains("bearbeitet gerade")||e.contains("noch nicht abgeschlossen")=>tokio::time::sleep(Duration::from_secs(1)).await,Err(e)=>panic!("{e}")}}assert!(requested);
   let mut loaded=false;for _ in 0..120{let s=crate::server_snapshot(root.clone()).await.unwrap();if s["profiles"].as_array().unwrap().iter().any(|p|p["id"]==id&&p["state"]=="loaded"&&p["loadedContext"]==4096){loaded=true;break}tokio::time::sleep(Duration::from_millis(300)).await;}assert!(loaded,"Profil wurde nicht mit neuem Kontext geladen");
   let c=crate::client().unwrap();let props=crate::get_json(&c,&format!("http://127.0.0.1:11113/props?model={id}&autoload=false"),&None).await.unwrap();let params=&props["default_generation_settings"]["params"];assert!((params["temperature"].as_f64().unwrap()-0.2).abs()<0.001);eprintln!("Reported limits: n_predict={} max_tokens={}",params["n_predict"],params["max_tokens"]);
   let messages=json!([{"role":"user","content":"Count from 1 to 30 in order, then stop."}]);let send=|body:serde_json::Value|c.post("http://127.0.0.1:11113/v1/chat/completions").timeout(Duration::from_secs(90)).json(&body).send();
   let response=send(json!({"model":id,"messages":messages})).await.unwrap();assert!(response.status().is_success());let first:serde_json::Value=response.json().await.unwrap();eprintln!("Default completion tokens: {}",first["usage"]["completion_tokens"]);assert!(first["usage"]["completion_tokens"].as_u64().unwrap()<=8);
   let response=send(json!({"model":id,"messages":messages,"max_tokens":20,"temperature":0})).await.unwrap();assert!(response.status().is_success());let second:serde_json::Value=response.json().await.unwrap();assert!(second["usage"]["completion_tokens"].as_u64().unwrap()>8,"request did not exceed default: {second}");
   let reset=ProfileSettings{context:0,gpu_layers:"auto".into(),projector:settings.projector.clone(),..Default::default()};set_profile_settings(root.clone(),id.clone(),crate::test_paths::MODELS.as_str().into(),settings,reset.clone()).await.unwrap();assert_eq!(get_profile_settings(root.clone(),id.clone()).unwrap(),reset);
  }));drop(restore);assert_eq!(fs::read(path).unwrap(),old);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
 #[test] #[ignore="documents how a forced template setting blocks reasoning requests and restores the live server"]
 fn live_template_thinking_false_blocks_reasoning_override(){
  let root=crate::test_paths::SERVER.as_str().to_owned();let id="qwen3.8-27b-8k".to_owned();let path=Path::new(&root).join("config/models.ini");let old=fs::read(&path).unwrap();let text=std::str::from_utf8(&old).unwrap();let needle="[qwen3.8-27b-8k]";assert_eq!(text.matches(needle).count(),1);let edited=text.replacen(needle,&format!("{needle}\nchat-template-kwargs = {{\"enable_thinking\":false}}"),1);
  struct Restore{root:String,path:std::path::PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}let restore=Restore{root:root.clone(),path:path.clone(),bytes:old.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   ensure_idle(&root).await.unwrap();crate::launcher(&root,"stop").unwrap();fs::write(&path,edited).unwrap();crate::launcher(&root,"start").unwrap();
   let mut ready=false;for _ in 0..120{if let Ok(s)=crate::server_snapshot(root.clone()).await{if s["profiles"].as_array().unwrap().iter().any(|p|p["id"]==id&&p["state"]=="loaded"){ready=true;break}}tokio::time::sleep(Duration::from_millis(500)).await}assert!(ready);
   let c=crate::client().unwrap();let messages=json!([{"role":"user","content":"Compute 17 times 19 carefully."}]);let send=|body:serde_json::Value|c.post("http://127.0.0.1:11113/v1/chat/completions").timeout(Duration::from_secs(120)).json(&body).send();
   let first=send(json!({"model":id,"messages":messages,"max_tokens":128})).await.unwrap();let status=first.status();let a:serde_json::Value=first.json().await.unwrap();assert!(status.is_success(),"default request: {a}");assert!(a.pointer("/choices/0/message/reasoning_content").and_then(serde_json::Value::as_str).is_none_or(|s|s.is_empty()),"default none did not work: {a}");
   let second=send(json!({"model":id,"messages":messages,"reasoning_effort":"low","max_tokens":128})).await.unwrap();assert!(second.status().is_success());let b:serde_json::Value=second.json().await.unwrap();assert!(b.pointer("/choices/0/message/reasoning_content").and_then(serde_json::Value::as_str).is_none_or(|s|s.is_empty()),"unexpected reasoning override: {b}");
  }));drop(restore);assert_eq!(fs::read(path).unwrap(),old);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
 #[test] #[ignore="tests automatic reasoning with per-request on/off and restores the live server"]
 fn live_automatic_reasoning_allows_nemory_selection(){
  let root=crate::test_paths::SERVER.as_str().to_owned();let id="qwen3.8-27b-8k".to_owned();let path=Path::new(&root).join("config/models.ini");let old=fs::read(&path).unwrap();let before=get_profile_settings(root.clone(),id.clone()).unwrap();
  struct Restore{root:String,path:std::path::PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}let restore=Restore{root:root.clone(),path:path.clone(),bytes:old.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let mut changed=before.clone();changed.reasoning=Some("auto".into());set_profile_settings(root.clone(),id.clone(),crate::test_paths::MODELS.as_str().into(),before.clone(),changed).await.unwrap();
   let mut ready=false;for _ in 0..120{if let Ok(s)=crate::server_snapshot(root.clone()).await{if s["profiles"].as_array().unwrap().iter().any(|p|p["id"]==id&&p["state"]=="loaded"){ready=true;break}}tokio::time::sleep(Duration::from_millis(500)).await}assert!(ready);
   let c=crate::client().unwrap();let messages=json!([{"role":"user","content":"Compute 17 times 19 carefully."}]);let send=|body:serde_json::Value|c.post("http://127.0.0.1:11113/v1/chat/completions").timeout(Duration::from_secs(120)).json(&body).send();
   let first=send(json!({"model":id,"messages":messages,"reasoning_effort":"none","max_tokens":128})).await.unwrap();assert!(first.status().is_success());let a:serde_json::Value=first.json().await.unwrap();assert!(a.pointer("/choices/0/message/reasoning_content").and_then(serde_json::Value::as_str).is_none_or(|s|s.is_empty()),"reasoning none: {a}");
   let second=send(json!({"model":id,"messages":messages,"reasoning_effort":"low","max_tokens":128})).await.unwrap();assert!(second.status().is_success());let b:serde_json::Value=second.json().await.unwrap();assert!(b.pointer("/choices/0/message/reasoning_content").and_then(serde_json::Value::as_str).is_some_and(|s|!s.is_empty()),"reasoning low: {b}");
  }));drop(restore);assert_eq!(fs::read(path).unwrap(),old);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
}

#[cfg(test)]
mod local_recipe_tests {
    #[test]
    #[ignore = "requires an isolated stopped NMS test root and locally copied ISTA files"]
    fn registers_manually_selected_table_without_catalog() {
        let server = std::env::var("NMS_RECIPE_TEST_SERVER").unwrap();
        let models = std::env::var("NMS_RECIPE_TEST_MODELS").unwrap();
        let main = std::path::Path::new(&models)
            .join("Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf");
        let table = std::path::Path::new(&models).join("download/table.gguf");
        let main = main.to_string_lossy().into_owned();
        let table = table.to_string_lossy().into_owned();

        tauri::async_runtime::block_on(async {
            let previous = super::server_snapshot(server.clone()).await.unwrap();
            assert_ne!(previous["routerAvailable"], true);
            let error = super::add_local_model(server.clone(), models.clone(), main.clone(), None, None)
                .await.unwrap_err();
            assert!(error.contains("unvollständig"), "{error}");
            let message = super::add_local_model(server.clone(), models, main.clone(), None, Some(table))
                .await.unwrap();
            assert!(message.contains("API-Modell-ID"));
            let current = super::server_snapshot(server).await.unwrap();
            assert!(current["profiles"].as_array().unwrap().iter().any(|entry| {
                entry["path"].as_str().and_then(|path| dunce::canonicalize(path).ok())
                    == dunce::canonicalize(&main).ok()
            }));
        });
    }
}
