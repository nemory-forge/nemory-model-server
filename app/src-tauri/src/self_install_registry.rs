//! Experimental Windows Programs-and-Features registration, not yet connected to setup.
use std::path::Path;
use winreg::{enums::{KEY_READ, KEY_WRITE, REG_CREATED_NEW_KEY}, RegKey};
use crate::self_install_safe_fs::{Directory, FileIdentity};

const OWNER: &str = "Nemory Model Server self-installer v1";

/// A registration is created only if the specified key does not already exist.
/// The caller selects the registry hive and is responsible for elevation.
pub(crate) fn register(parent: &RegKey, name: &str, target: &Path, version: &str, expected: FileIdentity, files: &[crate::self_install::PayloadFile]) -> Result<(), String> {
    register_with_language(parent, name, target, version, expected, files, None)
}

pub(crate) fn register_with_language(parent: &RegKey, name: &str, target: &Path, version: &str, expected: FileIdentity, files: &[crate::self_install::PayloadFile], language: Option<&str>) -> Result<(), String> {
    if name.is_empty() || name.contains(['\\', '/', '\0']) { return Err("Ungültiger Registrierungsschlüssel.".into()); }
    let path = dunce::canonicalize(target).map_err(|_| "Installationsordner ist nicht verfügbar.")?;
    let directory = Directory::open_root(&path)?;
    if directory.identity()? != expected { return Err("Installationsordner wurde ausgetauscht.".into()); }
    for name in ["app.exe", "uninstall.exe"] { directory.open_file(name).map_err(|_| "Die Installation ist unvollständig oder enthält ungültige Programmdateien.")?; }
    let path = path.to_str().ok_or("Ungültiger Installationspfad.")?;
    if path.contains(['"', '\n', '\r']) || version.is_empty() || version.len() > 64 { return Err("Ungültige Installationsdaten.".into()); }
    let manifest = serde_json::to_string(files).map_err(|_| "Dateiliste konnte nicht gespeichert werden.")?;
    if files.is_empty() || manifest.len() > 4 * 1024 * 1024 { return Err("Ungültige Dateiliste für die Registrierung.".into()); }
    let (key, disposition) = parent.create_subkey(name).map_err(|e| e.to_string())?;
    if disposition != REG_CREATED_NEW_KEY { return Err("Ein vorhandener Installationseintrag wird nicht überschrieben.".into()); }
    let write = (|| -> std::io::Result<()> {
        key.set_value("NmsOwner", &OWNER)?;
        key.set_value("DisplayName", &"Nemory Model Server")?;
        key.set_value("DisplayVersion", &version)?;
        if let Some(language) = language { key.set_value("NmsLanguage", &language)?; }
        key.set_value("Publisher", &"Nemory")?;
        key.set_value("InstallLocation", &path)?;
        key.set_value("NmsVolume", &expected.volume)?;
        key.set_value("NmsFileIdHigh", &expected.high)?;
        key.set_value("NmsFileIdLow", &expected.low)?;
        key.set_value("NmsFiles", &manifest)?;
        key.set_value("DisplayIcon", &format!("{path}\\app.exe"))?;
        key.set_value("UninstallString", &format!("\"{path}\\uninstall.exe\""))?;
        key.set_value("NoModify", &1u32)?;
        key.set_value("NoRepair", &1u32)?;
        Ok(())
    })();
    drop(key);
    if let Err(error) = write {
        let cleanup = parent.delete_subkey(name);
        return Err(format!("Registrierung fehlgeschlagen: {error}; Bereinigung: {}", if cleanup.is_ok() { "erfolgt" } else { "fehlgeschlagen" }));
    }
    if directory.verify_path(Path::new(path)).is_err() {
        let cleanup = parent.delete_subkey(name);
        return Err(format!("Installationsordner wurde während der Registrierung verschoben; Bereinigung: {}", if cleanup.is_ok() { "erfolgt" } else { "fehlgeschlagen" }));
    }
    Ok(())
}

