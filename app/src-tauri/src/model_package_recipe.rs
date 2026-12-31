use serde::Deserialize;
use serde::Serialize;
use std::{fs, io::Read, path::{Path, PathBuf}, sync::LazyLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FileRole {
    Main,
    SplitPart,
    Projector,
    Draft,
    Ple,
    ControlVector,
    Auxiliary,
    Unsupported,
}

impl FileRole {
    pub(crate) fn is_auxiliary(self) -> bool {
        matches!(self, Self::Projector | Self::Draft | Self::Ple | Self::ControlVector | Self::Auxiliary)
    }
}

pub(crate) fn file_role(path: &str) -> FileRole {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
    let tokens: Vec<_> = name.split(['-', '_', '.']).collect();
    let is_strata = native_strata(&name);
    if !(is_strata || name.ends_with(".gguf") || crate::profiles::external_gguf_file(path)) {
        return FileRole::Unsupported;
    }
    if name.contains("mmproj") || is_strata && tokens.contains(&"vision") {
        FileRole::Projector
    } else if tokens.iter().any(|token| matches!(*token, "eagle3" | "draft" | "dflash" | "dflash2" | "mtp"))
        || name.contains("speculator") {
        FileRole::Draft
    } else if tokens.windows(2).any(|pair| matches!(pair, ["control", "vector"] | ["refusal", "direction"]))
        || tokens.contains(&"cvec") {
        FileRole::ControlVector
    } else if crate::profiles::external_weight_file(path) {
        FileRole::Ple
    } else if ["tokenizer", "vocab", "lora", "adapter"].iter().any(|part| name.contains(part))
        || is_strata && tokens.contains(&"loop") {
        FileRole::Auxiliary
    } else if split_descriptor(&name).is_some_and(|(_, index, _, _, _)| index != 1) {
        FileRole::SplitPart
    } else {
        FileRole::Main
    }
}

pub(crate) fn local_file_role(path: &Path) -> FileRole {
    let role = file_role(&path.to_string_lossy());
    if role != FileRole::Main || native_strata(&path.to_string_lossy()) {
        return role;
    }
    let Ok(meta) = crate::gguf_metadata::read_metadata(path) else { return role };
    match (meta["general.type"].as_str(), meta["general.architecture"].as_str()) {
        (Some("adapter"), _) | (_, Some("adapter")) => FileRole::Auxiliary,
        (_, Some("clip")) => FileRole::Projector,
        (_, Some("controlvector")) => FileRole::ControlVector,
        _ => role,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModelFileIssue {
    pub(crate) role: FileRole,
    pub(crate) path: PathBuf,
    pub(crate) blocking: bool,
}

/// Filename members of an ordinary llama.cpp split. Strata receives the file
/// set declared in its own run configuration, not synthesized shard names.
fn split_paths(main: &Path) -> Vec<PathBuf> {
    main.file_name().and_then(|name| name.to_str())
        .and_then(|name| split_parts(name).ok().flatten())
        .into_iter().flatten().map(|name| main.with_file_name(name)).collect()
}

pub(crate) fn local_file_issues(main: &Path) -> Vec<ModelFileIssue> {
    if !main.is_file() || file_role(&main.to_string_lossy()) != FileRole::Main
        || native_strata(&main.to_string_lossy()) {
        return Vec::new();
    }
    // Keep the names visible in the llama.cpp plan even when a separate PLE can
    // be used to prepare a missing split alias. The manual importer can do that.
    split_paths(main).into_iter().skip(1).filter(|path| !path.is_file())
        .map(|path| ModelFileIssue { role: FileRole::SplitPart, path, blocking: true }).collect()
}

fn configured_path(root: &Path, path: &str) -> PathBuf {
    root.join(path.trim().trim_matches('"'))
}

pub(crate) struct StrataBinding {
    pub(crate) files: Vec<PathBuf>,
    pub(crate) prepared: Option<PathBuf>,
}

pub(crate) fn strata_binding(root: &Path, run_config: &str) -> Result<StrataBinding, String> {
    let config = configured_path(root, run_config);
    let profile_store = dunce::canonicalize(root.join("strata/profiles"))
        .map_err(|_| "Strata-Profilordner fehlt.")?;
    let config = dunce::canonicalize(config).map_err(|_| "Strata-Konfiguration fehlt.")?;
    if !config.starts_with(profile_store) || !config.is_file() {
        return Err("Strata-Konfiguration liegt außerhalb des Profilordners.".into());
    }
    let mut bytes = Vec::new();
    const LIMIT: u64 = 2 * 1024 * 1024;
    fs::File::open(config).and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| "Strata-Konfiguration nicht lesbar.")?;
    if bytes.len() as u64 > LIMIT {
        return Err("Strata-Konfiguration zu groß.".into());
    }
    let config: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| "Strata-Konfiguration ungültig.")?;
    let files = config.pointer("/nmsBinding/files").and_then(serde_json::Value::as_array).into_iter().flatten()
        .filter_map(|file| file["path"].as_str()).map(PathBuf::from).collect();
    let prepared = config.pointer("/nmsBinding/preparedRoot").and_then(serde_json::Value::as_str)
        .and_then(|path| dunce::canonicalize(path).ok())
        .filter(|path| path.is_dir() && dunce::canonicalize(root.join("strata/prepared")).is_ok_and(|base|
            path.parent() == Some(base.as_path()) && path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("model-"))));
    Ok(StrataBinding { files, prepared })
}

