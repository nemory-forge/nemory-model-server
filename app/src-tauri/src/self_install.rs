//! Experimental installation core. It is deliberately not wired to the shipping UI yet.
//! Copies a verified manifest into a fresh sibling directory and publishes it only
//! after every file has been checked. Never copies or removes server/model data.
use sha2::{Digest, Sha256};
use std::{collections::{HashMap, HashSet}, fs, io::{Read, Write}, path::{Component, Path, PathBuf}};
use crate::self_install_safe_fs::{Directory, FileIdentity, file_identity, mark_delete};

#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PayloadFile {
    pub relative: PathBuf,
    pub sha256: [u8; 32],
}

pub(crate) fn relative_file(path: &Path) -> bool {
    !path.as_os_str().is_empty() && path.components().all(|c| match c {
        Component::Normal(part) => {
            let text = part.to_string_lossy();
            let stem = text.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
            let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") ||
                stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT")).is_some_and(|suffix| matches!(suffix, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
            !device && !text.is_empty() && !text.ends_with(['.', ' ']) && !text.chars().any(|c| c < ' ' || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        }, _ => false,
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BundleManifest { schema: u32, files: Vec<BundleEntry> }
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BundleEntry { path: String, size: u64, sha256: String }

fn read_manifest(stream: &mut impl Read) -> Result<BundleManifest, String> {
    let mut magic = [0u8; 8]; stream.read_exact(&mut magic).map_err(|_| "Paket ist unvollständig.")?;
    if &magic != b"NMSPKG1\0" { return Err("Unbekanntes Paketformat.".into()); }
    let mut raw = [0u8; 8]; stream.read_exact(&mut raw).map_err(|_| "Paket ist unvollständig.")?;
    let size = u64::from_le_bytes(raw);
    if size == 0 || size > 4 * 1024 * 1024 { return Err("Ungültige Manifestgröße.".into()); }
    let mut data = vec![0u8; size as usize]; stream.read_exact(&mut data).map_err(|_| "Manifest ist unvollständig.")?;
    let manifest: BundleManifest = serde_json::from_slice(&data).map_err(|_| "Paketmanifest ist ungültig.")?;
    if manifest.schema != 1 || manifest.files.is_empty() || manifest.files.len() > 100_000 { return Err("Paketmanifest wird nicht unterstützt.".into()); }
    Ok(manifest)
}

struct StageDirectory { parent: Option<usize>, name: String, identity: FileIdentity, handle: Option<Directory> }
struct StageFile { parent: usize, name: String, identity: FileIdentity, handle: Option<fs::File> }
struct Stage {
    directories: Vec<StageDirectory>,
    paths: HashMap<String, usize>,
    files: Vec<StageFile>,
}
impl Stage {
    fn new(root: &Directory, name: &str) -> Result<Self, String> {
        let directory = root.create_secure_directory(name)?;
        let identity = directory.identity()?;
        Ok(Self { directories: vec![StageDirectory { parent: None, name: name.into(), identity, handle: Some(directory) }], paths: HashMap::from([(String::new(), 0)]), files: Vec::new() })
    }
    fn create_file(&mut self, relative: &Path) -> Result<&mut fs::File, String> {
        let mut current = String::new(); let mut index = 0;
        for component in relative.parent().ok_or("Ungültiger Paketpfad.")?.components() {
            let name = component.as_os_str().to_str().ok_or("Ungültiger Paketpfad.")?;
            if !current.is_empty() { current.push('/'); } current.push_str(&name.to_lowercase());
            index = if let Some(index) = self.paths.get(&current) { *index } else {
                let parent = index;
                let dir = self.directories[parent].handle.as_ref().ok_or("Installationsordner ist geschlossen.")?.create_directory(name)?;
                let identity = dir.identity()?;
                let index = self.directories.len(); self.directories.push(StageDirectory { parent: Some(parent), name: name.into(), identity, handle: Some(dir) }); self.paths.insert(current.clone(), index); index
            };
        }
        let name = relative.file_name().and_then(|x| x.to_str()).ok_or("Ungültiger Paketpfad.")?;
        let file = self.directories[index].handle.as_ref().ok_or("Installationsordner ist geschlossen.")?.create_file(name)?;
        let identity = file_identity(&file)?;
        self.files.push(StageFile { parent: index, name: name.into(), identity, handle: Some(file) });
        Ok(self.files.last_mut().unwrap().handle.as_mut().unwrap())
    }
    fn seal(&mut self) {
        for file in &mut self.files { file.handle.take(); }
        for directory in self.directories.iter_mut().skip(1).rev() { directory.handle.take(); }
    }
    fn rollback(&mut self) -> Result<(), String> {
        let mut errors = Vec::new();
        for index in 1..self.directories.len() {
            if self.directories[index].handle.is_some() { continue; }
            let parent = self.directories[index].parent.unwrap();
            let opened = self.directories[parent].handle.as_ref().ok_or_else(|| "Übergeordneter Ordner ist nicht verfügbar.".to_string())
                .and_then(|p| p.open_directory(&self.directories[index].name));
            match opened {
                Ok(directory) if directory.identity().ok() == Some(self.directories[index].identity) => self.directories[index].handle = Some(directory),
                _ => errors.push(format!("Ordner {} wurde geändert und bleibt erhalten.", self.directories[index].name)),
            }
        }
        for file in &mut self.files {
            if file.handle.is_none() {
                file.handle = self.directories[file.parent].handle.as_ref().and_then(|dir| dir.open_file(&file.name).ok())
                    .filter(|handle| file_identity(handle).ok() == Some(file.identity));
            }
            match file.handle.take() {
                Some(handle) => if let Err(error) = mark_delete(&handle) { errors.push(error); },
                None => errors.push(format!("Datei {} wurde geändert und bleibt erhalten.", file.name)),
            }
        }
        while let Some(directory) = self.directories.pop() {
            if let Some(handle) = directory.handle { if let Err(error) = handle.mark_delete() { errors.push(error); } }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
    }
}

fn consume_bundle(stream: &mut impl Read, manifest: BundleManifest, mut stage: Option<&mut Stage>, mut report: impl FnMut(u64, u64)) -> Result<Vec<PayloadFile>, String> {
    let total = manifest.files.iter().try_fold(0u64, |sum, entry| sum.checked_add(entry.size))
        .ok_or("Ungültige Gesamtgröße des Setup-Pakets.")?;
    let mut processed = 0;
    report(processed, total);
    let mut seen = HashSet::new(); let mut files = Vec::with_capacity(manifest.files.len());
    for entry in manifest.files {
        let relative = PathBuf::from(&entry.path);
        if entry.path.len() > 4096 || !relative_file(&relative) || !seen.insert(entry.path.replace('/', "\\").to_lowercase()) {
            return Err("Ungültiger oder doppelter Paketpfad.".into());
        }
        if entry.sha256.len() != 64 || !entry.sha256.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) { return Err("Ungültige Prüfsumme.".into()); }
        let mut output = if let Some(stage) = stage.as_deref_mut() {
            Some(stage.create_file(&relative)?)
        } else { None };
        let mut hash = Sha256::new(); let mut remaining = entry.size; let mut buf = [0u8; 64 * 1024];
        while remaining > 0 {
            let size = remaining.min(buf.len() as u64) as usize;
            stream.read_exact(&mut buf[..size]).map_err(|_| "Paketdatei ist unvollständig.")?;
            hash.update(&buf[..size]);
            if let Some(output) = &mut output { output.write_all(&buf[..size]).map_err(|e| e.to_string())?; }
            remaining -= size as u64;
            processed += size as u64;
            report(processed, total);
        }
        let digest: [u8; 32] = hash.finalize().into();
        let encoded = digest.iter().map(|b| format!("{b:02x}")).collect::<String>();
        if encoded != entry.sha256 { return Err("Die Prüfsumme einer Paketdatei stimmt nicht.".into()); }
        files.push(PayloadFile { relative, sha256: digest });
    }
    let mut extra = [0u8; 1]; if stream.read(&mut extra).map_err(|e| e.to_string())? != 0 { return Err("Das Paket enthält unerwartete zusätzliche Daten.".into()); }
    Ok(files)
}

/// Extract one fixed, caller-selected file into an already-open protected output.
/// Callers must discard the output on error and must not execute it until this
/// function has succeeded. Hashes detect corruption, not publisher identity.
pub(crate) fn extract_stream_file(stream: &mut impl Read, wanted: &Path, expected: &[u8; 32], output: &mut impl Write) -> Result<(), String> {
    if !relative_file(wanted) { return Err("Ungültiger Dateipfad.".into()); }
    let manifest = read_manifest(stream)?;
    let mut seen = HashSet::new();
    let wanted_key = wanted.to_string_lossy().replace('/', "\\").to_lowercase();
    let mut found = false;
    for entry in manifest.files {
        let path = PathBuf::from(&entry.path);
        let key = entry.path.replace('/', "\\").to_lowercase();
        if entry.path.len() > 4096 || !relative_file(&path) || !seen.insert(key.clone()) {
            return Err("Ungültiger oder doppelter Paketpfad.".into());
        }
        if entry.sha256.len() != 64 || !entry.sha256.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
            return Err("Ungültige Prüfsumme.".into());
        }
        let selected = key == wanted_key;
        let mut hash = Sha256::new(); let mut remaining = entry.size; let mut buf = [0u8; 64 * 1024];
        while remaining > 0 {
            let n = remaining.min(buf.len() as u64) as usize;
            stream.read_exact(&mut buf[..n]).map_err(|_| "Paketdatei ist unvollständig.")?;
            hash.update(&buf[..n]);
            if selected { output.write_all(&buf[..n]).map_err(|e| e.to_string())?; }
            remaining -= n as u64;
        }
        let digest: [u8; 32] = hash.finalize().into();
        let encoded = digest.iter().map(|b| format!("{b:02x}")).collect::<String>();
        if encoded != entry.sha256 || (selected && digest != *expected) { return Err("Die Prüfsumme einer Paketdatei stimmt nicht.".into()); }
        if selected { found = true; }
    }
    let mut extra = [0u8; 1];
    if stream.read(&mut extra).map_err(|e| e.to_string())? != 0 { return Err("Das Paket enthält unerwartete zusätzliche Daten.".into()); }
    if !found { return Err("Die benötigte Laufzeit fehlt im Paket.".into()); }
    Ok(())
}
/// A checksum detects corruption; it does not by itself prove publisher identity.
pub(crate) fn validate_bundle(path: &Path) -> Result<Vec<PayloadFile>, String> {
    let mut stream = fs::File::open(path).map_err(|_| "Paket ist nicht lesbar.")?;
    validate_stream(&mut stream)
}

pub(crate) fn validate_stream(stream: &mut impl Read) -> Result<Vec<PayloadFile>, String> {
    let manifest = read_manifest(stream)?;
    consume_bundle(stream, manifest, None, |_, _| {})
}

/// Experimental extraction to a fresh destination using a protected temporary
/// directory and handle-relative operations. Not yet connected to production.
pub(crate) fn install_bundle(package: &Path, target: &Path) -> Result<Vec<PayloadFile>, String> {
    let mut stream = fs::File::open(package).map_err(|_| "Paket ist nicht lesbar.")?;
    install_stream(&mut stream, target)
}

pub(crate) fn install_stream(stream: &mut impl Read, target: &Path) -> Result<Vec<PayloadFile>, String> {
    Ok(install_transaction(stream, target)?.commit())
}

pub(crate) struct InstallTransaction { stage: Option<Stage>, files: Option<Vec<PayloadFile>> }
impl InstallTransaction {
    pub(crate) fn files(&self) -> &[PayloadFile] { self.files.as_deref().unwrap_or_default() }
    pub(crate) fn identity(&self) -> Result<FileIdentity, String> {
        self.stage.as_ref().and_then(|stage| stage.directories.first()).map(|directory| directory.identity).ok_or("Installationsordner ist nicht verfügbar.".into())
    }
    pub(crate) fn commit(mut self) -> Vec<PayloadFile> {
        self.stage.take();
        self.files.take().unwrap_or_default()
    }
    pub(crate) fn rollback(mut self) -> Result<(), String> {
        match self.stage.take() { Some(mut stage) => stage.rollback(), None => Ok(()) }
    }
}
impl Drop for InstallTransaction {
    fn drop(&mut self) { if let Some(mut stage) = self.stage.take() { let _ = stage.rollback(); } }
}

pub(crate) fn install_transaction(stream: &mut impl Read, target: &Path) -> Result<InstallTransaction, String> {
    install_transaction_reporting(stream, target, |_, _| {})
}

pub(crate) fn install_transaction_reporting(stream: &mut impl Read, target: &Path, report: impl FnMut(u64, u64)) -> Result<InstallTransaction, String> {
    if !target.is_absolute() || target.file_name().is_none() || target.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("Bitte einen gültigen absoluten Installationsordner wählen.".into());
    }
    let parent = dunce::canonicalize(target.parent().ok_or("Installationsordner ist ungültig.")?).map_err(|_| "Der übergeordnete Ordner ist nicht verfügbar.")?;
    let target_name = target.file_name().and_then(|x| x.to_str()).ok_or("Installationsordner ist ungültig.")?;
    if !relative_file(Path::new(target_name)) { return Err("Installationsordner ist ungültig.".into()); }
    let target = parent.join(target_name);
    match fs::symlink_metadata(&target) {
        Ok(_) => return Err("Der Installationsordner existiert bereits; vorhandene Dateien bleiben erhalten.".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
        Err(error) => return Err(format!("Installationsordner ist nicht zugänglich: {error}")),
    }
    let manifest = read_manifest(stream)?;
    let mut random = [0u8; 16]; getrandom::fill(&mut random).map_err(|_| "Temporärer Installationsordner konnte nicht erzeugt werden.")?;
    let suffix = random.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let root = Directory::open_root(&parent)?;
    let mut stage = Stage::new(&root, &format!(".nemory-install-{suffix}"))?;
    let result = (|| -> Result<Vec<PayloadFile>, String> {
        let files = consume_bundle(stream, manifest, Some(&mut stage), report)?;
        root.verify_path(&parent)?;
        stage.seal();
        stage.directories[0].handle.as_ref().ok_or("Installationsordner ist geschlossen.")?.publish(&root, target_name)?;
        root.verify_path(&parent)?;
        Ok(files)
    })();
    match result {
        Ok(files) => Ok(InstallTransaction { stage: Some(stage), files: Some(files) }),
        Err(error) => match stage.rollback() { Ok(()) => Err(error), Err(cleanup) => Err(format!("{error} Rücknahme unvollständig: {cleanup}")) },
    }
}

#[cfg(test)]
fn regular_source(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    use std::os::windows::fs::MetadataExt;
    let mut current = root.to_path_buf();
    for part in relative.components() {
        current.push(part.as_os_str());
        let meta = fs::symlink_metadata(&current).map_err(|_| "Paketdatei fehlt oder ist nicht lesbar.")?;
        if meta.file_attributes() & 0x400 != 0 { return Err("Verknüpfungen im Installationspaket sind nicht zulässig.".into()); }
    }
    if !current.is_file() { return Err("Paketdatei ist keine reguläre Datei.".into()); }
    Ok(current)
}

/// Removes only explicitly listed program files that still match their recorded
/// hashes. Extra user files and modified files remain in place.
pub(crate) fn remove_payload(root: &Path, files: &[PayloadFile]) -> Result<Vec<PathBuf>, String> {
    use std::os::windows::fs::MetadataExt;
    let root_meta = fs::symlink_metadata(root).map_err(|_| "Installationsordner ist nicht verfügbar.")?;
    if !root_meta.is_dir() || root_meta.file_attributes() & 0x400 != 0 { return Err("Installationsordner ist keine reguläre Umgebung.".into()); }
    let root = Directory::open_root(root)?;
    remove_from_directory(&root, files)
}

pub(crate) fn remove_from_directory(root: &Directory, files: &[PayloadFile]) -> Result<Vec<PathBuf>, String> {
    remove_from_directory_reporting(root, files, |_, _| {})
}

pub(crate) fn remove_from_directory_reporting(root: &Directory, files: &[PayloadFile], mut report: impl FnMut(u64, u64)) -> Result<Vec<PathBuf>, String> {
    let mut seen = HashSet::new();
    for file in files {
        if !relative_file(&file.relative) || !seen.insert(file.relative.to_string_lossy().replace('/', "\\").to_lowercase()) {
            return Err("Ungültige Dateiliste für die Deinstallation.".into());
        }
    }
    let remove_file = |file: &PayloadFile| -> Result<bool, String> {
        let mut opened = Vec::new(); let mut failed = false;
        for component in file.relative.parent().ok_or("Ungültiger Dateipfad.")?.components() {
            let name = component.as_os_str().to_str().ok_or("Ungültiger Dateipfad.")?;
            let current = opened.last().unwrap_or(root);
            match current.open_directory(name) { Ok(directory) => opened.push(directory), Err(_) => { failed = true; break; } }
        }
        if failed { return Ok(false); }
        let current = opened.last().unwrap_or(root);
        let name = file.relative.file_name().and_then(|x| x.to_str()).ok_or("Ungültiger Dateipfad.")?;
        let mut input = match current.open_file(name) { Ok(input) => input, Err(_) => return Ok(false) };
        let mut hash = Sha256::new(); let mut buf = [0u8; 64 * 1024];
        loop { let n = input.read(&mut buf).map_err(|e| e.to_string())?; if n == 0 { break; } hash.update(&buf[..n]); }
        if hash.finalize().as_slice() != file.sha256 { return Ok(false); }
        mark_delete(&input)?;
        Ok(true)
    };
    let mut retained = Vec::new();
    let total = files.len() as u64;
    report(0, total);
    for (index, file) in files.iter().enumerate() {
        if !remove_file(file)? { retained.push(file.relative.clone()); }
        report(index as u64 + 1, total);
    }
    Ok(retained)
}

/// Stages a fresh installation; an existing target, including an empty directory,
/// is rejected until replacement semantics have been explicitly designed.
#[cfg(test)]
pub(crate) fn install_payload(source: &Path, target: &Path, files: &[PayloadFile]) -> Result<(), String> {
    if !target.is_absolute() || target.file_name().is_none() || target.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("Bitte einen gültigen absoluten Installationsordner wählen.".into());
    }
    let parent = target.parent().ok_or("Installationsordner ist ungültig.")?;
    let parent = dunce::canonicalize(parent).map_err(|_| "Der übergeordnete Ordner ist nicht verfügbar.")?;
    let target = parent.join(target.file_name().ok_or("Installationsordner ist ungültig.")?);
    if fs::symlink_metadata(&target).is_ok() { return Err("Der Installationsordner existiert bereits; vorhandene Dateien bleiben erhalten.".into()); }
    let source = dunce::canonicalize(source).map_err(|_| "Installationspaket ist nicht verfügbar.")?;
    if files.is_empty() { return Err("Das Installationspaket enthält keine Dateien.".into()); }
    let mut seen = HashSet::new();
    for file in files {
        if !relative_file(&file.relative) || !seen.insert(file.relative.to_string_lossy().replace('/', "\\").to_lowercase()) {
            return Err("Das Installationspaket enthält einen ungültigen oder doppelten Dateipfad.".into());
        }
        regular_source(&source, &file.relative)?;
    }
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| "Temporärer Installationsordner konnte nicht erzeugt werden.")?;
    let suffix = random.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let stage = parent.join(format!(".nemory-install-{suffix}"));
    fs::create_dir(&stage).map_err(|_| "Temporärer Installationsordner konnte nicht angelegt werden.")?;
    let result = (|| -> Result<(), String> {
        for file in files {
            let from = regular_source(&source, &file.relative)?;
            let dest = stage.join(&file.relative);
            fs::create_dir_all(dest.parent().ok_or("Ungültiger Paketpfad.")?).map_err(|e| e.to_string())?;
            let mut input = fs::File::open(from).map_err(|e| e.to_string())?;
            let mut output = fs::OpenOptions::new().write(true).create_new(true).open(dest).map_err(|e| e.to_string())?;
            let mut hash = Sha256::new(); let mut buf = [0u8; 64 * 1024];
            loop { let n = input.read(&mut buf).map_err(|e| e.to_string())?; if n == 0 { break; } hash.update(&buf[..n]); output.write_all(&buf[..n]).map_err(|e| e.to_string())?; }
            if hash.finalize().as_slice() != file.sha256 { return Err("Die Prüfsumme einer Installationsdatei stimmt nicht.".into()); }
        }
        fs::rename(&stage, &target).map_err(|e| format!("Installationsordner konnte nicht übernommen werden: {e}"))?;
        Ok(())
    })();
    if result.is_err() && stage.parent() == Some(parent.as_path()) && stage.file_name().is_some_and(|n| n.to_string_lossy() == format!(".nemory-install-{suffix}")) {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("nms-self-install-test-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        let source = base.join("payload"); fs::create_dir_all(source.join("runtime")).unwrap();
        fs::write(source.join("app.exe"), b"fixture-app").unwrap();
        fs::write(source.join("runtime/node.exe"), b"fixture-runtime").unwrap();
        (base, source)
    }
    fn entry(path: &str, bytes: &[u8]) -> PayloadFile { PayloadFile { relative: path.into(), sha256: Sha256::digest(bytes).into() } }
    #[test]
    fn rejects_windows_reserved_names_and_stream_paths() {
        for name in ["CON", "nul.txt", "folder/COM1.log", "LPT9", "COM¹.txt", "LPT²", "com³.bin", "foo:stream", "a?/b", "bad. ", "../a"] {
            assert!(!relative_file(Path::new(name)), "{name}");
        }
        assert!(relative_file(Path::new("runtime/node.exe")));
        assert!(relative_file(Path::new("folder/com10.txt")));
    }
    #[test]
    fn copies_verified_files_without_touching_user_data() {
        let (base, source) = fixture(); let target = base.join("Program folder"); let user = base.join("models.gguf"); fs::write(&user, b"keep").unwrap();
        let files = [entry("app.exe", b"fixture-app"), entry("runtime/node.exe", b"fixture-runtime")];
        install_payload(&source, &target, &files).unwrap();
        assert_eq!(fs::read(target.join("app.exe")).unwrap(), b"fixture-app");
        assert_eq!(fs::read(target.join("runtime/node.exe")).unwrap(), b"fixture-runtime");
        assert_eq!(fs::read(&user).unwrap(), b"keep");
        assert!(install_payload(&source, &target, &files).is_err());
        assert_eq!(fs::read(target.join("app.exe")).unwrap(), b"fixture-app");
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn rejects_bad_hash_traversal_and_duplicate_paths() {
        let (base, source) = fixture(); let target = base.join("new");
        assert!(install_payload(&source, &target, &[entry("app.exe", b"wrong")]).is_err());
        assert!(!target.exists());
        assert!(install_payload(&source, &target, &[entry("../outside", b"")]).is_err());
        assert!(install_payload(&source, &target, &[entry("app.exe", b"fixture-app"), entry("APP.EXE", b"fixture-app")]).is_err());
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn removal_preserves_unlisted_and_modified_files() {
        let (base, source) = fixture(); let target = base.join("program");
        let files = [entry("app.exe", b"fixture-app"), entry("runtime/node.exe", b"fixture-runtime")];
        install_payload(&source, &target, &files).unwrap();
        fs::write(target.join("runtime/node.exe"), b"changed").unwrap();
        fs::write(target.join("my-model.gguf"), b"keep").unwrap();
        let retained = remove_payload(&target, &files).unwrap();
        assert_eq!(retained, [PathBuf::from("runtime/node.exe")]);
        assert!(!target.join("app.exe").exists());
        assert_eq!(fs::read(target.join("runtime/node.exe")).unwrap(), b"changed");
        assert_eq!(fs::read(target.join("my-model.gguf")).unwrap(), b"keep");
        assert!(remove_payload(&target, &[entry("../payload/app.exe", b"fixture-app")]).is_err());
        assert_eq!(fs::read(source.join("app.exe")).unwrap(), b"fixture-app");
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn bundle_validation_detects_corruption_truncation_and_extra_data() {
        let (base, _) = fixture(); let path = base.join("test.nmspkg");
        let hash = Sha256::digest(b"abc").iter().map(|b| format!("{b:02x}")).collect::<String>();
        let manifest = serde_json::json!({"schema":1,"files":[{"path":"app.exe","size":3,"sha256":hash}]}).to_string();
        let mut bytes = b"NMSPKG1\0".to_vec(); bytes.extend((manifest.len() as u64).to_le_bytes()); bytes.extend(manifest.as_bytes()); bytes.extend(b"abc");
        fs::write(&path, &bytes).unwrap(); assert_eq!(validate_bundle(&path).unwrap().len(), 1);
        let last = bytes.len() - 1; bytes[last] ^= 1; fs::write(&path, &bytes).unwrap(); assert!(validate_bundle(&path).is_err());
        bytes.pop(); fs::write(&path, &bytes).unwrap(); assert!(validate_bundle(&path).is_err());
        bytes.push(b'c'); bytes.push(b'x'); fs::write(&path, &bytes).unwrap(); assert!(validate_bundle(&path).unwrap_err().contains("zusätzliche"));
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn validates_bundle_written_by_real_python_builder() {
        let (base, source) = fixture(); let package = base.join("fixture.nmspkg");
        let builder_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer");
        let result = crate::background_command("python")
            .current_dir(builder_dir)
            .arg("-c").arg("import sys; from pathlib import Path; from self_package import build_bundle; build_bundle(Path(sys.argv[1]), Path(sys.argv[2]))")
            .arg(&source).arg(&package).status().expect("Python build tool not available");
        assert!(result.success());
        let files = validate_bundle(&package).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].relative, PathBuf::from("app.exe"));
        let destination = base.join("New install with spaces");
        let installed = install_bundle(&package, &destination).unwrap();
        assert_eq!(installed.len(), 2);
        assert_eq!(fs::read(destination.join("app.exe")).unwrap(), b"fixture-app");
        assert_eq!(fs::read(destination.join("runtime/node.exe")).unwrap(), b"fixture-runtime");
        assert!(install_bundle(&package, &destination).is_err());
        assert_eq!(fs::read(destination.join("app.exe")).unwrap(), b"fixture-app");
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn bundle_install_failure_leaves_no_target_or_partial_stage() {
        let (base, _) = fixture(); let path = base.join("broken.nmspkg"); let target = base.join("program");
        let hash = Sha256::digest(b"abc").iter().map(|b| format!("{b:02x}")).collect::<String>();
        let manifest = serde_json::json!({"schema":1,"files":[{"path":"app.exe","size":3,"sha256":hash}]}).to_string();
        let mut bytes = b"NMSPKG1\0".to_vec(); bytes.extend((manifest.len() as u64).to_le_bytes()); bytes.extend(manifest.as_bytes()); bytes.extend(b"bad");
        fs::write(&path, bytes).unwrap();
        assert!(install_bundle(&path, &target).is_err());
        assert!(!target.exists());
        assert!(fs::read_dir(&base).unwrap().all(|entry| !entry.unwrap().file_name().to_string_lossy().starts_with(".nemory-install-")));
        fs::remove_dir_all(base).unwrap();
    }
    #[test]
    fn rollback_does_not_delete_a_replacement_file_after_sealing() {
        let (base, _) = fixture(); let root = Directory::open_root(&base).unwrap();
        let mut stage = Stage::new(&root, "protected-stage").unwrap();
        stage.create_file(Path::new("file.txt")).unwrap().write_all(b"original").unwrap();
        stage.seal();
        fs::rename(base.join("protected-stage/file.txt"), base.join("moved-original.txt")).unwrap();
        fs::write(base.join("protected-stage/file.txt"), b"user-data").unwrap();
        assert!(stage.rollback().is_err());
        assert_eq!(fs::read(base.join("protected-stage/file.txt")).unwrap(), b"user-data");
        assert_eq!(fs::read(base.join("moved-original.txt")).unwrap(), b"original");
        drop(root);
        let resolved = dunce::canonicalize(&base).unwrap(); assert_eq!(resolved.parent(), Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));
        fs::remove_dir_all(resolved).unwrap();
    }
    #[test]
    #[ignore = "validates the locally staged 1.5 GB runtime test bundle"]
    fn validates_full_real_runtime_bundle() {
        let path = Path::new(r"E:\Development\Tools\NemoryModelServer\self-installer-runtime-test-20261119.nmspkg");
        let files = validate_bundle(path).unwrap();
        assert!(files.len() >= 40);
        assert!(files.iter().any(|f| f.relative == PathBuf::from("bin/llama-server.exe")));
        assert!(files.iter().any(|f| f.relative == PathBuf::from("runtime/node.exe")));
    }
    #[test]
    #[ignore = "extracts and removes a locally staged 1.5 GB runtime in a unique test folder"]
    fn installs_and_removes_full_runtime_in_isolation() {
        let base = Path::new(r"E:\Development\Tools\NemoryModelServer");
        let bundle = base.join("self-installer-runtime-test-20261119.nmspkg");
        let target = base.join(format!("self-installer-fixture-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        assert!(!target.exists());
        let files = install_bundle(&bundle, &target).unwrap();
        assert!(target.join("bin/llama-server.exe").is_file());
        assert!(target.join("runtime/node.exe").is_file());
        assert!(remove_payload(&target, &files).unwrap().is_empty());
        assert!(!target.join("bin/llama-server.exe").exists());
        let resolved = dunce::canonicalize(&target).unwrap();
        assert_eq!(resolved.parent(), Some(dunce::canonicalize(base).unwrap().as_path()));
        fs::remove_dir_all(resolved).unwrap();
    }
}

/// Read-only update preflight. Checks every installed file against the
/// protected registry manifest before a worker attempts any replacement.
/// Extra files are not touched. The marker's identity must remain stable.
pub(crate) fn verify_installed_payload(root:&Directory,files:&[PayloadFile])->Result<(),String>{
 let mut seen=HashSet::new();
 for item in files {
  if !relative_file(&item.relative)||!seen.insert(item.relative.to_string_lossy().replace('/',"\\").to_lowercase()){return Err("Ungültige Installationsdateiliste.".into())}
  let mut dirs=Vec::new();
  for component in item.relative.parent().ok_or("Ungültiger Installationspfad.")?.components(){
   let name=component.as_os_str().to_str().ok_or("Ungültiger Installationspfad.")?;
   let dir=dirs.last().unwrap_or(root).open_directory(name).map_err(|_|format!("Installationsordner fehlt: {}",item.relative.display()))?;
   dirs.push(dir);
  }
  let name=item.relative.file_name().and_then(|v|v.to_str()).ok_or("Ungültiger Dateiname.")?;
  let mut file=dirs.last().unwrap_or(root).open_file(name).map_err(|_|format!("Installationsdatei fehlt oder ist gesperrt: {}",item.relative.display()))?;
  let mut hash=Sha256::new();let mut buf=[0u8;65536];
  loop{let n=file.read(&mut buf).map_err(|_|"Installationsdatei ist nicht lesbar.")?;if n==0{break}hash.update(&buf[..n]);}
  if hash.finalize().as_slice()!=item.sha256{return Err(format!("Installationsdatei wurde geändert: {}",item.relative.display()))}
 }
 Ok(())
}
#[cfg(test)]
#[test]
fn update_preflight_rejects_changed_or_missing_files_and_keeps_user_data(){
 use sha2::{Digest,Sha256};
 let root=std::env::temp_dir().join(format!("nms-update-check-{}-{}",std::process::id(),getrandom::u64().unwrap()));
 std::fs::create_dir(&root).unwrap();std::fs::create_dir(root.join("bin")).unwrap();std::fs::write(root.join("bin/app.exe"),b"owned").unwrap();std::fs::write(root.join("foreign.txt"),b"keep").unwrap();
 let entry=PayloadFile{relative:"bin/app.exe".into(),sha256:Sha256::digest(b"owned").into()};
 let directory=Directory::open_root(&root).unwrap();
 assert!(verify_installed_payload(&directory,std::slice::from_ref(&entry)).is_ok());
 std::fs::write(root.join("bin/app.exe"),b"modified").unwrap();assert!(verify_installed_payload(&directory,std::slice::from_ref(&entry)).is_err());assert_eq!(std::fs::read(root.join("foreign.txt")).unwrap(),b"keep");
 std::fs::remove_file(root.join("bin/app.exe")).unwrap();assert!(verify_installed_payload(&directory,std::slice::from_ref(&entry)).is_err());drop(directory);
 std::fs::remove_file(root.join("foreign.txt")).unwrap();std::fs::remove_dir(root.join("bin")).unwrap();std::fs::remove_dir(root).unwrap();
}