/// This list is trustworthy only when the registry key is protected against
/// modification by less privileged accounts (production must use protected HKLM).
pub(crate) fn registered_files(parent: &RegKey, name: &str) -> Result<Vec<crate::self_install::PayloadFile>, String> {
    if name.is_empty() || name.contains(['\\', '/', '\0']) { return Err("Ungültiger Registrierungsschlüssel.".into()); }
    let key = parent.open_subkey_with_flags(name, KEY_READ).map_err(|e| e.to_string())?;
    let manifest: String = key.get_value("NmsFiles").map_err(|_| "Installationsdateiliste fehlt.")?;
    if manifest.is_empty() || manifest.len() > 4 * 1024 * 1024 { return Err("Ungültige Installationsdateiliste.".into()); }
    let files: Vec<crate::self_install::PayloadFile> = serde_json::from_str(&manifest).map_err(|_| "Installationsdateiliste ist beschädigt.")?;
    if files.is_empty() || files.len() > 100_000 { return Err("Ungültige Installationsdateiliste.".into()); }
    Ok(files)
}

/// Removes only a matching registration; never removes a foreign entry.
pub(crate) fn check_ownership(parent: &RegKey, name:&str,target:&Path)->Result<Directory,String>{check_ownership_with_access(parent,name,target,false)}
pub(crate) fn check_ownership_read_only(parent:&RegKey,name:&str,target:&Path)->Result<Directory,String>{check_ownership_with_access(parent,name,target,true)}
fn check_ownership_with_access(parent:&RegKey,name:&str,target:&Path,read_only:bool)->Result<Directory,String>{
    if name.is_empty() || name.contains(['\\', '/', '\0']) { return Err("Ungültiger Registrierungsschlüssel.".into()); }
    let target = dunce::canonicalize(target).map_err(|_| "Installationsordner ist nicht verfügbar.")?;
    let key = parent.open_subkey_with_flags(name, KEY_READ | KEY_WRITE).map_err(|e| e.to_string())?;
    let owner: String = key.get_value("NmsOwner").map_err(|_| "Unbekannter Installationseintrag.")?;
    let location: String = key.get_value("InstallLocation").map_err(|_| "Installationspfad fehlt.")?;
    let existing = dunce::canonicalize(location).map_err(|_| "Installationspfad ist nicht verfügbar.")?;
    let recorded = FileIdentity { volume: key.get_value("NmsVolume").map_err(|_| "Installationskennung fehlt.")?, high: key.get_value("NmsFileIdHigh").map_err(|_| "Installationskennung fehlt.")?, low: key.get_value("NmsFileIdLow").map_err(|_| "Installationskennung fehlt.")? };
    let directory = if read_only {Directory::open_read_root(&target)?} else {Directory::open_root(&target)?};
    if owner != OWNER || existing != target || directory.identity()? != recorded { return Err("Ein fremder oder ausgetauschter Installationsordner wird nicht entfernt.".into()); }
    Ok(directory)
}