pub(crate) fn profile_file_issues(
    root: &Path, model: &str, projector: Option<&str>, extra_shards: Option<&str>, draft: Option<&str>,
    strata_run_config: Option<&str>,
) -> Vec<ModelFileIssue> {
    let main = configured_path(root, model);
    let mut files = vec![(FileRole::Main, main.clone(), true)];
    if let Some(config) = strata_run_config {
        match strata_binding(root, config) {
            Ok(binding) => files.extend(binding.files.into_iter().filter(|path| *path != main).map(|path| {
                let role = file_role(&path.to_string_lossy());
                (if role == FileRole::Main { FileRole::Auxiliary } else { role }, path, true)
            })),
            Err(_) => return files.into_iter().filter(|(_, path, _)| !path.is_file())
                .chain([(FileRole::Auxiliary, configured_path(root, config), true)])
                .map(|(role, path, blocking)| ModelFileIssue { role, path, blocking }).collect(),
        }
    } else {
        files.extend(split_paths(&main).into_iter().skip(1).map(|part| (FileRole::SplitPart, part, true)));
        files.extend(extra_shards.into_iter().flat_map(|paths| paths.split(',')).filter(|part| !part.trim().is_empty())
            .map(|part| (FileRole::Ple, configured_path(root, part), true)));
        if let Some(projector) = projector.filter(|path| !path.is_empty()) {
            files.push((FileRole::Projector, configured_path(root, projector), true));
        }
        if let Some(draft) = draft.filter(|path| !path.is_empty()) {
            let draft = configured_path(root, draft);
            files.extend(split_paths(&draft).into_iter().skip(1).map(|part| (FileRole::Draft, part, true)));
            files.push((FileRole::Draft, draft, true));
        }
    }
    let mut seen = std::collections::HashSet::new();
    files.into_iter().filter(|(_, path, _)| !path.is_file() && seen.insert(path.clone()))
        .map(|(role, path, blocking)| ModelFileIssue { role, path, blocking }).collect()
}

#[derive(Deserialize)]
pub(crate) struct File {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default, rename = "strataBackends")]
    pub strata_backends: Vec<String>,
    #[serde(rename = "customStrata")]
    pub custom_strata: Option<Box<CustomStrata>>,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct CustomStrata {
    pub build: String,
    pub label: String,
    pub projector: Projector,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Projector {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Deserialize)]
