//! Experimental, read-only detection of the Evergreen WebView2 runtime.
//! A native bootstrapper must run this before starting a WebView-based setup UI.
use winreg::{enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY}, RegKey};
use std::{fs, io::Read, path::Path};
use sha2::{Digest, Sha256};

const CLIENT: &str = r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

fn valid_version(value: &str) -> bool {
    let parts: Vec<_> = value.split('.').collect();
    parts.len() == 4 && parts.iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()) && part.parse::<u32>().is_ok())
        && parts.iter().any(|part| part.parse::<u32>().unwrap_or(0) > 0)
}

fn read_version(root: &RegKey, key: &str, flags: u32) -> Result<Option<String>, String> {
    let entry = match root.open_subkey_with_flags(key, flags) {
        Ok(entry) => entry,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("WebView2-Registrierung ist nicht lesbar: {e}")),
    };
    let value: String = match entry.get_value("pv") {
        Ok(value) => value,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("WebView2-Version ist nicht lesbar: {e}")),
    };
    Ok(valid_version(&value).then_some(value))
}

pub(crate) fn webview2_version() -> Result<Option<String>, String> {
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    if let Some(version) = read_version(&machine, CLIENT, KEY_READ | KEY_WOW64_32KEY)? { return Ok(Some(version)); }
    read_version(&RegKey::predef(HKEY_CURRENT_USER), CLIENT, KEY_READ)
}

/// Verify an offline prerequisite against a digest pinned by the setup build.
/// The path must still be protected against replacement until process creation;
/// this function alone is not sufficient to launch an elevated executable.
pub(crate) fn verify_offline_payload(path: &Path, expected: &[u8; 32]) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;
    let meta = fs::symlink_metadata(path).map_err(|_| "Die mitgelieferte Laufzeit fehlt.")?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 { return Err("Die Laufzeitdatei ist ungültig.".into()); }
    let mut file = fs::File::open(path).map_err(|_| "Die Laufzeitdatei ist nicht lesbar.")?;
    let mut digest = Sha256::new(); let mut buf = [0u8; 64 * 1024];
    loop { let size = file.read(&mut buf).map_err(|e| e.to_string())?; if size == 0 { break; } digest.update(&buf[..size]); }
    if digest.finalize().as_slice() != expected { return Err("Die Prüfsumme der mitgelieferten Laufzeit stimmt nicht.".into()); }
    Ok(())
}

/// Execute the dependency install only if it is missing, and re-check after it.
/// The installer closure remains unconnected until secure process launch exists.
pub(crate) fn ensure_with<D, I>(mut detect: D, install: I) -> Result<bool, String>
where D: FnMut() -> Result<Option<String>, String>, I: FnOnce() -> Result<(), String> {
    if detect()?.is_some() { return Ok(false); }
    install()?;
    if detect()?.is_none() { return Err("WebView2 wurde nach der Einrichtung nicht erkannt.".into()); }
    Ok(true)
}

