//! Strata Control inspects local files and writes the model-specific launch configuration.
use serde::Serialize;
use serde_json::{Value, json};
use std::{fs, io::{Read, Seek, SeekFrom}, path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Arc,atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelPlan {
    family: Option<String>,
    model: Option<String>,
    files: Vec<String>,
    issues: Vec<String>,
    can_prepare: bool,
}

pub(crate) struct PackageAssets {
    pub projector: Option<PathBuf>,
    pub ple: Option<PathBuf>,
    pub companions: Vec<PathBuf>,
}

fn model_path(root: &Path, file: &Path) -> Result<PathBuf, String> {
    let path = dunce::canonicalize(file).map_err(|_| "Modelldatei nicht lesbar.")?;
    if !path.starts_with(root) || !path.is_file()
        || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gguf") || ext.eq_ignore_ascii_case("strata")) {
        return Err("Wähle ein GGUF- oder Strata-Modell im Modellordner.".into());
    }
    Ok(path)
}

fn command(strata: &Path, control: &Path, environment: &Path) -> Result<Command, String> {
    let python = dunce::canonicalize(control.join("python/python.exe"))
        .map_err(|_| "Installiere zuerst Strata unter Laufzeiten & Updates.")?;
    let control = dunce::canonicalize(control).map_err(|_| "Strata Control fehlt.")?;
    if !python.starts_with(&control) || !python.is_file() || !control.join("strata.py").is_file() {
        return Err("Strata-Control-Paket ist unvollständig.".into());
    }
    let mut command = crate::background_command(&python.to_string_lossy());
    command.current_dir(environment).args(["-s", "-B"]).stdin(Stdio::null());
    for (name, _) in std::env::vars_os() {
        let upper = name.to_string_lossy().to_ascii_uppercase();
        if upper.starts_with("STRATA_") || upper.starts_with("PYTHON") || upper.starts_with("HF_")
            || matches!(upper.as_str(), "HUGGING_FACE_HUB_TOKEN" | "CUDA_VISIBLE_DEVICES" | "HIP_VISIBLE_DEVICES") {
            command.env_remove(name);
        }
    }
    for key in ["APPDATA", "LOCALAPPDATA", "USERPROFILE", "STRATA_HOME", "STRATA_INSTALL_DIR", "STRATA_STATE_DIR",
        "STRATA_RUNTIME_DIR", "STRATA_PROFILE_DIR", "STRATA_DOCUMENTS_DIR"] {
        command.env(key, environment);
    }
    command.env("STRATA_SETTINGS_FILE", environment.join("settings.json"))
        .env("STRATA_COMPONENTS_DIR", crate::strata_updates::component_dir(strata))
        .env("STRATA_CONTROL_INSTALL", "1")
        .env("STRATA_ENGINE_BACKEND", "cuda")
        .env("PYTHONUTF8", "1");
    Ok(command)
}