pub(crate) struct Recipe {
    pub repo: String,
    pub revision: String,
    pub models: Vec<File>,
    pub alternatives: Vec<File>,
}

#[derive(Deserialize)]
pub(crate) struct StrataRecipe {
    pub repo: String,
    pub family: String,
    pub models: Vec<File>,
    pub alternatives: Vec<File>,
    pub optional: Vec<File>,
}

pub(crate) static STRATA_RECIPES: LazyLock<Vec<StrataRecipe>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../src/strata-packages.json")).expect("valid Strata package recipes")
});

pub(crate) fn strata_optional_file(path: &str) -> bool {
    STRATA_RECIPES.iter().any(|recipe| recipe.optional.iter().any(|file| file.path == path))
}

pub(crate) fn strata_local_recipe(family: &str) -> Option<&'static StrataRecipe> {
    STRATA_RECIPES.iter().find(|recipe| recipe.family == family)
}

pub(crate) static RECIPE: LazyLock<Recipe> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../src/ista-package.json")).expect("valid package recipe")
});

static EXTERNAL_PLE: LazyLock<Vec<Recipe>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../src/external-ple-packages.json")).expect("valid external PLE package recipes")
});

pub(crate) fn external_ple_recipe(repo: &str, revision: &str, path: &str) -> Option<(&'static Recipe, &'static File)> {
    let recipe = EXTERNAL_PLE.iter().find(|recipe| recipe.repo.eq_ignore_ascii_case(repo) && recipe.revision==revision)?;
    recipe.models.iter().find(|model| model.path==path).map(|model| (recipe,model))
}

pub(crate) fn verified_strata_recipe(main: &Path) -> Option<(&'static Recipe, &'static File, &'static CustomStrata)> {
    let name = main.file_name()?.to_str()?;
    let size = main.metadata().ok()?.len();
    EXTERNAL_PLE.iter().find_map(|recipe| {
        let file = recipe.models.iter().find(|file| file.path.eq_ignore_ascii_case(name) && file.size == size)?;
        Some((recipe, file, file.custom_strata.as_deref()?))
    })
}

pub(crate) fn model(path: &str) -> Option<&'static File> {
    let name = path.rsplit(['/', '\\']).next()?;
    RECIPE.models.iter().find(|file| file.path.eq_ignore_ascii_case(name))
}

pub(crate) fn ista_local(main: &Path) -> bool {
    let Some(name) = main.to_str() else { return false };
    let Some(pin) = model(name) else { return false };
    if let Some(info) = crate::hub::local_info(main) {
        return info["repo"].as_str().is_some_and(|repo| repo.eq_ignore_ascii_case(&RECIPE.repo));
    }
    main.metadata().is_ok_and(|metadata| metadata.len() == pin.size)
}

fn alias(main: &Path) -> PathBuf {
    main.with_file_name(main.file_name().unwrap().to_string_lossy().replace(
        "-00001-of-00002.", "-00002-of-00002.",
    ))
}

fn locate(main: &Path) -> Result<(PathBuf, &'static File), String> {
    let parent = main.parent().ok_or("Modellordner fehlt.")?;
    let alias = alias(main);
    let canonical_parent = dunce::canonicalize(parent).map_err(|_| "Modellordner nicht lesbar.")?;
    let mut candidates = Vec::new();
    for file in &RECIPE.alternatives {
        let name = file.path.rsplit('/').next().unwrap();
        let canonical = parent.join(&file.path);
        let q8_alias = (name == "Qwen4-35B-A3B-ngram-Q8_0.gguf")
            .then(|| parent.join("Qwen4-35B-A3B-UD-Q6_K_XL-00002-of-00002.gguf"));
        for path in [canonical, parent.join(name), alias.clone()].into_iter().chain(q8_alias) {
            if path.symlink_metadata().is_ok_and(|info| info.is_file() && info.len() == file.size)
                && dunce::canonicalize(&path).is_ok_and(|path| path.starts_with(&canonical_parent))
            {
                candidates.push((path, file));
            }
        }
    }
    if let Some(position) = candidates.iter().position(|(path, _)| path == &alias) {
        return Ok(candidates.swap_remove(position));
    }
    candidates.dedup_by(|(_,first),(_,second)| first.sha256 == second.sha256);
    if candidates.len() > 1 {
        return Err("Mehrere n-Gram-Dateien gefunden. Wähle die gewünschte Datei beim manuellen Hinzufügen aus.".into());
    }
    candidates.pop().ok_or_else(|| format!(
        "Modell ist unvollständig. Benötigt wird {} oder {}.",
        RECIPE.alternatives[0].path, RECIPE.alternatives[1].path
    ))
}

