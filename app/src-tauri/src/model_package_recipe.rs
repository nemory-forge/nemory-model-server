use serde::Deserialize;
use std::{path::{Path, PathBuf}, sync::LazyLock};

#[derive(Deserialize)]
pub(crate) struct File {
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

pub(crate) static RECIPE: LazyLock<Recipe> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../src/ista-package.json")).expect("valid package recipe")
});

pub(crate) fn model(path: &str) -> Option<&'static File> {
    let name = path.rsplit(['/', '\\']).next()?;
    RECIPE.models.iter().find(|file| file.path.eq_ignore_ascii_case(name))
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
        for path in [parent.join(&file.path), parent.join(name), alias.clone()] {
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
            return crate::hub::verify_checksum(&destination, &table.sha256)
                .map_err(|_| "Am Ziel liegt bereits ein anderer zweiter Modellteil. Die Datei bleibt erhalten.".into());
        }
        std::fs::hard_link(source, destination)
            .map_err(|error| format!("Zweiter Modellteil konnte nicht verknüpft werden: {error}"))?;
    }
    Ok(())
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