fn run(mut command: Command, folder: &Path, seconds: u64, stopped: impl Fn() -> bool) -> Result<(bool, Vec<u8>), String> {
    let output = folder.join("control-output.jsonl");
    let handle = fs::File::create(&output).map_err(|_| "Strata-Ausgabe konnte nicht angelegt werden.")?;
    let mut child = command.stdout(handle).stderr(Stdio::null()).spawn().map_err(|_| "Strata Control konnte nicht gestartet werden.")?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|_| "Strata-Control-Status ist unbekannt.")? {
            let mut output = fs::File::open(output).map_err(|_| "Strata-Ausgabe nicht lesbar.")?;
            let len = output.metadata().map_err(|_| "Strata-Ausgabe nicht lesbar.")?.len();
            output.seek(SeekFrom::Start(len.saturating_sub(2 * 1024 * 1024))).map_err(|_| "Strata-Ausgabe nicht lesbar.")?;
            let mut bytes = Vec::new();
            output.read_to_end(&mut bytes).map_err(|_| "Strata-Ausgabe nicht lesbar.")?;
            return Ok((status.success(), bytes));
        }
        let cancelled = stopped();
        if cancelled || start.elapsed() >= Duration::from_secs(seconds) {
            let _ = crate::background_command("taskkill.exe").args(["/PID", &child.id().to_string(), "/T", "/F"]).status();
            let _ = child.kill();
            let _ = child.wait();
            return Err(if cancelled {"Strata-Modellvorbereitung unterbrochen."} else {"Strata Control hat nicht rechtzeitig geantwortet."}.into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn plan(strata: &Path, control: &Path, work: &Path, file: &Path, selected_ple: Option<&Path>) -> Result<Value, String> {
    let mut import = command(strata, control, work)?;
    import.arg(control.join("strata.py")).args(["models", "import"]).arg(file)
        .args(["--plan", "--output", "json"]);
    let (_, bytes) = run(import, work, 90, || false)?;
    let response: Value = serde_json::from_slice(&bytes).map_err(|_| "Strata lieferte keinen lesbaren Importplan.")?;
    let plan = response.get("plan").filter(|plan| plan["would_write"] == false).or_else(||
        response.get("plan").filter(|plan| plan.get("would_write").is_none()))
        .ok_or("Strata lieferte keinen lesenden Importplan.")?;
    if plan["file_kind"] == "gguf" && (plan["file_set_status"] != "plausible" || plan["candidate_selection"].is_null() || selected_ple.is_some()) {
        if let Some(resolved) = qwen4_parts_plan(strata, control, work, file, selected_ple)? {
            return Ok(resolved);
        }
        if let Some(resolved) = verified_custom_plan(strata, file, selected_ple) {
            return Ok(resolved);
        }
        let mut scan = command(strata, control, work)?;
        scan.arg(control.join("strata.py")).arg("scan").arg(file)
            .args(["--verify", "size", "--no-pictures", "--no-draft", "--output", "json"]);
        if let Ok((true, bytes)) = run(scan, work, 90, || false)
            && let Ok(scan) = serde_json::from_slice::<Value>(&bytes)
        {
            if let Some(candidate) = qwen4_scan_plan(&scan, file)
                && selected_ple.is_none_or(|selected| candidate["files"][1]["path"].as_str().map(Path::new)==Some(selected)) {
                return Ok(candidate);
            }
            if selected_ple.is_none() && let Some(candidate) = glimmer_scan_plan(&scan, file) {
                return Ok(candidate);
            }
        }
    }
    if selected_ple.is_some() && plan["file_set_status"] == "plausible" {
        let mut plan = plan.clone();
        plan["file_set_status"] = json!("invalid_or_incomplete");
        plan["plain_issues"] = json!(["Strata konnte die ausgewählte PLE-Datei diesem Modell nicht zuordnen."]);
        return Ok(plan);
    }
    Ok(plan.clone())
}

fn verified_custom_plan(strata: &Path, file: &Path, selected_ple: Option<&Path>) -> Option<Value> {
    let (recipe, main, custom) = crate::model_package_recipe::verified_strata_recipe(file)?;
    let mut plan = json!({
        "candidate_selection": {"family":"qwen4-35b-a3b","model":custom.build},
        "file_kind":"gguf","file_set_status":"invalid_or_incomplete",
        "files":[{"path":file}],
    });
    if !crate::strata_updates::installed(strata).is_some_and(|record| record.qwen4_at_least(79)) {
        plan["issues"] = json!(["Diese Qwen4-Dateien benötigen für Stratas GGUF-Import eine aktuelle CUDA-Laufzeit (ab 0.1.79)."]);
        return Some(plan);
    }
    let parent = file.parent()?;
    let table = crate::model_package_recipe::resolve_external_ple(parent, file, None, selected_ple.and_then(Path::to_str));
    let selected = match table {
        Ok(Some(path)) => PathBuf::from(path),
        Ok(None) => {
            plan["issues"] = json!(["Die für diese Strata-Variante geprüfte PLE-Tabelle fehlt."]);
            return Some(plan);
        },
        Err(error) => {
            plan["issues"] = json!([error]);
            return Some(plan);
        }
    };
    let Some(table) = recipe.alternatives.iter().find(|table| selected.metadata().is_ok_and(|info| info.len() == table.size)) else {
        plan["issues"] = json!(["Die ausgewählte PLE-Tabelle gehört nicht zur geprüften Strata-Variante."]);
        return Some(plan);
    };
    plan["files"] = json!([{"path":file,"sha256":main.sha256},{"path":selected,"sha256":table.sha256}]);
    plan["file_set_status"] = json!("plausible");
    plan["customStrata"] = json!(custom);
    let projector = parent.join(&custom.projector.path);
    if let Ok(projector) = dunce::canonicalize(projector)
        && projector.starts_with(parent)
        && projector.metadata().is_ok_and(|info| info.is_file() && info.len() == custom.projector.size) {
        plan["recognizedProjector"] = json!(projector);
    }
    Some(plan)
}

fn qwen4_parts_plan(strata: &Path, control: &Path, work: &Path, file: &Path, selected_ple: Option<&Path>) -> Result<Option<Value>, String> {
    // Control's registry knows the shared PLE pins, even when its generic
    // split-file import expects a second shard with the first shard's name.
    const SCRIPT: &str = r#"
import json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from strata_control import model_scan, qwen4_family as family

model = Path(sys.argv[2]).resolve()
selected_ple = Path(sys.argv[3]).resolve() if len(sys.argv) > 3 else None
build = next((name for name in family.GGUF_BUILDS
              if Path(family.gguf_files(name)["shard1"][0]).name.casefold() == model.name.casefold()), None)
if build is None:
    print("null")
    raise SystemExit(0)
specs = family.gguf_files(build)
main_name, main_size, main_hash = specs["shard1"]
base = {"candidate_selection": {"family": family.FAMILY, "model": build},
        "file_kind": "gguf", "file_set_status": "invalid_or_incomplete", "files": [{"path": str(model)}]}
def emit(issue=None):
    if issue:
        base["issues"] = [issue]
    print(json.dumps(base))
    raise SystemExit(0)

if family.gsq_hidden(build, backend="cuda"):
    emit("Diese Qwen4-Variante benötigt eine neuere oder kompatible Strata-CUDA-Engine.")
identity = model_scan.identity(model)
if (model.stat().st_size != main_size or identity.get("arch") != "qwen4exp"
        or identity.get("split_no") != 0 or identity.get("split_count") != 2):
    emit("Die gewählte Qwen4-Hauptdatei ist unvollständig oder passt nicht zur Paketregel.")

folders = [model.parent]
if model.parent.name.casefold() == build.casefold():
    folders.append(model.parent.parent)
shard_alias = main_name.replace("-00001-of-", "-00002-of-")
pins = family.gguf_ple_files_of(build)
def companion(pin, names, extras, predicate):
    filename, size, digest = pin
    for folder in folders:
        for name in dict.fromkeys([*names, filename]):
            for location in [folder, *(folder / child for child in extras)]:
                path = location / name
                if (path.is_file() and not path.with_name(path.name + ".part").exists()
                        and path.stat().st_size == size and predicate(model_scan.identity(path))):
                    return {"path": str(path.resolve()), "sha256": digest}
    return None

ple = None
for pin in pins:
    def is_ple(info):
        return info.get("tensors") == 1 and info.get("tensor_names") == ["per_layer_token_embd.weight"]
    if selected_ple is not None:
        _, size, digest = pin
        if selected_ple.stat().st_size == size and is_ple(model_scan.identity(selected_ple)):
            ple = {"path": str(selected_ple), "sha256": digest}
    else:
        ple = companion(pin, [shard_alias, "Qwen4-35B-A3B-ngram-Q8_0.gguf"],
                        ["ngram", family.gguf_remote(build)["shard2"].split("/")[0]], is_ple)
    if ple:
        break
if not ple:
    emit("Passende PLE-Datei fehlt: " + " / ".join(pin[0] for pin in pins))
old_hash = family.GGUF_QUANTS[build].get("mtp_patch", {}).get("old_sha256")
base["files"] = [{"path": str(model), "sha256": main_hash, "previousSha256": old_hash}, ple]
base["file_set_status"] = "plausible"
projector = companion(specs["mmproj"], ["mmproj-Qwen4-35B-A3B-BF16.gguf"], [],
                      lambda info: bool(info.get("projector")))
if projector:
    base["recognizedProjector"] = projector["path"]
emit()
"#;
    let mut probe = command(strata, control, work)?;
    probe.args(["-c", SCRIPT]).arg(control).arg(file);
    if let Some(selected) = selected_ple { probe.arg(selected); }
    let (ok, output) = run(probe, work, 45, || false)?;
    if !ok { return Ok(None); }
    let plan: Option<Value> = serde_json::from_slice(&output).map_err(|_| "Strata lieferte keinen lesbaren Qwen4-Dateiplan.")?;
    Ok(plan)
}

// Control's content-based scanner identifies shared Qwen4 PLE weights
// even under a different shard name. It can also find other models in
// the same folder, so require its primary file to match the selection.
fn qwen4_scan_plan(scan: &Value, selected: &Path) -> Option<Value> {
    let selected = dunce::canonicalize(selected).ok()?;
    for build in scan["builds"].as_array()? {
        if build["family"] != "qwen4-35b-a3b" || build["can_start"] != true { continue; }
        let Some(files) = build["files"].as_array() else {continue};
        let role = |name| files.iter().find(|file| file["role"] == name && matches!(file["verified"].as_str(),Some("size"|"yes")))
            .and_then(|file| file["path"].as_str()).and_then(|file|dunce::canonicalize(file).ok());
        let Some((main,ple)) = role("shard1").zip(role("shard2")) else {continue};
        let Some(model) = build["model"].as_str().filter(|model| !model.is_empty()) else {continue};
        if main != selected || ple == main || !main.is_file() || !ple.is_file() {continue;}
        return Some(json!({
            "candidate_selection":{"family":"qwen4-35b-a3b","model":model},
            "file_kind":"gguf","file_set_status":"plausible",
            "files":[{"path":main},{"path":ple}],
            "recognizedProjector":role("mmproj"),
        }));
    }
    None
}

// Control's generic GGUF import may reject Muse Glimmer even when its model
// scanner identifies the file as a published build for the shape engine.
fn glimmer_scan_plan(scan: &Value, selected: &Path) -> Option<Value> {
    let selected = dunce::canonicalize(selected).ok()?;
    for build in scan["builds"].as_array()? {
        if build["family"] != "glimmer" || build["can_start"] != true { continue; }
        let Some(model) = build["model"].as_str().filter(|name| !name.is_empty()) else { continue; };
        let Some(files) = build["files"].as_array() else { continue; };
        let main = files.iter().find(|file| {
            file["role"] == "model" && matches!(file["verified"].as_str(), Some("size" | "yes"))
                && file["path"].as_str().and_then(|path| dunce::canonicalize(path).ok()).as_ref() == Some(&selected)
        });
        if main.is_some() {
            return Some(json!({
                "candidate_selection":{"family":"glimmer","model":model},
                "file_kind":"gguf","file_set_status":"plausible","files":[{"path":selected}],
            }));
        }
    }
    None
}

fn glimmer_pins(strata: &Path, control: &Path, work: &Path, model: &Path,
    projector: Option<&Path>, draft: Option<&Path>, stopped: impl Fn() -> bool) -> Result<Value, String> {
    // The verified Control build owns the model and accessory pins. Do not select
    // a projector or drafter solely because a file happens to be next to the model.
    const SCRIPT: &str = r#"
import json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from strata_control import glimmer_family as family
main, projector, draft = (Path(value).name if value else "" for value in sys.argv[2:])
print(json.dumps({
    "model": family.pin_of(main) if family.build_of_file(main) else None,
    "projector": family.pin_of(projector) if projector in family.MMPROJ_FILES else None,
    "draft": family.pin_of(draft) if draft in family.DFLASH_FILES else None,
}))
"#;
    let mut probe = command(strata, control, work)?;
    probe.args(["-c", SCRIPT]).arg(control).arg(model)
        .arg(projector.unwrap_or(Path::new(""))).arg(draft.unwrap_or(Path::new("")));
    let (success, bytes) = run(probe, work, 30, stopped)?;
    if !success { return Err("Strata Control konnte die Muse-Glimmer-Dateien nicht bestätigen.".into()); }
    serde_json::from_slice(&bytes).map_err(|_| "Strata Control lieferte keine lesbaren Muse-Glimmer-Prüfdaten.".into())
}

fn setup_family(value: &str) -> bool {
    matches!(value, "qwen" | "qwen36" | "qwen4-35b-a3b" | "unsloth" | "swift" | "coder" | "ornith" | "gyro" | "glimmer")
}

fn native_table(file: &Path, family: &str) -> Option<(PathBuf, &'static crate::model_package_recipe::File)> {
    let recipe = crate::model_package_recipe::strata_local_recipe(family)?;
    let parent = file.parent()?;
    recipe.alternatives.iter().find_map(|expected| {
        let path = parent.join(&expected.path);
        path.symlink_metadata().ok().filter(|info| info.is_file() && info.len() == expected.size)?;
        Some((path, expected))
    })
}

fn summarize(plan: &Value, file: &Path) -> ModelPlan {
    let candidate = &plan["candidate_selection"];
    let family = candidate["family"].as_str().map(str::to_owned);
    let model = candidate["model"].as_str().map(str::to_owned);
    let strings = |section: &Value| section.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
    let mut issues = strings(&plan["plain_issues"]);
    if issues.is_empty() { issues = strings(&plan["issues"]); }
    if model.is_none() && strings(&plan["issues"]).iter().any(|issue| issue=="unrecognized_or_unsupported_model_variant") {
        issues.retain(|issue| !matches!(issue.as_str(),"this is not a model size Strata knows" | "unrecognized_or_unsupported_model_variant"));
        issues.push("Strata Control erkennt diese Modellvariante nicht. Die Laufzeitkompatibilität ist ungeprüft.".into());
    }
    let mut files: Vec<String> = plan["files"].as_array().into_iter().flatten()
        .filter_map(|row| row["path"].as_str()).map(str::to_owned).collect();
    files.extend(strings(&plan["missing_shards"]));
    if plan["file_kind"] == "strata"
        && let Some(recipe) = family.as_deref().and_then(crate::model_package_recipe::strata_local_recipe) {
        if let Some((table, _)) = native_table(file,&recipe.family) {
            files.push(table.to_string_lossy().into_owned());
        } else {
            let names=recipe.alternatives.iter().map(|file|file.path.as_str()).collect::<Vec<_>>().join(" / ");
            issues.push(format!("Passende PLE-Datei fehlt: {names}"));
        }
    }
    let can_prepare = issues.is_empty() && family.as_deref().is_some_and(setup_family) && model.is_some()
        && plan["file_set_status"] == "plausible";
    ModelPlan {family, model, files, issues, can_prepare}
}

struct Scratch(PathBuf, bool);
impl Drop for Scratch {
    fn drop(&mut self) {
        if !self.1 { let _ = fs::remove_dir_all(&self.0); }
    }
}

fn work(strata: &Path) -> Result<Scratch, String> {
    let root = strata.join("prepared");
    fs::create_dir_all(&root).map_err(|_| "Strata-Arbeitsordner konnte nicht angelegt werden.")?;
    let folder = root.join(format!("model-{:016x}", getrandom::u64().map_err(|_| "Strata-Arbeitsordner konnte nicht angelegt werden.")?));
    fs::create_dir(&folder).map_err(|_| "Strata-Arbeitsordner konnte nicht angelegt werden.")?;
    Ok(Scratch(folder, false))
}

fn inputs(server_root: &str, model_root: &str, model_file: &str) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let server = dunce::canonicalize(server_root).map_err(|_| "Der Serverordner ist ungültig.")?;
    if !server.join("launcher.ps1").is_file() { return Err("Der Serverordner ist ungültig.".into()); }
    let models = dunce::canonicalize(model_root).map_err(|_| "Modellordner nicht lesbar.")?;
    let file = model_path(&models, Path::new(model_file))?;
    Ok((server.join("strata"), models, file))
}

#[tauri::command]
pub async fn inspect_strata_model(server_root: String, model_root: String, model_file: String, ple: Option<String>) -> Result<ModelPlan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (strata, models, file) = inputs(&server_root, &model_root, &model_file)?;
        let ple = ple.as_deref().map(|path| model_path(&models,Path::new(path))).transpose()?;
        let control = crate::strata_updates::control_dir(&strata);
        let scratch = work(&strata)?;
        let mut summary = summarize(&plan(&strata, &control, &scratch.0, &file, ple.as_deref())?,&file);
        if summary.family.as_deref() == Some("glimmer") && !glimmer_engine_ready(&strata) {
            summary.can_prepare = false;
            summary.issues.push("Installiere die Muse-Glimmer-Engine unter Laufzeiten & Updates.".into());
        }
        Ok(summary)
    }).await.map_err(|_| "Strata-Paketprüfung konnte nicht abgeschlossen werden.")?
}