pub(crate) fn check(main: &Path) -> Result<(), String> {
    locate(main).map(|_| ())
}

pub(crate) fn prepare(main: &Path, selected: Option<&Path>) -> Result<(), String> {
    let main_file = model(&main.to_string_lossy()).ok_or("Unbekannte Paketregel.")?;
    let (source, table) = if let Some(selected) = selected {
        let size = selected.metadata().map_err(|_| "n-Gram-Datei nicht lesbar.")?.len();
        let table = RECIPE.alternatives.iter().find(|table| table.size == size)
            .ok_or("Die gewählte Datei hat keine passende n-Gram-Dateigröße.")?;
        (selected.to_owned(), table)
    } else {
        locate(main)?
    };
    crate::hub::verify_checksum(main, &main_file.sha256)
        .map_err(|error| format!("Hauptdatei stimmt nicht mit der geprüften Paketregel überein: {error}"))?;
    crate::hub::verify_checksum(&source, &table.sha256)
        .map_err(|error| format!("n-Gram-Datei stimmt nicht mit der geprüften Paketregel überein: {error}"))?;
    let destination = alias(main);
    if source != destination {
        if destination.exists() {
            crate::hub::verify_checksum(&destination, &table.sha256)
                .map_err(|_| "Am Ziel liegt bereits ein anderer zweiter Modellteil. Die Datei bleibt erhalten.")?;
        } else {
            std::fs::hard_link(&source, &destination)
                .map_err(|error| format!("Zweiter Modellteil konnte nicht verknüpft werden: {error}"))?;
        }
        crate::hub::record_split_alias(&source, &destination)?;
    }
    Ok(())
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LocalPlePlan {
    pub(crate) required: bool,
    pub(crate) candidates: Vec<PathBuf>,
}

pub(crate) fn external_qwen4_ple(main: &Path) -> Result<Option<crate::gguf_metadata::Qwen4Ple>, String> {
    let name = main.file_name().and_then(|n| n.to_str()).ok_or("Ungültiger Modellname.")?;
    if native_strata(name) || split_parts(name)?.is_some_and(|parts|
        parts.len() != 2 || main.with_file_name(&parts[1]).exists())
        || !crate::gguf_metadata::read_metadata(main).is_ok_and(|meta|
            meta["general.architecture"].is_null() || meta["general.architecture"] == "qwen4exp")
    {
        return Ok(None);
    }
    let layout = crate::gguf_metadata::qwen4_ple(main)?;
    if layout.as_ref().is_some_and(|layout| layout.standalone_table) {
        return Err("Diese GGUF-Datei ist eine PLE-Tabelle und kein Hauptmodell.".into());
    }
    Ok(layout.filter(|layout| !layout.has_table))
}

fn compatible_table(root: &Path, main: &Path, layout: &crate::gguf_metadata::Qwen4Ple, table: &Path) -> bool {
    if table == main || !table.starts_with(root) || !table.is_file() {
        return false;
    }
    if let Some((main_info, table_info)) = crate::hub::local_info(main).zip(crate::hub::local_info(table))
        && (main_info["repo"] != table_info["repo"] || main_info["revision"] != table_info["revision"])
    {
        return false;
    }
    let split = main.file_name().and_then(|name| name.to_str()).and_then(split_descriptor).is_some();
    crate::gguf_metadata::qwen4_ple(table).is_ok_and(|header| header.is_some_and(|header| {
        if split { layout.accepts_second_part(&header) } else { layout.accepts(&header) }
    }))
}

pub(crate) fn prepare_detected_split(root: &Path, main: &Path, table: &Path) -> Result<(), String> {
    let name = main.file_name().and_then(|name| name.to_str()).ok_or("Ungültiger Modellname.")?;
    let parts = split_parts(name)?.filter(|parts| parts.len() == 2).ok_or("Nur der zweite Teil eines zweiteiligen Modells kann durch die n-Gram-Datei bereitgestellt werden.")?;
    let layout = crate::gguf_metadata::qwen4_ple(main)?.ok_or("PLE-Geometrie der Hauptdatei fehlt.")?;
    if !compatible_table(root, main, &layout, table) {
        return Err("Die ausgewählte Datei ist kein passender zweiter PLE-Modellteil.".into());
    }
    let destination = main.with_file_name(&parts[1]);
    if table == destination {
        return Ok(());
    }
    match std::fs::hard_link(table, &destination) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            if !destination.symlink_metadata().is_ok_and(|metadata| metadata.is_file())
                || crate::hub::file_sha256(table, |_| Ok(()))? != crate::hub::file_sha256(&destination, |_| Ok(()))?
            {
                return Err("Am Ziel liegt bereits ein anderer zweiter Modellteil. Die Datei bleibt erhalten.".into());
            }
        }
        Err(_) => return Err("Zweiter Modellteil konnte nicht verknüpft werden.".into()),
    }
    crate::hub::record_split_alias(table, &destination)
}

