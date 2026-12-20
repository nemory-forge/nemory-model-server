use serde::Deserialize;
use serde::Serialize;
use std::{path::{Path, PathBuf}, sync::LazyLock};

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
    let split = main.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.contains("-of-"));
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
    let Some((left, right)) = name.rsplit_once("-of-") else { return Ok(None) };
    let (prefix, index) = left.rsplit_once('-').ok_or("Ungültiger Name der Teildatei.")?;
    let (count, extension) = right.split_once('.').ok_or("Ungültiger Name der Teildatei.")?;
    let valid_count = count.len() == 5 && count.bytes().all(|byte| byte.is_ascii_digit());
    let total = count.parse::<u32>().ok().filter(|total| (2..=256).contains(total));
    let total = total.filter(|_| valid_count && index == "00001" && extension.eq_ignore_ascii_case("gguf"))
        .ok_or("Bitte den ersten Teil eines vollständigen Modells auswählen.")?;
    Ok(Some((1..=total).map(|part| format!("{prefix}-{part:05}-of-{total:05}.{extension}")).collect()))
}

pub(crate) fn native_strata(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("strata"))
}

pub(crate) fn auxiliary_strata(path: &str) -> bool {
    if !native_strata(path) { return false; }
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
    name.split(['-', '_', '.']).any(|token| matches!(token,"mtp"|"vision"|"mmproj"|"draft"|"dflash"|"dflash2"|"engram"|"ple"|"loop"|"tokenizer"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