#[tauri::command]
pub async fn strata_model_metadata(server_root: String, model_root: String, model_file: String) -> Result<Value, String> {
    let (_, _, file) = inputs(&server_root, &model_root, &model_file)?;
    if !file.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("strata")) {
        return Err("Die Datei hat kein natives Strata-Format.".into());
    }
    let source = crate::hub::local_info(&file);
    let strata = inspect_strata_model(server_root, model_root, model_file, None).await.ok();
    Ok(json!({"gguf":{},"source":source,"strata":strata}))
}

fn prepared_config(output: &[u8], folder: &Path) -> Result<PathBuf, String> {
    let ready = String::from_utf8_lossy(output).lines().filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .rfind(|event| event["event"] == "done" || event["type"] == "done")
        .and_then(|event| event["run_config"].as_str().map(PathBuf::from));
    let ready = ready.and_then(|path| dunce::canonicalize(path).ok())
        .filter(|path| path.starts_with(folder) && path.is_file() && path.extension().is_some_and(|value| value == "json"));
    ready.ok_or_else(|| "Strata meldet keine vorbereitete Startkonfiguration.".into())
}

fn ensure_tokenizer(strata: &Path, prepared: &Path, models: &Path, model: &Path, source: &Value, stopped: impl Fn() -> bool) -> Result<(), String> {
    if source["arch"] != "qwen4exp_q4_lite" { return Ok(()); }
    let prepared = dunce::canonicalize(prepared).map_err(|_| "Strata-Vorbereitungsordner ist nicht lesbar.")?;
    let managed = dunce::canonicalize(strata.join("prepared")).map_err(|_| "Strata-Vorbereitungsordner fehlt.")?;
    let output=source["tokenizer"].as_str().map(Path::new).filter(|path| path.starts_with(&prepared)
        && !path.components().any(|part| matches!(part,std::path::Component::ParentDir)))
        .ok_or("Strata hat keinen gültigen Tokenizer-Ordner angegeben.")?;
    if !prepared.starts_with(&managed) || !output.ancestors().find(|ancestor|ancestor.exists())
        .and_then(|ancestor|dunce::canonicalize(ancestor).ok()).is_some_and(|ancestor|ancestor.starts_with(&prepared)) {
        return Err("Strata hat keinen gültigen Tokenizer-Ordner angegeben.".into());
    }
    let ready = || ["tokenizer.json","vocab.json","merges.txt","chat_template.jinja"].iter()
        .all(|name| fs::metadata(output.join(name)).is_ok_and(|meta|meta.is_file() && meta.len()>0));
    if ready() { return Ok(()); }
    let control = crate::strata_updates::control_dir(strata);
    let mut process = command(strata,&control,&prepared)?;
    // Let the installed Control validate the pinned tokenizer assets and
    // convert them. Unlike model import, this may fetch missing tokenizer
    // files from Control's configured sources, never the model weights.
    process.arg("-c").arg(r#"
import shutil, sys
from pathlib import Path
control, model, models, out = map(Path, sys.argv[1:])
sys.path.insert(0, str(control))
from setup import qwen4_tokenizer_dir, qwen4_tokenizer_find
from strata_control import qwen4_family
raw = out.parent / 'tokenizer-hf'
cache = models / 'packs' / out.parent.name / 'tokenizer-hf'
for name in qwen4_family.TOKENIZER_FILES:
    candidate = qwen4_tokenizer_find(name, [cache])
    if candidate is not None:
        raw.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(candidate, raw / name)
raise SystemExit(0 if qwen4_tokenizer_dir(model, out, None, model.parent, own=False) else 1)
"#).args([control.as_path(), model, models, output]);
    let (ok, _) = run(process, &prepared, 180, stopped)?;
    if !ok || !ready() {
        return Err("Der Qwen4-Tokenizer konnte nicht aus passenden lokalen Dateien oder der Strata-Quelle vorbereitet werden.".into());
    }
    let _=fs::remove_file(prepared.join("control-output.jsonl"));
    Ok(())
}

fn glimmer_engine_ready(strata: &Path) -> bool {
    crate::strata_updates::installed(strata).is_some_and(|record| record.glimmer_ready(strata))
}

pub(crate) async fn prepare(server_root: String, model_root: String, model_file: String, assets: Option<PackageAssets>, stop: Option<Arc<AtomicBool>>) -> Result<String, String> {
    static SETUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _setup = SETUP.try_lock().map_err(|_| "Eine Strata-Modellvorbereitung läuft bereits.")?;
    let root = Path::new(&server_root);
    let (strata, models, candidate)=inputs(&server_root,&model_root,&model_file)?;
    let expected = assets.as_ref().map(|assets| {
        let mut files = assets.projector.iter().chain(&assets.ple).chain(&assets.companions).map(|file| {
            let path = dunce::canonicalize(file).map_err(|_| "Strata-Zusatzdatei nicht lesbar.")?;
            if !path.starts_with(&models) || !path.is_file() {
                return Err("Strata-Zusatzdatei liegt außerhalb des Modellordners.");
            }
            Ok(path)
        }).collect::<Result<Vec<_>, _>>()?;
        files.sort();
        Ok::<_,&str>(files)
    }).transpose()?;
    if let Some((id, config))=crate::profiles::existing_strata(root,&candidate,expected.as_deref()) {
        let prepared = config.pointer("/nmsBinding/preparedRoot").and_then(Value::as_str).map(PathBuf::from);
        if let Some(prepared)=prepared {
            tauri::async_runtime::spawn_blocking(move || {
                ensure_tokenizer(&strata,&prepared,&models,&candidate,&config,|| stop.as_ref().is_some_and(|flag|flag.load(Ordering::Acquire)))
            }).await.map_err(|_|"Strata-Tokenizerprüfung konnte nicht abgeschlossen werden.")??;
        }
        return Ok(id);
    }
    let gpu = crate::gpu_runtime::read(root)?;
    if !gpu.managed() || gpu.mode() != crate::gpu_runtime::Mode::Single || !gpu.uses(crate::gpu_runtime::Backend::Cuda) {
        return Err("Strata benötigt in dieser Version den Einzel-GPU-Modus mit NVIDIA CUDA.".into());
    }
    let model = model_file;
    let server = server_root.clone();
    let cancel=stop.clone();
    let (strata, model, mut scratch, run_config) = tauri::async_runtime::spawn_blocking(move || {
        let (strata, models, model) = inputs(&server, &model_root, &model)?;
        let control = crate::strata_updates::control_dir(&strata);
        let scratch = work(&strata)?;
        let ple = assets.as_ref().and_then(|assets| assets.ple.as_deref())
            .map(|path| model_path(&models,path)).transpose()?;
        let verified = plan(&strata, &control, &scratch.0, &model,ple.as_deref())?;
        let summary = summarize(&verified,&model);
        if !summary.can_prepare {
            return Err(if summary.issues.is_empty() { "Für diese Modellfamilie ist die Strata-Einrichtung in NMS noch nicht verfügbar.".into() }
                else {summary.issues.join(" · ")});
        }
        let family = summary.family.unwrap();
        let build = summary.model.unwrap();
        let glimmer = family == "glimmer";
        if glimmer && !glimmer_engine_ready(&strata) {
            return Err("Installiere die Muse-Glimmer-Engine unter Laufzeiten & Updates.".into());
        }
        let mut files = Vec::new();
        for path in &summary.files { files.push(model_path(&models, Path::new(path))?); }
        if !files.contains(&model) { return Err("Der Strata-Importplan gehört nicht zur ausgewählten Modelldatei.".into()); }
        let stopped = || cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Acquire));
        let verify_hash = |file: &Path, digest: &str, previous: Option<&str>| {
            let actual = crate::hub::file_sha256(file, |_| {
                if stopped() { Err("Strata-Modellvorbereitung unterbrochen.".into()) } else { Ok(()) }
            })?;
            if actual != digest && previous != Some(actual.as_str()) {
                return Err(format!("Die SHA-256-Prüfsumme der Strata-Datei stimmt nicht: {}", file.file_name().unwrap_or_default().to_string_lossy()));
            }
            Ok(())
        };
        let (glimmer_projector, glimmer_draft) = if glimmer {
            let projector = assets.as_ref().and_then(|assets| assets.projector.as_deref())
                .map(|path| model_path(&models,path)).transpose()?;
            let draft = match assets.as_ref().map(|assets| assets.companions.as_slice()).unwrap_or_default() {
                [] => None,
                [path] => Some(model_path(&models,path)?),
                _ => return Err("Wähle für Muse Glimmer höchstens eine DFlash-Zusatzdatei.".into()),
            };
            if ple.is_some() {
                return Err("Muse Glimmer benötigt keine PLE-Zusatzdatei.".into());
            }
            let pins = glimmer_pins(&strata, &control, &scratch.0, &model, projector.as_deref(),
                draft.as_deref(), stopped)?;
            for (role, file) in [("model", Some(model.as_path())), ("projector", projector.as_deref()), ("draft", draft.as_deref())] {
                let Some(file) = file else { continue; };
                let size = pins[role][0].as_u64();
                let digest = pins[role][1].as_str().filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
                    .ok_or("Datei ist für Muse Glimmer nicht durch Strata Control bestätigt.")?;
                if size.is_none() || fs::metadata(file).ok().map(|value| value.len()) != size {
                    return Err("Die Größe einer Muse-Glimmer-Datei entspricht nicht der bestätigten Veröffentlichung.".into());
                }
                verify_hash(file, digest, None)?;
            }
            (projector, draft)
        } else { (None, None) };
        let parts = verified["files"].as_array().into_iter().flatten();
        let pinned_parts = parts.clone().any(|entry| entry["sha256"].is_string());
        for (entry, file) in parts.zip(&files) {
            let Some(digest) = entry["sha256"].as_str() else { continue; };
            verify_hash(file, digest, entry["previousSha256"].as_str())?;
        }
        let own_files = scratch.0.join("local-gguf");
        // Keep generated files separate when Control would reuse an original
        // Strata trunk already present next to the selected file.
        if pinned_parts {
            fs::create_dir(&own_files).map_err(|_| "Strata-Arbeitsordner konnte nicht angelegt werden.")?;
        }
        let mut command = command(&strata, &control, &scratch.0)?;
        command.arg(control.join("setup.py"))
            .args(["--setup", "--yes", "--no-start", "--no-browser", "--output", "jsonl", "--backend", "cuda", "--context", "4096"])
            .args(["--family", &family, "--model", &build, "--data-dir"]).arg(scratch.0.join("data"))
            .arg("--gguf-dir").arg(if pinned_parts {own_files.as_path()}
                else if glimmer || family == "qwen4-35b-a3b" && verified["file_kind"] == "strata" {model.as_path()}
                else { model.parent().ok_or("Modellordner fehlt.")? });
        if glimmer {
            // Use the exact main file for setup, exported tokenizer and
            // defaults. Only add the caller's verified accessories afterwards.
            command.args(["--vision","no","--mtp","off"]);
        }
        let native_qwen4 = family == "qwen4-35b-a3b" && verified["file_kind"] == "strata";
        if native_qwen4 && let Some(recipe) = crate::model_package_recipe::strata_local_recipe(&family)
            && let Some((table, default)) = native_table(&model, &family) {
            let (table, table_spec) = if let Some(selected) = &expected {
                recipe.alternatives.iter().find_map(|file| selected.iter().find(|path| path.ends_with(&file.path))
                    .map(|path| (path.clone(),file))).unwrap_or((table,default))
            } else { (table, default) };
            let table = model_path(&models, &table)?;
            crate::hub::verify_checksum(&table,&table_spec.sha256).map_err(|_| "Die PLE-Datei hat eine ungültige SHA-256-Prüfsumme.")?;
            command.args(["--ple", if table_spec.path.ends_with("Q8_0.gguf") {"q8"} else {"q4"}]);
            files.retain(|file| !recipe.alternatives.iter().any(|entry| file.ends_with(&entry.path)));
            files.push(table);
        }
        let uses_qwen_gguf = family == "qwen4-35b-a3b" && verified["file_kind"] == "gguf";
        let custom = verified["customStrata"]["label"].as_str();
        if uses_qwen_gguf {
            for (index, file) in files.iter().enumerate() {
                let role = if index == 0 { "shard1" } else if index == 1 { "shard2" } else { return Err("Diese Qwen4-Dateiteilung ist im Strata-Setup nicht verfügbar.".into()); };
                command.arg("--gguf-file").arg(format!("{role}={}", file.display()));
            }
        }
        let mut selected_features = Vec::new();
        if let Some(label) = custom {
            let projector = match &assets {
                Some(assets) => assets.projector.as_deref(),
                None => verified["recognizedProjector"].as_str().map(Path::new),
            };
            command.args(["--custom-label",label,"--mtp","off","--loop","off",
                "--vision",if projector.is_some() {"yes"} else {"no"}]);
            if let Some(path) = projector {
                let path = model_path(&models,path)?;
                let digest = verified["customStrata"]["projector"]["sha256"].as_str()
                    .ok_or("Für diesen Vision-Projektor fehlt eine Prüfsumme.")?;
                verify_hash(&path,digest,None)?;
                command.arg("--gguf-file").arg(format!("mmproj={}",path.display()));
                selected_features.push(("--vision",path));
            }
        } else if assets.is_none() && uses_qwen_gguf && let Some(projector) = verified["recognizedProjector"].as_str() {
            let projector = model_path(&models, Path::new(projector))?;
            command.arg("--gguf-file").arg(format!("mmproj={}", projector.display()));
            command.args(["--vision","yes"]);
            selected_features.push(("--vision",projector));
        }
        if let Some(assets) = &assets {
            if !glimmer && custom.is_none() && let Some(projector) = &assets.projector {
                if !uses_qwen_gguf { return Err("Strata kann für diese Modellfamilie noch keine ausgewählte Vision-Datei übernehmen.".into()); }
                command.arg("--gguf-file").arg(format!("mmproj={}", projector.display()));
                selected_features.push(("--vision", model_path(&models, projector)?));
            }
            if uses_qwen_gguf && custom.is_none() {
                command.args(["--vision", if assets.projector.is_some() {"yes"} else {"no"}]);
            }
            if native_qwen4 {
                let recipe = crate::model_package_recipe::strata_local_recipe(&family).unwrap();
                for (suffix, flag, config_key, enabled) in [
                    ("-Vision.strata", "--vision", "--vision", "yes"),
                    ("-MTP.strata", "--mtp", "qwen4_mtp", "on"),
                    ("-Loop.safetensors", "--loop", "qwen4_loop", "on"),
                ] {
                    let selected = assets.companions.iter().find(|path| recipe.optional.iter()
                        .any(|file| file.path.ends_with(suffix) && path.ends_with(&file.path)));
                    command.args([flag, if selected.is_some() {enabled} else if flag == "--vision" {"no"} else {"off"}]);
                    if let Some(path) = selected {
                        selected_features.push((config_key, dunce::canonicalize(path).map_err(|_| "Strata-Zusatzdatei nicht lesbar.")?));
                    }
                }
            } else if !glimmer && !assets.companions.is_empty() {
                return Err("Strata kann die ausgewählten Zusatzgewichte für dieses Paket noch nicht zuordnen.".into());
            }
        }
        let (success, bytes) = run(command, &scratch.0, 3600, || cancel.as_ref().is_some_and(|flag|flag.load(Ordering::Acquire)))?;
        if !success { return Err("Strata konnte das Modell nicht vorbereiten. Prüfe, ob alle Modell- und Zusatzdateien vorhanden sind.".into()); }
        let source = prepared_config(&bytes, &scratch.0)?;
        let mut config: Value = serde_json::from_slice(&fs::read(source).map_err(|_| "Strata-Konfiguration ist nicht lesbar.")?)
            .map_err(|_| "Strata-Konfiguration ist ungültig.")?;
        if uses_qwen_gguf {
            let ple = flag_value(&config, "--ple-gguf").and_then(|path| dunce::canonicalize(path).ok());
            if ple.as_ref() != files.get(1) {
                return Err("Strata hat die gewählte PLE-Datei nicht zugeordnet.".into());
            }
            if config["exe"] == "component:strata-q4-lite" {
                config["exe"] = json!("component:strata-q4-lite/strata");
            }
        }
        if !managed_program(config["exe"].as_str()) {
            return Err("Die erforderliche Strata-Engine wird von diesem NMS-Build noch nicht verwaltet.".into());
        }
        if glimmer {
            if config["exe"] != "component:strata-glimmer" || config["arch"] != "muse-glimmer"
                || flag_value(&config, "--model").and_then(|path| dunce::canonicalize(path).ok()).as_ref() != Some(&model) {
                return Err("Strata hat die gewählte Muse-Glimmer-Hauptdatei nicht vorbereitet.".into());
            }
            configure_glimmer_companions(&mut config, glimmer_projector.as_deref(), glimmer_draft.as_deref())?;
            files.extend(glimmer_projector.into_iter().chain(glimmer_draft));
        }
        ensure_tokenizer(&strata,&scratch.0,&models,&model,&config,|| cancel.as_ref().is_some_and(|flag|flag.load(Ordering::Acquire)))?;
        for (role, path) in selected_features {
            let actual = if role == "--vision" { flag_value(&config, role)
                .or_else(|| config.pointer("/vision/mmproj").and_then(Value::as_str))
                .or_else(|| config.pointer("/vision_config/mmproj").and_then(Value::as_str)) }
                else { config[role].as_str() };
            if actual.and_then(|path| dunce::canonicalize(path).ok()).as_ref() != Some(&path) {
                return Err(format!("Strata hat die gewählte Zusatzdatei nicht zugeordnet: {}", path.file_name().unwrap_or_default().to_string_lossy()));
            }
            files.push(path);
        }
        let bindings: Vec<Value> = files.iter().map(|file| {
            let size = fs::metadata(file).map_err(|_| "Modelldatei nicht lesbar.")?.len();
            Ok::<_,String>(json!({"path":file,"size":size}))
        }).collect::<Result<_,_>>()?;
        config["nmsBinding"] = json!({"model":model,"files":bindings,"family":family,"build":build,"modelRoot":models,"preparedRoot":scratch.0,"packageAssets":expected});
        if let Some(label) = custom {
            config["nmsBinding"]["customGguf"] = json!(label);
        }
        config["backend"] = json!("cuda");
        let _ = fs::remove_file(scratch.0.join("control-output.jsonl"));
        Ok((strata, model, scratch, config))
    }).await.map_err(|_| "Strata-Modellvorbereitung konnte nicht abgeschlossen werden.")??;
    if stop.as_ref().is_some_and(|flag|flag.load(Ordering::Acquire)) {
        return Err("Strata-Modellvorbereitung unterbrochen.".into());
    }
    let path = strata.join("profiles").join(format!("{}.json",scratch.0.file_name().unwrap().to_string_lossy()));
    fs::create_dir_all(path.parent().unwrap()).map_err(|_| "Strata-Profilordner konnte nicht angelegt werden.")?;
    fs::write(&path, serde_json::to_vec_pretty(&run_config).map_err(|_| "Strata-Konfiguration ist ungültig.")?)
        .map_err(|_| "Strata-Konfiguration konnte nicht gespeichert werden.")?;
    match crate::profiles::register_strata(server_root, &model, &path).await {
        Ok(id) => {
            scratch.1 = true;
            Ok(id)
        }
        Err(error) => {
            let _ = fs::remove_file(path);
            Err(error)
        }
    }
}