fn nearby_tables(root: &Path, main: &Path, layout: &crate::gguf_metadata::Qwen4Ple) -> Result<Vec<PathBuf>, String> {
    let folder = main.parent().ok_or("Modellordner fehlt.")?;
    let mut candidates = Vec::new();
    let folders = [folder.to_owned(), folder.join("ngram"), folder.join("ple"), folder.join("engram")];
    for subfolder in folders {
        if !subfolder.symlink_metadata().is_ok_and(|info| info.is_dir() && !info.file_type().is_symlink()) {
            continue;
        }
        let canonical = dunce::canonicalize(&subfolder).map_err(|_| "Modellordner nicht lesbar.")?;
        if !canonical.starts_with(folder) || !canonical.starts_with(root) {
            continue;
        }
        for (index, entry) in std::fs::read_dir(canonical).map_err(|_| "Modellordner nicht lesbar.")?.enumerate() {
            if index >= 256 {
                return Err("Zu viele Dateien für die automatische PLE-Suche. Wähle die PLE-Datei aus.".into());
            }
            let entry = entry.map_err(|_| "Modellordner nicht lesbar.")?;
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let path = entry.path();
            if !(path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
                || crate::profiles::external_gguf_file(&path.to_string_lossy()))
            {
                continue;
            }
            if let Ok(path) = dunce::canonicalize(path)
                && compatible_table(root, main, layout, &path)
            {
                candidates.push(path);
            }
        }
    }
    candidates.sort();
    candidates.dedup();
    Ok(candidates)
}

#[tauri::command]
pub(crate) async fn inspect_local_ple(model_root: String, model_file: String) -> Result<LocalPlePlan, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = dunce::canonicalize(&model_root).map_err(|_| "Modellordner nicht lesbar.")?;
        let main = dunce::canonicalize(model_file).map_err(|_| "Modelldatei nicht lesbar.")?;
        if !root.is_dir() || !main.starts_with(&root) || !main.is_file() {
            return Err("Die Modelldatei liegt nicht im gewählten Modellordner.".into());
        }
        let Some(layout) = external_qwen4_ple(&main)? else { return Ok(LocalPlePlan::default()); };
        Ok(LocalPlePlan { required: true, candidates: nearby_tables(&root, &main, &layout)? })
    }).await.map_err(|_| "PLE-Prüfung konnte nicht abgeschlossen werden.")?
}