pub(crate) fn unregister(parent: &RegKey, name: &str, target: &Path) -> Result<(), String> {
    let _directory = check_ownership(parent, name, target)?;
    parent.delete_subkey(name).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    #[test]
    fn isolated_registry_entry_is_owned_and_foreign_entry_is_preserved() {
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let prefix = format!("Software\\NemorySelfInstallerTest-{}-{}", std::process::id(), getrandom::u64().unwrap());
        let (parent, disposition) = root.create_subkey_with_flags(&prefix, KEY_ALL_ACCESS).unwrap();
        assert_eq!(disposition, REG_CREATED_NEW_KEY);
        let dir = std::env::temp_dir().join(format!("nms-registry-test-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("app.exe"), b"test").unwrap();
        std::fs::write(dir.join("uninstall.exe"), b"test").unwrap();
        let id = Directory::open_root(&dir).unwrap().identity().unwrap();
        let files = [crate::self_install::PayloadFile { relative: "app.exe".into(), sha256: [42; 32] }];
        register(&parent, "Owned", &dir, "0.1.0", id, &files).unwrap();
        let recovered = registered_files(&parent, "Owned").unwrap();
        assert_eq!(recovered[0].relative, files[0].relative);
        assert_eq!(recovered[0].sha256, files[0].sha256);
        let entry = parent.open_subkey("Owned").unwrap();
        assert_eq!(entry.get_value::<String, _>("DisplayName").unwrap(), "Nemory Model Server");
        assert!(entry.get_value::<String, _>("UninstallString").unwrap().contains("uninstall.exe"));
        drop(entry);
        assert!(register(&parent, "Owned", &dir, "0.1.0", id, &files).is_err());
        let moved = dir.with_extension("moved");
        std::fs::rename(&dir, &moved).unwrap(); std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("app.exe"), b"foreign").unwrap();
        assert!(unregister(&parent, "Owned", &dir).is_err());
        assert!(parent.open_subkey("Owned").is_ok());
        assert_eq!(std::fs::read(dir.join("app.exe")).unwrap(), b"foreign");
        std::fs::remove_file(dir.join("app.exe")).unwrap(); std::fs::remove_dir(&dir).unwrap();
        std::fs::rename(&moved, &dir).unwrap();
        let (foreign, _) = parent.create_subkey("Foreign").unwrap();
        foreign.set_value("NmsOwner", &"not ours").unwrap();
        foreign.set_value("InstallLocation", &dir.to_string_lossy().as_ref()).unwrap();
        drop(foreign);
        assert!(unregister(&parent, "Foreign", &dir).is_err());
        unregister(&parent, "Owned", &dir).unwrap();
        assert!(parent.open_subkey("Owned").is_err());
        assert!(parent.open_subkey("Foreign").is_ok());
        parent.delete_subkey("Foreign").unwrap();
        drop(parent);
        root.delete_subkey(prefix).unwrap();
        std::fs::remove_file(dir.join("app.exe")).unwrap();
        std::fs::remove_file(dir.join("uninstall.exe")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}

/// Experimental, isolated registry recovery test. Never used by installer
/// until coordinated with a durable filesystem journal.
pub(crate) mod update_registry_recovery {
 use super::*;
 #[derive(serde::Serialize,serde::Deserialize)]
 struct Previous{version:String,files:String}
 pub(crate) const PENDING:&str="NmsUpdatePending";
 fn sync(key:&RegKey)->Result<(),String>{
  let result=unsafe{windows_sys::Win32::System::Registry::RegFlushKey(key.raw_handle())};
  if result!=0{return Err(format!("Registrierung konnte nicht gesichert werden: {result}"))}Ok(())
 }
 pub(crate) fn begin(parent:&RegKey,name:&str,target:&Path)->Result<(),String>{
  let _owned=check_ownership(parent,name,target)?;
  let key=parent.open_subkey_with_flags(name,KEY_READ|KEY_WRITE).map_err(|e|e.to_string())?;
  if key.get_raw_value(PENDING).is_ok(){return Err("Eine Update-Wiederherstellung steht bereits aus.".into())}
  let previous=Previous{version:key.get_value("DisplayVersion").map_err(|_|"Version fehlt")?,files:key.get_value("NmsFiles").map_err(|_|"Dateiliste fehlt")?};
  if previous.files.len()>4*1024*1024{return Err("Dateiliste zu groß".into())}
  let json=serde_json::to_string(&previous).map_err(|_|"Sicherung fehlgeschlagen")?;
  key.set_value(PENDING,&json).map_err(|_|"Sicherung fehlgeschlagen")?;sync(&key)
 }
 pub(crate) fn recover(parent:&RegKey,name:&str,target:&Path)->Result<(),String>{
  let _owned=check_ownership(parent,name,target)?;
  let key=parent.open_subkey_with_flags(name,KEY_READ|KEY_WRITE).map_err(|e|e.to_string())?;
  let raw:String=key.get_value(PENDING).map_err(|_|"Update-Sicherung fehlt")?;
  if raw.len()>4*1024*1024+4096{return Err("Update-Sicherung zu groß".into())}
  let prior:Previous=serde_json::from_str(&raw).map_err(|_|"Update-Sicherung ungültig")?;
  let _:Vec<crate::self_install::PayloadFile>=serde_json::from_str(&prior.files).map_err(|_|"Gesicherte Dateiliste ungültig")?;
  key.set_value("NmsFiles",&prior.files).and_then(|_|key.set_value("DisplayVersion",&prior.version)).map_err(|_|"Wiederherstellung der Registrierung fehlgeschlagen")?;sync(&key)?;
  key.delete_value(PENDING).map_err(|_|"Sicherung konnte nicht abgeschlossen werden")?;sync(&key)
 }
 pub(crate) fn install_metadata(parent:&RegKey,name:&str,target:&Path,files:&[crate::self_install::PayloadFile],version:&str)->Result<(),String>{
  let _owned=check_ownership(parent,name,target)?;let key=parent.open_subkey_with_flags(name,KEY_READ|KEY_WRITE).map_err(|e|e.to_string())?;
  if key.get_raw_value(PENDING).is_err(){return Err("Update-Sicherung fehlt".into())}
  semver::Version::parse(version).map_err(|_|"Update-Version ist ungültig")?;
  let files=serde_json::to_string(files).map_err(|_|"Dateiliste ungültig")?;if files.len()>4*1024*1024{return Err("Dateiliste zu groß".into())}
  key.set_value("NmsFiles",&files).and_then(|_|key.set_value("DisplayVersion",&version)).map_err(|_|"Update-Registrierung fehlgeschlagen")?;sync(&key)
 }
 pub(crate) fn finish(parent:&RegKey,name:&str,target:&Path)->Result<(),String>{
  let _owned=check_ownership(parent,name,target)?;let key=parent.open_subkey_with_flags(name,KEY_READ|KEY_WRITE).map_err(|e|e.to_string())?;
  key.delete_value(PENDING).map_err(|_|"Sicherung konnte nicht abgeschlossen werden")?;sync(&key)
 }
 #[test]
 fn isolated_registry_recovers_after_each_interrupted_write(){
  use winreg::enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS};use crate::self_install::{PayloadFile,verify_installed_payload};use sha2::{Digest,Sha256};
  for step in 0..=2{
   let suffix=format!("{}-{}",std::process::id(),getrandom::u64().unwrap());let root=std::env::temp_dir().join(format!("nms-reg-recovery-{suffix}"));std::fs::create_dir(&root).unwrap();
   std::fs::write(root.join("app.exe"),b"app").unwrap();std::fs::write(root.join("uninstall.exe"),b"uninstaller").unwrap();
   let files=[PayloadFile{relative:"app.exe".into(),sha256:Sha256::digest(b"app").into()},PayloadFile{relative:"uninstall.exe".into(),sha256:Sha256::digest(b"uninstaller").into()}];
   let registry=RegKey::predef(HKEY_CURRENT_USER);let prefix=format!("Software\\NmsRecoveryTest-{suffix}");let (parent,_)=registry.create_subkey_with_flags(&prefix,KEY_ALL_ACCESS).unwrap();
   let root_dir=Directory::open_root(&root).unwrap();register(&parent,"Owned",&root,"0.1.0",root_dir.identity().unwrap(),&files).unwrap();
   begin(&parent,"Owned",&root).unwrap();let key=parent.open_subkey_with_flags("Owned",KEY_ALL_ACCESS).unwrap();
   if step>=1{key.set_value("NmsFiles",&"[]").unwrap()}if step>=2{key.set_value("DisplayVersion",&"0.2.0").unwrap()}drop(key);
   recover(&parent,"Owned",&root).unwrap();let key=parent.open_subkey("Owned").unwrap();assert_eq!(key.get_value::<String,_>("DisplayVersion").unwrap(),"0.1.0");drop(key);
   let restored=registered_files(&parent,"Owned").unwrap();verify_installed_payload(&root_dir,&restored).unwrap();
   unregister(&parent,"Owned",&root).unwrap();drop(root_dir);drop(parent);registry.delete_subkey(prefix).unwrap();std::fs::remove_file(root.join("app.exe")).unwrap();std::fs::remove_file(root.join("uninstall.exe")).unwrap();std::fs::remove_dir(root).unwrap();
  }
 }
}