fn managed_program(value: Option<&str>) -> bool {
    matches!(value, Some("component:strata-engine" | "component:strata-q4-lite" |
        "component:strata-q4-lite/strata" | "component:strata-q4-lite/strata-q4-lite" | "component:strata-glimmer"))
}

fn configure_glimmer_companions(config: &mut Value, projector: Option<&Path>, draft: Option<&Path>) -> Result<(), String> {
    let args = config["args"].as_array_mut().ok_or("Strata lieferte ungültige Muse-Glimmer-Argumente.")?;
    if args.iter().any(|arg| arg.as_str().is_some_and(|arg| {
        matches!(arg.split('=').next(), Some("--mmproj" | "--vision-mode" | "--draft"))
    })) {
        return Err("Strata hat nicht angeforderte Muse-Glimmer-Zusatzdateien gewählt.".into());
    }
    if let Some(path) = projector {
        args.extend([json!("--mmproj"), json!(path), json!("--vision-mode"), json!("auto")]);
    }
    if let Some(path) = draft {
        args.extend([json!("--draft"), json!(path)]);
    }
    config["args_written"] = config["args"].clone();
    if let Some(path) = projector {
        config["glimmer_mmproj"] = json!(path);
        config["glimmer_vision_device"] = json!("auto");
        config["ui_vision_enabled"] = json!(true);
    }
    if let Some(path) = draft {
        config["glimmer_draft"] = json!(path);
        config["drafting"] = json!("dflash2");
    }
    Ok(())
}