pub(crate) fn resolve_external_ple(root: &Path, main: &Path, shards: Option<&str>, selected: Option<&str>) -> Result<Option<String>, String> {
    let Some(layout) = external_qwen4_ple(main)? else {
        return if selected.is_some() {
            Err("Diese PLE-Datei konnte keinem unterstützten Modelllayout zugeordnet werden.".into())
        } else {
            Ok(shards.map(str::to_owned))
        };
    };
    let selected = selected.or(shards);
    let table = if let Some(path) = selected {
        let table = dunce::canonicalize(path).map_err(|_| "Zusatzdatei zum Modell nicht lesbar.")?;
        if !compatible_table(root, main, &layout, &table) {
            return Err("Die ausgewählte Datei enthält keine passende PLE-Tabelle für dieses Modell.".into());
        }
        table
    } else {
        let mut candidates = nearby_tables(root, main, &layout)?;
        match candidates.len() {
            1 => candidates.pop().unwrap(),
            0 => return Err("Dieses Modell benötigt eine passende externe PLE-GGUF-Datei.".into()),
            _ => return Err("Mehrere n-Gram-Dateien gefunden. Wähle die gewünschte Datei beim manuellen Hinzufügen aus.".into()),
        }
    };
    let path = table.to_string_lossy().replace('\\', "/");
    if path.contains([',', '\r', '\n', '#', ';']) {
        return Err("Dateipfad enthält für das Profil ungeeignete Zeichen.".into());
    }
    Ok(Some(path))
}

/// Returns filenames relative to the main file's directory.
pub(crate) fn split_parts(name: &str) -> Result<Option<Vec<String>>, String> {
    let Some((prefix, index, total, separator, extension)) = split_descriptor(name) else { return Ok(None) };
    if index != 1 || !(2..=256).contains(&total) {
        return Err("Bitte den ersten Teil eines vollständigen Modells auswählen.".into());
    }
    Ok(Some((1..=total).map(|part| format!("{prefix}-{part:05}{separator}{total:05}.{extension}")).collect()))
}

// Match the complete conventional suffix rather than treating an ordinary
// model name like "Book-of-Things.gguf" as a broken split.
fn split_descriptor(name: &str) -> Option<(&str, u32, u32, &str, &str)> {
    let offset = name.as_bytes().windows(4).rposition(|bytes| bytes.eq_ignore_ascii_case(b"-of-"))?;
    let (left, rest) = name.split_at(offset);
    let (separator, right) = rest.split_at(4);
    let (prefix, index) = left.rsplit_once('-')?;
    let (count, extension) = right.split_once('.')?;
    if !extension.eq_ignore_ascii_case("gguf") || prefix.is_empty()
        || ![index, count].iter().all(|value| value.len() == 5 && value.bytes().all(|byte| byte.is_ascii_digit())) {
        return None;
    }
    Some((prefix, index.parse().ok()?, count.parse().ok()?, separator, extension))
}

pub(crate) fn split_main(path: &Path) -> Result<Option<PathBuf>, String> {
    let name = path.file_name().and_then(|name| name.to_str()).ok_or("Modellname ist ungültig.")?;
    let Some((prefix, index, count, separator, extension)) = split_descriptor(name) else { return Ok(None) };
    if !(2..=256).contains(&count) || !(1..=count).contains(&index) {
        return Err("Ungültiger Name der Teildatei.".into());
    }
    Ok(Some(path.with_file_name(format!("{prefix}-00001{separator}{count:05}.{extension}"))))
}

pub(crate) fn native_strata(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("strata"))
}

