//! Experimental composition of the copy and registry stages, test-only.
//! It must not be used by an elevated production worker until path-race and
//! reparse-point protections have been implemented and reviewed.
use std::{collections::HashSet, fs, path::{Path, PathBuf}};
use winreg::RegKey;
use crate::{self_install::{install_transaction, InstallTransaction, PayloadFile}, self_install_registry::{register_with_language, unregister}};

pub(crate) fn prune_listed_directories(root: &crate::self_install_safe_fs::Directory, files: &[PayloadFile]) -> Vec<PathBuf> {
    let mut seen = HashSet::new(); let mut directories = Vec::new();
    for file in files {
        let mut parent = file.relative.parent();
        while let Some(path) = parent.filter(|p| !p.as_os_str().is_empty()) {
            let key = path.to_string_lossy().replace('/', "\\").to_lowercase();
            if seen.insert(key) { directories.push(path.to_path_buf()); }
            parent = path.parent();
        }
    }
    // Updates from a bundled runtime can leave this now-unregistered folder.
    // Open it relative to the verified installation and remove it only if empty.
    if !seen.contains(r"runtime-payload\bin") {
        if let Ok(payload) = root.open_directory("runtime-payload") {
            if let Ok(bin) = payload.open_directory("bin") { let _ = bin.mark_delete(); }
        }
    }
    directories.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    let mut retained = Vec::new();
    for path in directories {
        let mut opened = Vec::new(); let mut failed = false;
        for component in path.components() {
            let Some(name) = component.as_os_str().to_str() else { failed = true; break; };
            match opened.last().unwrap_or(root).open_directory(name) { Ok(dir) => opened.push(dir), Err(_) => { failed = true; break; } }
        }
        if failed || opened.last().is_none_or(|directory| directory.mark_delete().is_err()) { retained.push(path); }
    }
    retained
}

pub(crate) fn install_and_register(package: &Path, target: &Path, parent: &RegKey, name: &str, version: &str) -> Result<Vec<PayloadFile>, String> {
    let mut file = fs::File::open(package).map_err(|_| "Paket ist nicht lesbar.")?;
    install_and_register_with(|| install_transaction(&mut file, target), target, parent, name, version, None)
}

pub(crate) fn install_embedded_and_register(setup: &Path, target: &Path, parent: &RegKey, name: &str, version: &str) -> Result<Vec<PayloadFile>, String> {
    install_and_register_with(|| crate::self_install_embedded::embedded_transaction(setup, target), target, parent, name, version, None)
}

pub(crate) fn install_and_register_with(install: impl FnOnce() -> Result<InstallTransaction, String>, target: &Path, parent: &RegKey, name: &str, version: &str, language: Option<&str>) -> Result<Vec<PayloadFile>, String> {
    let transaction = install()?;
    let identity = transaction.identity()?;
    if let Err(error) = register_with_language(parent, name, target, version, identity, transaction.files(), language) {
        let rollback = transaction.rollback();
        return Err(format!("Registrierung fehlgeschlagen: {error}. Rücknahme: {}", match rollback { Ok(()) => "durchgeführt".into(), Err(e) => format!("unvollständig: {e}") }));
    }
    Ok(transaction.commit())
}

pub(crate) fn uninstall_and_unregister(target: &Path, parent: &RegKey, name: &str) -> Result<Vec<PathBuf>, String> {
    uninstall_reporting(target, parent, name, |_| {})
}

