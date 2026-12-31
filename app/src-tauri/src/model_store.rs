use crate::hub;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::Mutex,
    time::UNIX_EPOCH,
};

const DIR: &str = ".nms-store";
static WRITE: Mutex<()> = Mutex::new(());
static FILE_HASHES: std::sync::LazyLock<
    Mutex<std::collections::HashMap<PathBuf, (Stamp, String)>>,
> = std::sync::LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));

fn fail() -> String {
    "Der gemeinsame Modellspeicher ist nicht verfügbar.".into()
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn subdirectory(parent: &Path, name: &str, create: bool) -> Result<Option<PathBuf>, String> {
    let path = parent.join(name);
    if create
        && let Err(error) = fs::create_dir(&path)
        && error.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(fail());
    }
    match fs::symlink_metadata(&path) {
        Ok(stat)
            if stat.is_dir()
                && !stat.file_type().is_symlink()
                && dunce::canonicalize(&path).ok().as_deref() == Some(path.as_path()) =>
        {
            Ok(Some(path))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(fail()),
    }
}

fn objects(root: &Path, create: bool) -> Result<Option<PathBuf>, String> {
    let Some(store) = subdirectory(root, DIR, create)? else {
        return Ok(None);
    };
    subdirectory(&store, "objects", create)
}

pub(crate) fn is_internal(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(DIR))
}
#[cfg(all(windows, any(test, feature = "self-installer")))]
pub(crate) fn managed_anchor(relative: &Path) -> bool {
    let Some(name) = relative.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    digest(name)
        && relative.parent().is_some_and(|parent| {
            parent
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("objects"))
                && parent
                    .parent()
                    .is_some_and(|store| is_internal(store) && store.components().count() == 1)
        })
}
pub(crate) fn layout_directory(root: &Path, key: &str) -> Result<PathBuf, String> {
    if !digest(key) {
        return Err(fail());
    }
    let store = subdirectory(root, DIR, true)?.ok_or_else(fail)?;
    let layouts = subdirectory(&store, "layouts", true)?.ok_or_else(fail)?;
    subdirectory(&layouts, key, true)?.ok_or_else(fail)
}

pub(crate) fn link_layout_file(
    source: &Path,
    destination: &Path,
    sha: &str,
    size: u64,
) -> Result<(), String> {
    let _lock = WRITE.lock().map_err(|_| fail())?;
    if let Some(file) = regular(destination)? {
        let current = stamp(&file)?;
        let original = regular(source)?.ok_or_else(fail)?;
        if current.bytes == size
            && (same_file(&current, &stamp(&original)?)
                || hub::verify_checksum(destination, sha).is_ok())
        {
            return Ok(());
        }
        return Err("Ein vorhandener Paketpfad passt nicht zu den geprüften Dateien.".into());
    }
    fs::hard_link(source,destination).map_err(|_| "Das mehrteilige Modell benötigt einen Modellordner mit Unterstützung für Dateiverknüpfungen.".into())
}