#[tauri::command]
pub async fn prepare_strata_model(server_root: String, model_root: String, model_file: String, projector: Option<String>, ple: Option<String>) -> Result<String, String> {
    let assets = (projector.is_some() || ple.is_some()).then(||PackageAssets {projector:projector.map(PathBuf::from),ple:ple.map(PathBuf::from),companions:Vec::new()});
    prepare(server_root, model_root, model_file, assets, None).await
}

fn flag_value<'a>(source: &'a Value, flag: &str) -> Option<&'a str> {
    let args: Vec<_> = ["args","user_args"].into_iter().flat_map(|key| source[key].as_array().into_iter().flatten())
        .filter_map(Value::as_str).collect();
    args.iter().enumerate().rev().find_map(|(index, arg)| {
        if *arg == flag { args.get(index+1).copied().filter(|value| !value.starts_with("--")) }
        else { arg.strip_prefix(flag).and_then(|value|value.strip_prefix('=')) }
    })
}

#[tauri::command]
pub fn strata_profile_features(server_root: String, run_config: String) -> Result<Value, String> {
    profile_features(Path::new(&server_root), &run_config)
}

#[tauri::command]
pub async fn estimate_strata_memory(server_root: String, settings: Value) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let server = dunce::canonicalize(server_root).map_err(|_| "Der Serverordner ist ungültig.")?;
        let root = server.join("strata");
        let config = settings["runConfig"].as_str().ok_or("Strata-Konfiguration fehlt.")?;
        read_profile_source(&root, config)?;
        let query = json!({
            "context": settings["context"], "parallel": settings["parallel"], "vision": settings["vision"],
            "options": {
                "kv": settings["options"]["kv"], "ram-reserve-mib": settings["options"]["ram-reserve-mib"],
                "vram-reserve-mib": settings["options"]["vram-reserve-mib"], "vram-reserve": settings["options"]["vram-reserve"]
            },
            "env": {"STRATA_RAM_KEEP_GIB": settings["env"]["STRATA_RAM_KEEP_GIB"]},
            "server": {
                "resource_profile": settings["server"]["resource_profile"], "drafting": settings["server"]["drafting"],
                "loop": settings["server"]["loop"], "automatic_context": settings["server"]["automatic_context"]
            }
        }).to_string();
        if query.len() > 8192 { return Err("Ungültige Strata-Modelleinstellungen.".into()); }
        let control = crate::strata_updates::control_dir(&root);
        let scratch = work(&root)?;
        let mut estimate = command(&root, &control, &scratch.0)?;
        estimate.args(["-c", include_str!("../../network/strata-qwen4-memory.py")])
            .arg(control).arg(config).arg(query);
        let (ok, output) = run(estimate,&scratch.0,12,|| false)?;
        if !ok { return Err("Strata-Speichervorschau konnte nicht berechnet werden.".into()); }
        serde_json::from_slice(&output).map_err(|_| "Strata-Speichervorschau konnte nicht berechnet werden.".into())
    }).await.map_err(|_| "Strata-Speichervorschau konnte nicht berechnet werden.".to_owned())?
}