pub(crate) fn uninstall_reporting(target: &Path, parent: &RegKey, name: &str, mut report: impl FnMut(crate::self_install_progress::SetupProgress)) -> Result<Vec<PathBuf>, String> {
    use crate::self_install_progress::{SetupPhase, SetupProgress};
    // Check ownership before touching program files. The registration is
    // deliberately kept until the listed files were processed successfully.
    let root = crate::self_install_registry::check_ownership(parent, name, target)?;
    let files = crate::self_install_registry::registered_files(parent, name)?;
    let mut retained = crate::self_install::remove_from_directory_reporting(&root, &files, |done, total| {
        report(SetupProgress::counted(SetupPhase::RemovingProgram, done, total));
    })?;
    report(SetupProgress::pending(SetupPhase::FinishingRemoval));
    retained.extend(prune_listed_directories(&root, &files));
    unregister(parent, name, target)?;
    if root.mark_delete().is_err() && retained.is_empty() { retained.push(PathBuf::from(".")); }
    drop(root);
    Ok(retained)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_CREATED_NEW_KEY};

    #[test]
    fn lifecycle_registers_removes_and_rolls_back_without_touching_foreign_data() {
        let suffix = format!("{}-{}", std::process::id(), getrandom::u64().unwrap());
        let base = std::env::temp_dir().join(format!("nms-lifecycle-test-{suffix}"));
        let payload = base.join("payload"); fs::create_dir_all(&payload).unwrap();
        fs::write(payload.join("app.exe"), b"fixture-app").unwrap();
        fs::write(payload.join("uninstall.exe"), b"fixture-uninstall").unwrap();
        fs::create_dir_all(payload.join("runtime\\nested")).unwrap();
        fs::write(payload.join("runtime\\nested\\runtime.dll"), b"fixture-runtime").unwrap();
        let model = base.join("user-model.gguf"); fs::write(&model, b"keep").unwrap();
        let package = base.join("fixture.nmspkg");
        let stub = base.join("stub.exe"); let mut stub_data = vec![0u8; 128]; stub_data[..2].copy_from_slice(b"MZ"); fs::write(&stub, stub_data).unwrap();
        let setup = base.join("setup-fixture.exe");
        let built = crate::background_command("python").current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer"))
            .arg("-c").arg("import sys; from pathlib import Path; from self_package import build_bundle,join_stub_and_bundle; build_bundle(Path(sys.argv[1]), Path(sys.argv[2])); join_stub_and_bundle(Path(sys.argv[3]),Path(sys.argv[2]),Path(sys.argv[4]))")
            .arg(&payload).arg(&package).arg(&stub).arg(&setup).status().unwrap(); assert!(built.success());
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let prefix = format!("Software\\NemoryLifecycleTest-{suffix}");
        let (parent, disposition) = root.create_subkey_with_flags(&prefix, KEY_ALL_ACCESS).unwrap(); assert_eq!(disposition, REG_CREATED_NEW_KEY);
        let target = base.join("program with spaces");
        let _files = install_embedded_and_register(&setup, &target, &parent, "Owned", "0.1.0").unwrap();
        assert!(target.join("app.exe").is_file()); assert!(parent.open_subkey("Owned").is_ok());
        let (foreign, _) = parent.create_subkey("Foreign").unwrap(); foreign.set_value("NmsOwner", &"foreign").unwrap(); drop(foreign);
        assert!(uninstall_and_unregister(&target, &parent, "Foreign").is_err());
        assert_eq!(fs::read(target.join("app.exe")).unwrap(), b"fixture-app");
        fs::write(target.join("user-file.txt"), b"keep").unwrap();
        fs::create_dir(target.join("unknown-empty-directory")).unwrap();
        fs::create_dir(target.join("runtime\\user-directory")).unwrap();
        let retained = uninstall_and_unregister(&target, &parent, "Owned").unwrap();
        assert_eq!(retained, [PathBuf::from("runtime")]); assert!(parent.open_subkey("Owned").is_err());
        assert!(!target.join("app.exe").exists()); assert_eq!(fs::read(target.join("user-file.txt")).unwrap(), b"keep");
        assert!(!target.join("runtime\\nested").exists());
        assert!(target.join("runtime\\user-directory").is_dir());
        assert!(target.join("unknown-empty-directory").is_dir());
        assert_eq!(fs::read(&model).unwrap(), b"keep");
        let corrupt_target = base.join("corrupt-manifest");
        install_and_register(&package, &corrupt_target, &parent, "Corrupt", "0.1.0").unwrap();
        let corrupt = parent.open_subkey_with_flags("Corrupt", KEY_ALL_ACCESS).unwrap();
        let manifest: String = corrupt.get_value("NmsFiles").unwrap();
        corrupt.set_value("NmsFiles", &"not valid JSON").unwrap();
        assert!(uninstall_and_unregister(&corrupt_target, &parent, "Corrupt").is_err());
        assert!(corrupt_target.join("app.exe").is_file());
        let traversal = serde_json::to_string(&[PayloadFile { relative: "../user-model.gguf".into(), sha256: [0; 32] }]).unwrap();
        corrupt.set_value("NmsFiles", &traversal).unwrap();
        assert!(uninstall_and_unregister(&corrupt_target, &parent, "Corrupt").is_err());
        assert_eq!(fs::read(&model).unwrap(), b"keep");
        corrupt.set_value("NmsFiles", &manifest).unwrap(); drop(corrupt);
        assert!(uninstall_and_unregister(&corrupt_target, &parent, "Corrupt").unwrap().is_empty());
        assert!(!corrupt_target.exists());
        let changed_target = base.join("changed-program");
        let _changed_files = install_and_register(&package, &changed_target, &parent, "Changed", "0.1.0").unwrap();
        fs::write(changed_target.join("app.exe"), b"user-modified").unwrap();
        let retained = uninstall_and_unregister(&changed_target, &parent, "Changed").unwrap();
        assert_eq!(retained, [PathBuf::from("app.exe")]);
        assert_eq!(fs::read(changed_target.join("app.exe")).unwrap(), b"user-modified");
        assert!(!changed_target.join("uninstall.exe").exists());
        let failed_target = base.join("rollback");
        let error = install_and_register(&package, &failed_target, &parent, "Foreign", "0.1.0").unwrap_err();
        assert!(error.contains("Rücknahme: durchgeführt")); assert!(!failed_target.exists());
        assert_eq!(parent.open_subkey("Foreign").unwrap().get_value::<String,_>("NmsOwner").unwrap(), "foreign");
        assert_eq!(fs::read(&model).unwrap(), b"keep");
        parent.delete_subkey("Foreign").unwrap(); drop(parent); root.delete_subkey(prefix).unwrap();
        let resolved = dunce::canonicalize(&base).unwrap();
        assert_eq!(resolved.parent(), Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));
        fs::remove_dir_all(resolved).unwrap();
    }
}