fn regular(path: &Path) -> Result<Option<File>, String> {
    match fs::symlink_metadata(path) {
        Ok(stat) if stat.is_file() && !stat.file_type().is_symlink() => {
            File::open(path).map(Some).map_err(|_| fail())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(fail()),
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Stamp {
    volume: String,
    file: String,
    links: u64,
    bytes: u64,
    modified: String,
}

#[cfg(windows)]
fn identity(handle: &File) -> std::io::Result<(u64, u64, u64)> {
    use std::{mem::zeroed, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((
        info.dwVolumeSerialNumber.into(),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        info.nNumberOfLinks.into(),
    ))
}

#[cfg(unix)]
fn identity(handle: &File) -> std::io::Result<(u64, u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = handle.metadata()?;
    Ok((metadata.dev(), metadata.ino(), metadata.nlink()))
}

fn stamp(handle: &File) -> Result<Stamp, String> {
    let (volume, file, links) = identity(handle).map_err(|_| fail())?;
    let metadata = handle.metadata().map_err(|_| fail())?;
    let modified = metadata
        .modified()
        .map_err(|_| fail())?
        .duration_since(UNIX_EPOCH)
        .map_err(|_| fail())?
        .as_nanos();
    Ok(Stamp {
        volume: volume.to_string(),
        file: file.to_string(),
        links,
        bytes: metadata.len(),
        modified: modified.to_string(),
    })
}

/// A scan can reuse a previous hash while the file identity and metadata match.
pub(crate) fn scanned_hash(path: &Path) -> Result<String, String> {
    let before = stamp(&regular(path)?.ok_or_else(fail)?)?;
    if let Some((_, sha)) = FILE_HASHES
        .lock()
        .map_err(|_| fail())?
        .get(path)
        .filter(|(known, _)| known == &before)
    {
        return Ok(sha.clone());
    }
    let sha = hub::file_sha256(path, |_| Ok(()))?;
    if stamp(&regular(path)?.ok_or_else(fail)?)? != before {
        return Err(fail());
    }
    let mut files = FILE_HASHES.lock().map_err(|_| fail())?;
    if files.len() >= 1024 {
        files.clear();
    }
    files.insert(path.to_owned(), (before, sha.clone()));
    Ok(sha)
}

fn same_file(a: &Stamp, b: &Stamp) -> bool {
    a.volume == b.volume && a.file == b.file
}

fn checked(root: &Path, path: &Path) -> Result<(), String> {
    let parent = path.parent().ok_or_else(fail)?;
    if !parent.starts_with(root) || dunce::canonicalize(parent).ok().as_deref() != Some(parent) {
        return Err(fail());
    }
    Ok(())
}

/// Keep one anchor for verified bytes while preserving every runtime path.
/// A filesystem without hard links keeps the regular download paths.
pub(crate) fn remember_verified(root: &Path, source: &Path, sha: &str) {
    if !digest(sha) || checked(root, source).is_err() {
        return;
    }
    if let Ok(_lock) = WRITE.lock()
        && let Ok(Some(folder)) = objects(root, true)
        && regular(source).is_ok_and(|file| file.is_some())
    {
        let _ = fs::hard_link(source, folder.join(sha));
    }
}

pub(crate) fn may_reuse(root: &Path, sha: &str, size: u64) -> bool {
    digest(sha)
        && objects(root, false).ok().flatten().is_some_and(|folder| {
            fs::symlink_metadata(folder.join(sha))
                .is_ok_and(|file| file.is_file() && file.len() == size)
        })
}

/// Existing bytes are checked before a new package path can refer to them.
pub(crate) fn reuse(root: &Path, target: &Path, sha: &str, size: u64) -> Result<bool, String> {
    if !digest(sha) {
        return Ok(false);
    }
    checked(root, target)?;
    let _lock = WRITE.lock().map_err(|_| fail())?;
    let Some(folder) = objects(root, false)? else {
        return Ok(false);
    };
    let object = folder.join(sha);
    let Some(handle) = regular(&object)? else {
        return Ok(false);
    };
    let before = stamp(&handle)?;
    if before.bytes != size
        || hub::verify_checksum(&object, sha).is_err()
        || regular(&object)?
            .map(|file| stamp(&file))
            .transpose()?
            .as_ref()
            != Some(&before)
    {
        return Ok(false);
    }
    match fs::hard_link(&object, target) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(_) => Ok(false),
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Object {
    sha256: String,
    stamp: Stamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    shared_bytes: u64,
    reclaimable_bytes: u64,
    reclaimable: Vec<Object>,
}

fn usage(root: &Path) -> Result<Usage, String> {
    let mut result = Usage {
        shared_bytes: 0,
        reclaimable_bytes: 0,
        reclaimable: vec![],
    };
    let Some(folder) = objects(root, false)? else {
        return Ok(result);
    };
    for entry in fs::read_dir(folder).map_err(|_| fail())? {
        let entry = entry.map_err(|_| fail())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !digest(&name) {
            continue;
        }
        let Some(handle) = regular(&entry.path()).ok().flatten() else {
            continue;
        };
        let stamp = stamp(&handle)?;
        result.shared_bytes = result.shared_bytes.saturating_add(stamp.bytes);
        if stamp.links == 1 {
            result.reclaimable_bytes = result.reclaimable_bytes.saturating_add(stamp.bytes);
            result.reclaimable.push(Object {
                sha256: name,
                stamp,
            });
        }
    }
    result.reclaimable.sort_by(|a, b| a.sha256.cmp(&b.sha256));
    Ok(result)
}

fn root(model_root: &str) -> Result<PathBuf, String> {
    dunce::canonicalize(model_root)
        .ok()
        .filter(|path| path.is_dir())
        .ok_or_else(fail)
}

#[tauri::command]
pub async fn model_store_usage(model_root: String) -> Result<Usage, String> {
    tauri::async_runtime::spawn_blocking(move || usage(&root(&model_root)?))
        .await
        .map_err(|_| fail())?
}

#[tauri::command]
pub async fn reclaim_model_store(
    model_root: String,
    expected: Vec<Object>,
) -> Result<Usage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _lock = WRITE.lock().map_err(|_| fail())?;
        let root = root(&model_root)?;
        let reviewed = usage(&root)?;
        if reviewed.reclaimable != expected {
            return Err("Der Modellspeicher hat sich geändert. Bitte die Bereinigung erneut prüfen.".into());
        }
        if let Some(folder) = objects(&root, false)? {
            for entry in expected {
                let path = folder.join(entry.sha256);
                let handle = regular(&path)?.ok_or_else(fail)?;
                if stamp(&handle)? != entry.stamp {
                    return Err("Der Modellspeicher hat sich geändert. Bitte die Bereinigung erneut prüfen.".into());
                }
                // Removing the anchor cannot remove a model alias, even if a
                // different instance adds a hard link after this last check.
                fs::remove_file(path).map_err(|_| fail())?;
            }
        }
        usage(&root)
    }).await.map_err(|_| fail())?
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Adoption {
    sha256: String,
    paths: Vec<PathBuf>,
    stamps: Vec<Stamp>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptionPreview {
    candidates: Vec<Adoption>,
    savings_bytes: u64,
}

fn preview(root: &Path) -> Result<AdoptionPreview, String> {
    let mut by_digest = std::collections::BTreeMap::<(String, u64), Vec<(PathBuf, Stamp)>>::new();
    for path in hub::model_files(root)? {
        let Some((sha, size)) = hub::recorded_identity(&path).filter(|(sha, _)| digest(sha)) else {
            continue;
        };
        let Some(file) = regular(&path)? else {
            continue;
        };
        by_digest
            .entry((sha, size))
            .or_default()
            .push((path, stamp(&file)?));
    }
    let mut result = AdoptionPreview {
        candidates: vec![],
        savings_bytes: 0,
    };
    for ((sha256, size), mut files) in by_digest {
        files.sort_by(|a, b| a.0.cmp(&b.0));
        if files.len() < 2 {
            continue;
        }
        let distinct = files.iter().filter(|(_, stamp)| stamp.links == 1).count();
        let existing_cluster = files.iter().any(|(_, stamp)| stamp.links > 1);
        let replaceable = distinct.saturating_sub(usize::from(!existing_cluster));
        if replaceable == 0 {
            continue;
        }
        result.savings_bytes = result
            .savings_bytes
            .saturating_add(size.saturating_mul(replaceable as u64));
        let (paths, stamps) = files.into_iter().unzip();
        result.candidates.push(Adoption {
            sha256,
            paths,
            stamps,
        });
    }
    Ok(result)
}

#[tauri::command]
pub async fn preview_model_store_adoption(model_root: String) -> Result<AdoptionPreview, String> {
    tauri::async_runtime::spawn_blocking(move || preview(&root(&model_root)?))
        .await
        .map_err(|_| fail())?
}

#[cfg(windows)]
fn replace_link(staged: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    if unsafe {
        MoveFileExW(
            wide(staged).as_ptr(),
            wide(destination).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(unix)]
fn replace_link(staged: &Path, destination: &Path) -> std::io::Result<()> {
    fs::rename(staged, destination)
}

fn adopt(root: &Path, expected: Vec<Adoption>) -> Result<AdoptionPreview, String> {
    let _lock = WRITE.lock().map_err(|_| fail())?;
    if preview(root)?.candidates != expected {
        return Err(
            "Der Modellspeicher hat sich geändert. Bitte die Zusammenführung erneut prüfen.".into(),
        );
    }
    if expected.is_empty() {
        return preview(root);
    }
    let folder = objects(root, true)?.ok_or_else(fail)?;
    for group in expected {
        for path in &group.paths {
            checked(root, path)?;
            hub::verify_checksum(path, &group.sha256).map_err(|_| {
                format!(
                    "Die Prüfsumme der vorhandenen Datei stimmt nicht: {}",
                    path.display()
                )
            })?;
        }
        let object = folder.join(&group.sha256);
        if regular(&object)?.is_none() {
            let source = group
                .stamps
                .iter()
                .position(|stamp| stamp.links > 1)
                .unwrap_or(0);
            fs::hard_link(&group.paths[source], &object).map_err(|_| fail())?;
        }
        hub::verify_checksum(&object, &group.sha256)?;
        let origin = stamp(&File::open(&object).map_err(|_| fail())?)?;
        for (path, before) in group.paths.iter().zip(&group.stamps) {
            if same_file(&origin, before) || before.links != 1 {
                continue;
            }
            let handle = regular(path)?.ok_or_else(fail)?;
            if stamp(&handle)? != *before {
                return Err("Eine Modelldatei wurde während der Prüfung verändert.".into());
            }
            drop(handle);
            let staged = path.with_extension(format!("nms-link-{}", hub::new_job_id()));
            fs::hard_link(&object, &staged).map_err(|_| fail())?;
            let moved = replace_link(&staged, path);
            if moved.is_err() {
                let _ = fs::remove_file(staged);
            }
            moved.map_err(|error| {
                format!(
                    "Eine Datei konnte nicht zusammengeführt werden und bleibt erhalten. ({error})"
                )
            })?;
        }
    }
    preview(root)
}

#[tauri::command]
pub async fn adopt_model_store_copies(
    server_root: String,
    model_root: String,
    expected: Vec<Adoption>,
) -> Result<AdoptionPreview, String> {
    let _guard = crate::OperationGuard::acquire()?;
    let owner = crate::ownership::check(server_root).await?;
    if owner.router || owner.gateway || owner.conflict.is_some() || hub::is_active() {
        return Err("Beende den Server und laufende Downloads vor der Zusammenführung.".into());
    }
    tauri::async_runtime::spawn_blocking(move || adopt(&root(&model_root)?, expected))
        .await
        .map_err(|_| fail())?
}