#[tauri::command]
pub async fn search_strata_settings(server_root: String, query: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let server = Path::new(&server_root);
        if !server.is_absolute() || !server.join("launcher.ps1").is_file() {
            return Err("Der Serverordner ist ungültig.".into());
        }
        let strata = server.join("strata");
        let control = crate::strata_updates::control_dir(&strata);
        let path = control.join("data/settings-register.json");
        if !fs::metadata(&path).is_ok_and(|file| file.is_file() && file.len() <= 8 * 1024 * 1024) {
            return Err("Strata-Register konnte nicht gelesen werden.".into());
        }
        let index:Value=serde_json::from_slice(&fs::read(path).map_err(|_|"Strata-Register konnte nicht gelesen werden.")?)
            .map_err(|_|"Strata-Register konnte nicht gelesen werden.")?;
        let mut result=filter_settings(&index,&query);
        result["release"]=json!(fs::read_to_string(control.join("VERSION")).ok().map(|version|version.trim().to_owned()));
        Ok(result)
    }).await.map_err(|_|"Strata-Register konnte nicht gelesen werden.".to_owned())?
}

fn filter_settings(index: &Value, query: &str) -> Value {
    let query=query.trim().to_ascii_uppercase();
    let mut matches=index["settings"].as_array().into_iter().flatten().filter_map(|setting| {
        let name=setting["name"].as_str()?;
        let status=setting["status"].as_str()?;
        let backends=setting["backends"].as_array()?;
        let docs=setting["doc_mentions"].as_array()?.first()?;
        if query.len() < 2 || !name.contains(&query) || !matches!(status,"default"|"opt-in")
            || !backends.iter().any(|backend| matches!(backend.as_str(),Some("cpu"|"cuda"|"cuda-hip"))) {
            return None;
        }
        let docs_path=docs.as_str().or_else(||docs["file"].as_str()).or_else(||docs["path"].as_str());
        let default = match &setting["code_default"] {
            Value::String(value) => Some(value.clone()),
            value if value.is_number() || value.is_boolean() => Some(value.to_string()),
            _ => None,
        };
        Some(json!({"name":name,"status":status,"backends":backends,"type":setting["parse"],
            "default":default,"docs":docs_path}))
    });
    let settings=matches.by_ref().take(30).collect::<Vec<_>>();
    json!({"limited":matches.next().is_some(),"settings":settings})
}

static SERVER_FIELDS: std::sync::LazyLock<Value> = std::sync::LazyLock::new(||
    serde_json::from_str(include_str!("../../network/strata-profile-settings.json")).expect("valid Strata fields"));

fn read_profile_source(root: &Path, run_config: &str) -> Result<Value, String> {
    let profiles = dunce::canonicalize(root.join("profiles")).map_err(|_| "Strata-Profilordner fehlt.")?;
    let file = dunce::canonicalize(run_config).map_err(|_| "Strata-Konfiguration ist nicht lesbar.")?;
    if !file.starts_with(profiles) || !file.is_file()
        || fs::metadata(&file).map_or(true, |file| file.len() > 1024 * 1024) {
        return Err("Die Strata-Konfiguration liegt außerhalb des Profilordners oder ist ungültig.".into());
    }
    serde_json::from_slice(&fs::read(file).map_err(|_| "Strata-Konfiguration ist nicht lesbar.")?)
        .map_err(|_| "Strata-Konfiguration ist ungültig.".into())
}

fn draft_recipe(source: &Value) -> &'static Value {
    let family = source.pointer("/nmsBinding/family").or_else(|| source.get("arch"));
    &SERVER_FIELDS["drafting"]["dflash2"]["families"][family.and_then(Value::as_str).unwrap_or("")]
}

fn draft_pack_files(root: &Path, source: &Value) -> Vec<(PathBuf, &'static str)> {
    let recipe = draft_recipe(source);
    let Some(models) = source.pointer("/nmsBinding/modelRoot").and_then(Value::as_str)
        .and_then(|path| dunce::canonicalize(path).ok()) else { return Vec::new(); };
    let shared = models.parent().filter(|parent| parent.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("models"))).and_then(Path::parent);
    let managed = dunce::canonicalize(root.join("drafting")).ok()
        .filter(|cache| dunce::canonicalize(root).is_ok_and(|base| cache.starts_with(&base)));
    managed.as_deref().into_iter().chain(std::iter::once(models.as_path())).chain(shared).flat_map(|base| {
        recipe["packs"].as_array().into_iter().flatten().filter_map(move |pack| {
            let file = dunce::canonicalize(base.join("dflash2").join(pack["name"].as_str()?)).ok()?;
            let metadata = fs::metadata(&file).ok()?;
            (file.starts_with(base) && metadata.is_file() && Some(metadata.len()) == pack["size"].as_u64())
                .then_some((file,pack["sha256"].as_str()?))
        })
    }).collect()
}

#[tauri::command]
pub async fn prepare_strata_dflash2(
    server_root: String, run_config: String, on_progress: tauri::ipc::Channel<Value>,
) -> Result<(), String> {
    static DRAFT_TRANSFER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _transfer = DRAFT_TRANSFER.lock().await;
    tauri::async_runtime::spawn_blocking(move ||
        ensure_dflash2(Path::new(&server_root), &run_config, |event| { let _ = on_progress.send(event); }))
        .await.map_err(|_| "DFlash2-Vorbereitung konnte nicht abgeschlossen werden.".to_owned())?
}