/// Prototype only: the caller must establish an appropriately protected parent
/// and elevation before enabling this in a native setup bootstrapper.
pub(crate) fn ensure_offline_webview2(setup: &Path, secure_parent: &Path, expected: &[u8; 32]) -> Result<bool, String> {
    ensure_with(webview2_version, || with_staged_prerequisite(setup, secure_parent, expected, |path| {
        let status = crate::background_command(&path.to_string_lossy())
            .args(["/silent", "/install"]).stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
            .status().map_err(|_| "Die mitgelieferte WebView2-Laufzeit konnte nicht gestartet werden.")?;
        match status.code() {
            Some(0) | Some(3010) => Ok(()),
            Some(code) => Err(format!("Die WebView2-Einrichtung ist fehlgeschlagen (Code {code}).")),
            None => Err("Die WebView2-Einrichtung wurde unerwartet beendet.".into()),
        }
    }))
}
pub(crate) fn ensure_locked_offline_webview2(package:&mut crate::self_install_embedded::LockedBundle, secure_parent:&Path, expected:&[u8;32])->Result<bool,String>{
    ensure_with(webview2_version, || with_staged_by(secure_parent, |output|{
        package.verify(|_, _| {})?;
        package.extract_prerequisite(expected,output)
    }, |path| {
        let status=crate::background_command(&path.to_string_lossy()).args(["/silent","/install"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().map_err(|_|"Die mitgelieferte WebView2-Laufzeit konnte nicht gestartet werden.")?;
        match status.code(){Some(0)|Some(3010)=>Ok(()),Some(code)=>Err(format!("Die WebView2-Einrichtung ist fehlgeschlagen (Code {code}).")),None=>Err("Die WebView2-Einrichtung wurde unerwartet beendet.".into())}
    }))
}
/// Owns only the temporary directory and file created by this invocation.
struct PrerequisiteScratch {
    directory: Option<crate::self_install_safe_fs::Directory>,
    file: Option<fs::File>,
    identity: Option<crate::self_install_safe_fs::FileIdentity>,
}
impl Drop for PrerequisiteScratch {
    fn drop(&mut self) {
        if self.file.is_none() {
            self.file = self.directory.as_ref().and_then(|directory| directory.open_file("WebView2Setup.exe").ok())
                .filter(|file| crate::self_install_safe_fs::file_identity(file).ok() == self.identity);
        }
        if let Some(file) = self.file.take() { let _ = crate::self_install_safe_fs::mark_delete(&file); drop(file); }
        if let Some(directory) = self.directory.take() { let _ = directory.mark_delete(); }
    }
}

/// Experimental staging only. Before production use, the chosen parent and
/// process launch must be protected from path replacement across elevation.
pub(crate) fn with_staged_prerequisite<T>(setup: &Path, parent: &Path, expected: &[u8; 32], action: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    with_staged_by(parent, |output|crate::self_install_embedded::extract_embedded_prerequisite(setup,expected,output), action)
}
fn with_staged_by<T>(parent:&Path,extract:impl FnOnce(&mut fs::File)->Result<(),String>,action:impl FnOnce(&Path)->Result<T,String>)->Result<T,String>{
    let parent = dunce::canonicalize(parent).map_err(|_| "Temporärer Ordner ist nicht verfügbar.")?;
    let root = crate::self_install_safe_fs::Directory::open_root(&parent)?;
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| "Temporärer Ordner konnte nicht erzeugt werden.")?;
    let name = format!(".nms-prerequisite-{}", random.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    let directory = root.create_secure_directory(&name)?;
    let mut scratch = PrerequisiteScratch { directory: Some(directory), file: None, identity: None };
    let directory = scratch.directory.as_ref().ok_or("Temporärer Ordner fehlt.")?;
    let file = directory.create_file("WebView2Setup.exe")?;
    scratch.identity = Some(crate::self_install_safe_fs::file_identity(&file)?);
    scratch.file = Some(file);
    extract(scratch.file.as_mut().ok_or("Temporäre Datei fehlt.")?)?;
    // Release the write handle and retain a read/delete handle that denies
    // concurrent writes and deletion while the caller is working.
    drop(scratch.file.take());
    let reopened = scratch.directory.as_ref().ok_or("Temporärer Ordner fehlt.")?.open_file("WebView2Setup.exe")?;
    if crate::self_install_safe_fs::file_identity(&reopened).ok() != scratch.identity { return Err("Temporäre Laufzeit wurde ausgetauscht.".into()); }
    scratch.file = Some(reopened);
    root.verify_path(&parent)?;
    let stage = parent.join(name);
    scratch.directory.as_ref().ok_or("Temporärer Ordner fehlt.")?.verify_path(&stage)?;
    action(&stage.join("WebView2Setup.exe"))
}
#[cfg(test)]
mod tests {
    use super::*;
    use winreg::enums::{KEY_ALL_ACCESS, REG_CREATED_NEW_KEY};
    #[test]
    fn only_real_version_values_count_as_installed() {
        for invalid in ["", "0.0.0.0", "1", "1.2.3", "1.2.-3.4", "a.b.c.d", "1.2.3.4.5"] { assert!(!valid_version(invalid), "{invalid}"); }
        assert!(valid_version("157.0.4341.60"));
        let parent = RegKey::predef(HKEY_CURRENT_USER);
        let name = format!("Software\\NemoryPrerequisiteTest-{}-{}", std::process::id(), getrandom::u64().unwrap());
        assert_eq!(read_version(&parent, &name, KEY_READ).unwrap(), None);
        let (entry, disposition) = parent.create_subkey_with_flags(&name, KEY_ALL_ACCESS).unwrap();
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        entry.set_value("pv", &"0.0.0.0").unwrap(); assert_eq!(read_version(&parent, &name, KEY_READ).unwrap(), None);
        entry.set_value("pv", &"157.0.4341.60").unwrap(); assert_eq!(read_version(&parent, &name, KEY_READ).unwrap(), Some("157.0.4341.60".into()));
        drop(entry); parent.delete_subkey(name).unwrap();
    }
    #[test]
    fn actual_machine_detection_is_read_only() {
        let value = webview2_version().unwrap();
        if let Some(version) = value { assert!(valid_version(&version)); }
    }
    #[test]
    fn bootstrap_skips_existing_runtime_and_checks_success() {
        let mut invoked = false;
        let installed = ensure_with(|| Ok(Some("157.0.4341.60".into())), || { invoked = true; Ok(()) }).unwrap();
        assert!(!installed); assert!(!invoked);
        let mut checks = 0;
        let installed = ensure_with(|| { checks += 1; Ok((checks > 1).then(|| "157.0.4341.60".into())) }, || Ok(())).unwrap();
        assert!(installed); assert_eq!(checks, 2);
        assert!(ensure_with(|| Ok(None), || Ok(())).is_err());
        assert!(ensure_with(|| Ok(None), || Err("Installationsfehler".into())).is_err());
    }
    #[test]
    fn stages_only_verified_prerequisite_and_cleans_up_afterwards() {
        let root = std::env::temp_dir().join(format!("nms-prereq-stage-test-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        let input = root.join("input"); fs::create_dir_all(input.join("prerequisites")).unwrap();
        let fixture_exe = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/whoami.exe");
        let fixture = fs::read(fixture_exe).unwrap();
        fs::write(input.join("prerequisites/WebView2Setup.exe"), &fixture).unwrap();
        let bundle = root.join("bundle"); let setup = root.join("setup.exe"); let stub = root.join("stub.exe");
        let mut stub_bytes = vec![0; 128]; stub_bytes[..2].copy_from_slice(b"MZ"); fs::write(&stub, stub_bytes).unwrap();
        let result = crate::background_command("python").current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer"))
            .arg("-c").arg("import sys; from pathlib import Path; from self_package import build_bundle,join_stub_and_bundle; build_bundle(Path(sys.argv[1]),Path(sys.argv[2])); join_stub_and_bundle(Path(sys.argv[3]),Path(sys.argv[2]),Path(sys.argv[4]))")
            .arg(&input).arg(&bundle).arg(&stub).arg(&setup).status().unwrap();
        assert!(result.success());
        let expected: [u8; 32] = Sha256::digest(&fixture).into();
        let work = root.join("work"); fs::create_dir(&work).unwrap();
        assert_eq!(with_staged_prerequisite(&setup, &work, &expected, |path| {
            assert_eq!(fs::read(path).unwrap(), fixture);
            assert!(fs::write(path, b"replaced").is_err());
            let status = crate::background_command(&path.to_string_lossy()).arg("/?")
                .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap();
            assert!(status.success());
            Ok(42)
        }).unwrap(), 42);
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
        assert!(with_staged_prerequisite(&setup, &work, &[0; 32], |_| Ok(())).is_err());
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
        assert!(with_staged_prerequisite(&setup, &work, &expected, |_| -> Result<(), String> { Err("fixture".into()) }).is_err());
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
        let resolved = dunce::canonicalize(&root).unwrap();
        assert_eq!(resolved.parent(), Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));
        fs::remove_dir_all(resolved).unwrap();
    }    #[test]
    fn prerequisite_hash_must_match() {
        let dir = std::env::temp_dir().join(format!("nms-prereq-file-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        fs::write(&dir, b"fixture").unwrap();
        let expected: [u8; 32] = Sha256::digest(b"fixture").into();
        assert!(verify_offline_payload(&dir, &expected).is_ok());
        assert!(verify_offline_payload(&dir, &[0; 32]).is_err());
        fs::remove_file(dir).unwrap();
    }
}