pub(crate) fn auxiliary_strata(path: &str) -> bool {
    native_strata(path) && file_role(path).is_auxiliary()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn shared_file_roles_keep_muse_control_vectors_and_drafts_out_of_main_models() {
        use FileRole::*;
        let cases = [
            ("Muse-Glimmer-1.5-30B-refusal-direction.gguf", ControlVector),
            ("nested/Muse-Glimmer-1.5-30B-IQ2_XS.gguf", Main),
            ("nested/mmproj-Muse-BF16.gguf", Projector),
            ("nested/dflash-Muse-Q4_K.gguf", Draft),
            ("ngram/Qwen-table-Q8_0.gguf", Ple),
            ("gguf/no-ple-Qwen-Q4.gguf", Main),
            ("book-of-things.gguf", Main),
            ("model-00002-of-00003.gguf", SplitPart),
            ("native-loop.strata", Auxiliary),
        ];
        for (path, role) in cases { assert_eq!(file_role(path), role, "{path}"); }
        assert!(split_parts("book-of-things.gguf").unwrap().is_none());
        assert_eq!(split_parts("model-00001-OF-00002.GGUF").unwrap().unwrap(),
            ["model-00001-OF-00002.GGUF", "model-00002-OF-00002.GGUF"]);
    }

    #[test]
    fn profile_issues_follow_the_runtime_file_plan() {
        let root = std::env::temp_dir().join(format!("nms-file-plan-{}", getrandom::u64().unwrap()));
        let models = root.join("models");
        let strata = root.join("strata/profiles");
        fs::create_dir_all(&models).unwrap();
        fs::create_dir_all(&strata).unwrap();
        let main = models.join("model-00001-of-00002.gguf");
        let alias = models.join("model-00002-of-00002.gguf");
        let table = models.join("ngram.gguf");
        let config = strata.join("test.json");
        fs::write(&main, b"model").unwrap();
        fs::write(&table, b"table").unwrap();
        fs::write(&config, serde_json::to_vec(&serde_json::json!({"nmsBinding": {"files": [
            {"path": main}, {"path": table}
        ]}})).unwrap()).unwrap();
        let main = main.to_str().unwrap();
        let source = config.to_str().unwrap();
        assert_eq!(profile_file_issues(&root, main, None, None, None, None),
            [ModelFileIssue {role: FileRole::SplitPart, path: alias, blocking: true}]);
        assert!(profile_file_issues(&root, main, None, None, None, Some(source)).is_empty());
        fs::remove_file(&table).unwrap();
        assert_eq!(profile_file_issues(&root, main, None, None, None, Some(source)),
            [ModelFileIssue {role: FileRole::Ple, path: table, blocking: true}]);
        fs::remove_file(main).unwrap();
        fs::remove_file(config).unwrap();
        for directory in [strata, root.join("strata"), models, root] { fs::remove_dir(directory).unwrap(); }
    }

    fn gguf(path: &Path, table: bool, width: u32) {
        write_gguf(path, table, width, None);
    }

    fn write_gguf(path: &Path, table: bool, width: u32, split: Option<u32>) {
        fn string(bytes: &mut Vec<u8>, value: &str) {
            bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
            bytes.extend_from_slice(value.as_bytes());
        }
        let mut bytes = b"GGUF".to_vec();
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&1u64.to_le_bytes());
        let has_geometry = !table || split.is_none();
        let fields = u64::from(has_geometry) * 4 + u64::from(split.is_some()) * 3;
        bytes.extend_from_slice(&fields.to_le_bytes());
        if has_geometry {
            string(&mut bytes, "general.architecture");
            bytes.extend_from_slice(&8u32.to_le_bytes());
            string(&mut bytes, "qwen4exp");
            for (key, value) in [
                ("qwen4exp.embedding_length_per_layer_input", width),
                ("qwen4exp.ple.head_offsets", 0),
                ("qwen4exp.ple.head_vocab_sizes", 4),
            ] {
                string(&mut bytes, key);
                bytes.extend_from_slice(&4u32.to_le_bytes());
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        if let Some(part) = split {
            for (key, value) in [("split.no", part), ("split.count", 2), ("split.tensors.count", 2)] {
                string(&mut bytes, key);
                bytes.extend_from_slice(&4u32.to_le_bytes());
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        string(&mut bytes, if table { "per_layer_token_embd.weight" } else { "token_embd.weight" });
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend_from_slice(&(width as u64).to_le_bytes());
        bytes.extend_from_slice(&4u64.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
        bytes.extend_from_slice(&0u64.to_le_bytes());
        bytes.resize(bytes.len().next_multiple_of(32) + width as usize * 8, 0);
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn links_verified_ple_second_part_without_overwriting_other_files() {
        let root = std::env::temp_dir().join(format!("nms-ple-split-{}", getrandom::u64().unwrap()));
        fs::create_dir(&root).unwrap();
        let root = dunce::canonicalize(root).unwrap();
        let main = root.join("vendor-model-00001-of-00002.gguf");
        let table = root.join("vendor-ngram.gguf");
        let alias = root.join("vendor-model-00002-of-00002.gguf");
        write_gguf(&main, false, 32, Some(0));
        write_gguf(&table, true, 32, Some(0));
        assert!(prepare_detected_split(&root, &main, &table).is_err());
        write_gguf(&table, true, 64, Some(1));
        assert!(prepare_detected_split(&root, &main, &table).is_err());
        write_gguf(&table, true, 32, Some(1));
        fs::write(&alias, b"other").unwrap();
        assert!(prepare_detected_split(&root, &main, &table).is_err());
        assert_eq!(fs::read(&alias).unwrap(), b"other");
        fs::remove_file(&alias).unwrap();
        prepare_detected_split(&root, &main, &table).unwrap();
        assert_eq!(fs::read(&alias).unwrap(), fs::read(&table).unwrap());
        assert!(prepare_detected_split(&root, &main, &table).is_ok());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn resolves_renamed_ple_by_layout_and_rejects_bad_or_ambiguous_pairs() {
        let folder = std::env::temp_dir().join(format!("nms-ple-{}", getrandom::u64().unwrap()));
        fs::create_dir(&folder).unwrap();
        let folder = dunce::canonicalize(folder).unwrap();
        let main = folder.join("model.gguf");
        let table = folder.join("weights.gguf");
        let another = folder.join("another.gguf");
        gguf(&main, false, 32);
        assert!(resolve_external_ple(&folder, &main, None, None).is_err());
        gguf(&table, true, 64);
        assert!(resolve_external_ple(&folder, &main, None, table.to_str()).is_err());
        gguf(&table, true, 32);
        assert_eq!(resolve_external_ple(&folder,&main,None,None).unwrap(),Some(table.to_string_lossy().replace('\\',"/")));
        gguf(&another, true, 32);
        assert!(resolve_external_ple(&folder,&main,None,None).is_err());
        assert!(resolve_external_ple(&folder,&main,None,table.to_str()).unwrap().is_some());
        assert!(external_qwen4_ple(&table).is_err());
        fs::OpenOptions::new().write(true).open(&table).unwrap().set_len(10).unwrap();
        assert!(resolve_external_ple(&folder, &main, None, table.to_str()).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    #[ignore="reads the selected local Orca-RCO files without loading or modifying the model"]
    fn reads_real_orca_external_ple() {
        let main = dunce::canonicalize(std::env::var_os("NMS_TEST_ORCA_GGUF").expect("select a local Orca-RCO GGUF")).unwrap();
        let root = main.parent().unwrap();
        let expected = root.join("ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf");
        let path = resolve_external_ple(root,&main,None,None).unwrap().unwrap();
        assert_eq!(dunce::canonicalize(path).unwrap(),dunce::canonicalize(expected).unwrap());
    }
}