fn ensure_dflash2(server_root: &Path, run_config: &str, progress: impl Fn(Value)) -> Result<(), String> {
    let server = dunce::canonicalize(server_root).map_err(|_| "Der Serverordner ist ungültig.")?;
    let root = dunce::canonicalize(server.join("strata")).map_err(|_| "Strata-Laufzeit fehlt.")?;
    if !server.join("launcher.ps1").is_file() || !root.starts_with(&server)
        || profile_features(&server,run_config)?["dflash2Supported"] != true {
        return Err("DFlash2 ist für dieses Strata-Profil nicht verfügbar.".into());
    }
    let gpu = crate::gpu_runtime::read(&server)?;
    if !gpu.managed() || gpu.mode() != crate::gpu_runtime::Mode::Single || !gpu.uses(crate::gpu_runtime::Backend::Cuda) {
        return Err("Strata benötigt in dieser Version den Einzel-GPU-Modus mit NVIDIA CUDA.".into());
    }
    let source = read_profile_source(&root,run_config)?;
    if source["arch"] == "muse-glimmer" {
        return Ok(());
    }
    let verified = || draft_pack_files(&root,&source).into_iter()
        .any(|(file,sha)| crate::hub::verify_checksum(&file,sha).is_ok());
    progress(json!({"stage":"checking"}));
    if verified() { return Ok(()); }

    let mut folder = root.clone();
    for name in ["drafting", "dflash2", "src-qwen4"] {
        let next = folder.join(name);
        if !next.exists() { fs::create_dir(&next).map_err(|_|"DFlash2-Downloadordner konnte nicht angelegt werden.")?; }
        let canonical = dunce::canonicalize(&next).map_err(|_|"DFlash2-Downloadordner konnte nicht gelesen werden.")?;
        if canonical != next || !canonical.is_dir() {
            return Err("Der DFlash2-Downloadordner liegt außerhalb des Serverordners.".into());
        }
        folder = canonical;
    }
    let target = root.join("drafting");
    let control = crate::strata_updates::control_dir(&root);
    let scratch = work(&root)?;
    let progress_file = scratch.0.join("progress.json");
    const ACQUIRE: &str = r#"
import json, sys
from pathlib import Path
sys.path.insert(0, sys.argv[1])
from strata_control.drafting_fetch import ensure_qwen4
status = Path(sys.argv[3])
def progress(message, completed, total):
    stage = "downloading" if message.startswith("Downloading") else "packing"
    status.write_text(json.dumps({"stage": stage, "completed": int(completed), "total": int(total)}), encoding="utf-8")
ensure_qwen4(Path(sys.argv[2]), progress=progress, strata_tier=True)
"#;
    let mut download = command(&root,&control,&scratch.0)?;
    download.args(["-c",ACQUIRE]).arg(&control).arg(&target).arg(&progress_file);
    let last = std::cell::RefCell::new(Value::Null);
    progress(json!({"stage":"downloading"}));
    let (ok,_) = run(download,&scratch.0,3600,|| {
        if let Ok(bytes) = fs::read(&progress_file)
            && let Ok(event) = serde_json::from_slice::<Value>(&bytes)
            && *last.borrow() != event {
            *last.borrow_mut() = event.clone();
            progress(event);
        }
        false
    })?;
    if !ok {
        return Err("DFlash2 konnte nicht heruntergeladen oder vorbereitet werden. Prüfe Internetverbindung und freien Speicherplatz.".into());
    }
    progress(json!({"stage":"checking"}));
    if !verified() {
        return Err("Das DFlash2-Draft-Paket hat eine ungültige SHA-256-Prüfsumme.".into());
    }
    Ok(())
}

pub(crate) fn profile_features(server_root: &Path, run_config: &str) -> Result<Value, String> {
    let root = server_root.join("strata");
    let source = read_profile_source(&root,run_config)?;
    let get = |flag: &str| flag_value(&source,flag);
    let exists = |path: Option<&str>| path.is_some_and(|path| Path::new(path).is_file());
    let glimmer = source["arch"] == "muse-glimmer";
    let glimmer_vision = glimmer && exists(source["glimmer_mmproj"].as_str());
    let vision = exists(get("--vision")) || exists(source["vision"]["mmproj"].as_str())
        || exists(source["vision_config"]["mmproj"].as_str()) || exists(source["qwen4_vision"].as_str()) || glimmer_vision;
    let available = |path: Option<&str>| path.is_some_and(|path| Path::new(path).exists());
    let mtp = available(get("--mtp")) || available(source["qwen4_mtp"].as_str()) || available(source["ling32_mtp"].as_str());
    let loop_adapter = exists(get("--loop-adapter")) || exists(source["qwen4_loop"].as_str());
    let family = source.pointer("/nmsBinding/family").or_else(|| source.get("arch"));
    let recipe = draft_recipe(&source);
    let control = crate::strata_updates::control_dir(&root);
    let installed = crate::strata_updates::installed(&root);
    let qwen4 = recipe["engines"].as_array().is_some_and(|engines| engines.contains(&source["exe"]));
    let native_qwen4 = qwen4 && get("--native").is_none();
    let glimmer_draft = glimmer && exists(source["glimmer_draft"].as_str()) && glimmer_engine_ready(&root);
    let qwen4_dflash2_supported = qwen4 && source.pointer("/nmsBinding/customGguf").is_none()
        && installed.as_ref().is_some_and(|record| record.qwen4_at_least(77))
        && control.join("data/draft_vocab.bin").is_file()
        && source.pointer("/nmsBinding/modelRoot").and_then(Value::as_str)
            .and_then(|path| dunce::canonicalize(path).ok()).is_some_and(|models| models.is_dir());
    let dflash2 = glimmer_draft || qwen4_dflash2_supported && !draft_pack_files(&root,&source).is_empty();
    let server_defaults = SERVER_FIELDS.as_object().into_iter().flatten().filter_map(|(key,_)| {
        let value = if let Some(key) = key.strip_prefix("sampling.") { &source["sampling"][key] } else { &source[key] };
        (value.is_number() || value.is_boolean() || value.is_string()).then_some((key.clone(),value.clone()))
    }).collect::<serde_json::Map<String,Value>>();
    Ok(json!({
        "family":family,
        "controlVersion":fs::read_to_string(control.join("VERSION")).ok().map(|value|value.trim().to_owned()),
        "vision":vision,
        "visionDevice":vision && (glimmer_vision || exists(get("--vision")) && native_qwen4 ||
            qwen4 && source["vision"]["exe"].is_string() && exists(source["vision"]["mmproj"].as_str())),
        "mtp":mtp,"dflash2":dflash2,"dflash2Supported":glimmer_draft || qwen4_dflash2_supported,
        "loop":loop_adapter,"effort":source["arch"] == "qwen4exp_q4_lite",
        "nativeQwen4":native_qwen4,"resourceProfiles":qwen4 && installed.is_some_and(|record| record.qwen4_at_least(75)),
        "serverDefaults":server_defaults,
        "defaults":{
            "kv":get("--kv"),"expert-cache":get("--expert-cache"),"vram-reserve-mib":get("--vram-reserve-mib").or_else(||get("--vram-reserve")),
            "ram-reserve-mib":get("--ram-reserve-mib"),"prefill":get("--prefill").or_else(||get("--chunk")),"kv-resident":get("--kv-resident"),
            "spec":get("--spec"),"spec-min-p":get("--spec-min-p"),
            "parallel":source["parallel"].as_u64().map(|value|value.to_string()),
            "context":get("--max-ctx").or_else(||get("--max-context")).or_else(||get("--ctx")).and_then(|value|value.parse::<u32>().ok()),
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strata_accepts_both_upstream_qwen4_programs() {
        assert!(managed_program(Some("component:strata-q4-lite/strata")));
        assert!(managed_program(Some("component:strata-q4-lite/strata-q4-lite")));
        assert!(!managed_program(Some("component:strata-q4-lite/not-an-engine")));
    }

    #[test]
    fn glimmer_scan_only_adopts_the_selected_published_main_file() {
        let directory = std::env::temp_dir().join(format!("nms-glimmer-test-{:016x}",getrandom::u64().unwrap()));
        fs::create_dir(&directory).unwrap();
        let _cleanup = Scratch(directory.clone(),false);
        let main = directory.join("muse.gguf");
        let other = directory.join("other.gguf");
        fs::write(&main,b"main").unwrap();
        fs::write(&other,b"other").unwrap();
        let scan = |verification:&str| json!({"builds":[{"family":"glimmer","can_start":true,
            "model":"GSQ-RCO-IQ3_XXS","files":[{"role":"model","path":main,"verified":verification}]}]});
        assert!(glimmer_scan_plan(&scan("size"),&main).is_some());
        assert!(glimmer_scan_plan(&scan("size"),&other).is_none());
        assert!(glimmer_scan_plan(&scan("mismatch"),&main).is_none());
    }

    #[test]
    fn glimmer_adds_only_assets_approved_for_the_selected_profile() {
        let projector = Path::new("X:/models/vision.gguf");
        let draft = Path::new("X:/models/draft.gguf");
        let mut config = json!({"args":["--ctx","4096"]});
        configure_glimmer_companions(&mut config,Some(projector),Some(draft)).unwrap();
        assert_eq!(flag_value(&config,"--mmproj"),projector.to_str());
        assert_eq!(flag_value(&config,"--draft"),draft.to_str());
        assert_eq!(config["drafting"],"dflash2");
        assert!(configure_glimmer_companions(&mut config,None,None).is_err());
    }

    #[test]
    #[ignore = "requires an isolated server, signed Glimmer engine and the existing Muse Glimmer GGUF; no inference"]
    fn strata_prepares_scanned_glimmer_without_loading() {
        let server = std::env::var("NMS_GLIMMER_TEST_ROOT").unwrap();
        let models = std::env::var("NMS_GLIMMER_TEST_MODEL_ROOT").unwrap();
        let main = std::env::var("NMS_GLIMMER_TEST_MODEL").unwrap();
        let main_path = dunce::canonicalize(&main).unwrap();
        let root = Path::new(&server);
        assert_eq!(fs::read_to_string(root.join("launcher.ps1")).unwrap().trim(),"exit 1",
            "use an isolated preparation fixture");
        let projector = std::env::var_os("NMS_GLIMMER_TEST_PROJECTOR").map(PathBuf::from);
        let draft = std::env::var_os("NMS_GLIMMER_TEST_DRAFT").map(PathBuf::from);
        tauri::async_runtime::block_on(async {
            let plan = inspect_strata_model(server.clone(),models.clone(),main.clone(),None).await.unwrap();
            assert!(plan.can_prepare,"{:?}",plan.issues);
            assert_eq!(plan.family.as_deref(),Some("glimmer"));
            let assets = PackageAssets {projector:projector.clone(),ple:None,companions:draft.clone().into_iter().collect()};
            let id = prepare(server.clone(),models,main,Some(assets),None).await.unwrap();
            let (_,config) = crate::profiles::existing_strata(root,&main_path,None).unwrap();
            let canonical = |path:&Path| dunce::canonicalize(path).unwrap();
            let bound = |flag| flag_value(&config,flag).map(Path::new).map(canonical);
            assert_eq!(config["exe"],"component:strata-glimmer");
            assert_eq!(bound("--model"),Some(main_path));
            assert_eq!(bound("--mmproj"),projector.as_deref().map(canonical));
            assert_eq!(bound("--draft"),draft.as_deref().map(canonical));
            assert!(Path::new(config["tokenizer"].as_str().unwrap()).join("vocab.json").is_file());
            println!("Prepared isolated Glimmer profile: {id}");
        });
    }

    #[test]
    #[ignore = "requires an isolated server, Strata 0.1.79 and the published Orca files"]
    fn strata_prepares_verified_orca_with_vision() {
        let server = std::env::var("NMS_DFLASH_TEST_ROOT").unwrap();
        let models = std::env::var("NMS_TEST_ORCA_MODEL_ROOT").unwrap();
        let directory = Path::new(&models).join("master-is-six/Qwen4-35B-A3B-RP-Uncensored-Orca-RCO-GGUF");
        let main = dunce::canonicalize(directory.join("Qwen4-35B-A3B-RP-Uncensored-OrcaRCO-IQ3_XXS.gguf")).unwrap();
        let ple = dunce::canonicalize(directory.join("ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf")).unwrap();
        let projector = dunce::canonicalize(directory.join("Qwen4-35B-A3B-RP-Uncensored-mmproj-F16.gguf")).unwrap();
        let model = main.to_str().unwrap().to_owned();
        tauri::async_runtime::block_on(async {
            let plan = inspect_strata_model(server.clone(),models.clone(),model.clone(),None).await.unwrap();
            assert!(plan.can_prepare,"{:?}",plan.issues);
            let id = prepare_strata_model(server.clone(),models,model,
                Some(projector.to_str().unwrap().into()),Some(ple.to_str().unwrap().into())).await.unwrap();
            let (_,config) = crate::profiles::existing_strata(Path::new(&server),&main,None).unwrap();
            let canonical_option = |path: Option<&str>| path.and_then(|path| dunce::canonicalize(path).ok());
            assert_eq!(canonical_option(flag_value(&config,"--ple-gguf")),Some(ple));
            assert_eq!(canonical_option(config.pointer("/vision/mmproj").and_then(Value::as_str)),Some(projector));
            let features = crate::profiles::prepared_strata_features(server,id).unwrap();
            assert_eq!(features["vision"],true);
            assert_eq!(features["mtp"],false);
            assert_eq!(features["loop"],false);
            assert_eq!(features["dflash2Supported"],false);
        });
    }

    #[test]
    #[ignore = "requires an isolated server and local GSQ-RCO files, with no inference"]
    fn strata_prepares_gsq_with_the_shared_ple() {
        let server = std::env::var("NMS_DFLASH_TEST_ROOT").unwrap();
        let models = std::env::var("NMS_STRATA_MODEL_ROOT").unwrap();
        let main = std::env::var("NMS_STRATA_GSQ_MODEL").unwrap();
        let expected = dunce::canonicalize(std::env::var_os("NMS_STRATA_GSQ_PLE").unwrap()).unwrap();
        let (root, _, file) = inputs(&server, &models, &main).unwrap();
        let scratch = work(&root).unwrap();
        let resolved = plan(&root, &crate::strata_updates::control_dir(&root), &scratch.0, &file,None).unwrap();
        let summary = summarize(&resolved,&file);
        assert!(summary.can_prepare,"{:?}",summary.issues);
        assert_eq!(summary.model.as_deref(),Some("GSQ-RCO-IQ3_XXS"));
        assert_eq!(dunce::canonicalize(&summary.files[1]).unwrap(),expected);
        let id = tauri::async_runtime::block_on(prepare(server.clone(),models,main,None,None)).unwrap();
        let (_, config) = crate::profiles::existing_strata(Path::new(&server),&file,None).unwrap();
        assert_eq!(flag_value(&config,"--ple-gguf").and_then(|path| dunce::canonicalize(path).ok()),Some(expected));
        assert_eq!(config.pointer("/nmsBinding/build").and_then(Value::as_str),Some("GSQ-RCO-IQ3_XXS"));
        println!("Prepared test profile: {id}");
    }

    #[test]
    #[ignore = "requires internet and an isolated NMS root with current Strata Control"]
    fn strata_downloads_and_reuses_the_qwen4_draft_pack() {
        let server = PathBuf::from(std::env::var_os("NMS_DFLASH_TEST_ROOT").unwrap());
        let root = server.join("strata");
        let model = work(&root).unwrap();
        let profile = root.join("profiles").join(model.0.file_name().unwrap()).with_extension("json");
        fs::write(&profile, json!({
            "exe": "component:strata-q4-lite/strata-q4-lite",
            "nmsBinding": {"modelRoot": model.0, "family": "qwen4-35b-a3b"}
        }).to_string()).unwrap();
        let config = profile.to_str().unwrap();
        let result = (|| {
            let features = profile_features(&server, config)?;
            let fresh = features["dflash2"] == false;
            let events = std::cell::RefCell::new(Vec::new());
            ensure_dflash2(&server, config, |event| events.borrow_mut().push(event))?;
            if fresh {
                let events = events.borrow();
                if !events.iter().any(|e| e["stage"] == "downloading")
                    || !events.iter().any(|e| e["stage"] == "packing") {
                    return Err("Missing acquisition progress stages".into());
                }
            }
            events.borrow_mut().clear();
            ensure_dflash2(&server, config, |event| events.borrow_mut().push(event))?;
            if *events.borrow() != [json!({"stage":"checking"})] {
                return Err("Verified pack was not reused".into());
            }
            Ok::<_, String>(())
        })();
        fs::remove_file(profile).unwrap();
        result.unwrap();
    }

    #[test]
    #[ignore="requires local model files and an extracted copy of the official Strata Control archive"]
    fn strata_reads_native_and_split_models_using_control_without_loading_them() {
        let control=PathBuf::from(std::env::var_os("NMS_STRATA_CONTROL").unwrap());
        let native=PathBuf::from(std::env::var_os("NMS_STRATA_NATIVE_MODEL").unwrap());
        let gguf=PathBuf::from(std::env::var_os("NMS_STRATA_GGUF_MODEL").unwrap());
        let scratch=Scratch(std::env::temp_dir().join(format!("nms-strata-readonly-{:016x}",getrandom::u64().unwrap())),false);
        fs::create_dir(&scratch.0).unwrap();
        let native_plan=plan(&scratch.0,&control,&scratch.0,&native,None).unwrap();
        assert!(summarize(&native_plan,&native).can_prepare);
        let gguf_plan=plan(&scratch.0,&control,&scratch.0,&gguf,None).unwrap();
        let result=summarize(&gguf_plan,&gguf);
        assert!(result.can_prepare,"{:?}",result.issues);
        assert_eq!(result.files.len(),2);
        assert_eq!(result.model.as_deref(),Some("UD-Q4_K_XL"));
        let registry=serde_json::from_slice(&fs::read(control.join("data/settings-register.json")).unwrap()).unwrap();
        let matches=filter_settings(&registry,"attn");
        let settings=matches["settings"].as_array().unwrap();
        assert!(!settings.is_empty());
        assert!(settings.iter().all(|setting| matches!(setting["status"].as_str(),Some("default"|"opt-in")) && setting["docs"].is_string()));
    }
}
