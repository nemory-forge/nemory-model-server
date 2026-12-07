//! Prototype for the machine-wide installer worker. This module is not exposed
//! to the user interface until UAC handoff and uninstall cleanup are ready.
use std::path::{Path, PathBuf};
use winreg::{enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, KEY_WOW64_64KEY}, RegKey};
use crate::self_install_progress::{SetupPhase, SetupProgress};

pub(crate) use crate::localization::{INSTALL_REGISTRY_PARENT as UNINSTALL_PARENT, INSTALL_REGISTRY_NAME as UNINSTALL_NAME};

pub(crate) fn elevated() -> Result<bool, String> {
    use windows_sys::Win32::{Foundation::CloseHandle, Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation}, System::Threading::{GetCurrentProcess, OpenProcessToken}};
    let mut token = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 { return Err("Windows-Berechtigungen konnten nicht geprüft werden.".into()); }
    let mut value = TOKEN_ELEVATION::default(); let mut size = 0;
    let ok = unsafe { GetTokenInformation(token, TokenElevation, (&mut value as *mut TOKEN_ELEVATION).cast(), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut size) };
    unsafe { CloseHandle(token); }
    if ok == 0 { return Err("Windows-Berechtigungen konnten nicht geprüft werden.".into()); }
    Ok(value.TokenIsElevated != 0)
}

pub(crate) fn uninstall_parent() -> Result<RegKey, String> {
    if !elevated()? { return Err("Für die Installation sind Administratorrechte erforderlich.".into()); }
    RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(UNINSTALL_PARENT, KEY_READ | KEY_WRITE | KEY_WOW64_64KEY)
        .map_err(|_| "Windows-Installationseinträge sind nicht beschreibbar.".into())
}

pub(crate) fn install(setup: &Path, target: &Path, version: &str) -> Result<(), String> {
    let parent = uninstall_parent()?;
    crate::self_install_lifecycle::install_embedded_and_register(setup, target, &parent, UNINSTALL_NAME, version)?;
    Ok(())
}

pub(crate) fn install_locked(package:&mut crate::self_install_embedded::LockedBundle,target:&Path,version:&str,language:Option<&str>,mut report:impl FnMut(SetupProgress))->Result<Vec<String>,String>{
    let parent=uninstall_parent()?;
    crate::self_install_lifecycle::install_and_register_with(|| {
        let transaction = package.transaction_reporting(target, |done, total| report(SetupProgress::counted(SetupPhase::Extracting, done, total)))?;
        report(SetupProgress::pending(SetupPhase::Registering));
        Ok(transaction)
    },target,&parent,UNINSTALL_NAME,version,language)?;
    Ok(if cfg!(feature="local-update-test"){Vec::new()}else{crate::self_install_shortcuts::install(&parent,UNINSTALL_NAME,target)})
}

pub(crate) fn verify_installation(target:&Path)->Result<(),String>{
 let parent=uninstall_parent()?;
 crate::self_install_registry::check_ownership(&parent,UNINSTALL_NAME,target)?;
 if parent.open_subkey(UNINSTALL_NAME).map_err(|_|"Installationseintrag fehlt.")?.get_raw_value(crate::self_install_registry::update_registry_recovery::PENDING).is_ok(){
    return Err("Eine Update-Wiederherstellung steht aus. Windows neu starten und als Administrator anmelden.".into());
 }
 Ok(())
}

/// Files that were changed or added after installation are left in place.
/// This must run from a separately protected helper, not from an executable
/// still locked inside the directory being removed.
pub(crate) fn uninstall(target: &Path, report: impl FnMut(SetupProgress)) -> Result<Vec<PathBuf>, String> {
    let parent = uninstall_parent()?;
    let _ownership=crate::self_install_registry::check_ownership(&parent,UNINSTALL_NAME,target)?;
    if parent.open_subkey(UNINSTALL_NAME).map_err(|_|"Installationseintrag fehlt.")?.get_raw_value(crate::self_install_registry::update_registry_recovery::PENDING).is_ok(){
        return Err("Eine Update-Wiederherstellung steht aus. Windows neu starten und als Administrator anmelden.".into());
    }
    let mut shortcuts=crate::self_install_shortcuts::remove(&parent,UNINSTALL_NAME);
    shortcuts.extend(crate::self_install_lifecycle::uninstall_reporting(target, &parent, UNINSTALL_NAME, report)?);
    Ok(shortcuts)
}

fn stage_checked(parent:&RegKey,name:&str,target:&Path,protected_parent:&Path,require_current:bool)->Result<crate::self_install_helper::StagedHelper,String>{
    use crate::self_install_safe_fs::{Directory,file_identity};
    let source=crate::self_install_registry::check_ownership_read_only(parent,name,target)?;
    let files=crate::self_install_registry::registered_files(parent,name)?;
    let entry=files.iter().find(|f|f.relative==Path::new("uninstall.exe")).ok_or("Deinstallationsdatei fehlt im Installationseintrag.")?;
    if require_current {
        let current=std::env::current_exe().map_err(|_|"Deinstallationsprogramm ist nicht verfügbar.")?;
        let current=std::fs::File::open(current).map_err(|_|"Deinstallationsprogramm ist nicht lesbar.")?;
        let registered=source.read_file("uninstall.exe")?;
        if file_identity(&current)?!=file_identity(&registered)? {return Err("Das laufende Deinstallationsprogramm gehört nicht zu dieser Installation.".into())}
    }
    let canonical=dunce::canonicalize(protected_parent).map_err(|_|"Geschützter temporärer Ordner ist nicht verfügbar.")?;
    let base=Directory::open_root(&canonical)?;
    crate::self_install_helper::stage(&source,&base,&canonical,&entry.sha256)
}

/// The system resolves this location, independently of user environment variables.
pub(crate) fn program_data() -> Result<PathBuf,String> {
    use windows::Win32::{System::Com::CoTaskMemFree,UI::Shell::{FOLDERID_ProgramData,KF_FLAG_DEFAULT,SHGetKnownFolderPath}};
    let value=unsafe{SHGetKnownFolderPath(&FOLDERID_ProgramData,KF_FLAG_DEFAULT,None)}.map_err(|_|"Windows-Programm-Datenordner ist nicht verfügbar.")?;
    let path=unsafe{value.to_string()};unsafe{CoTaskMemFree(Some(value.0.cast()))};
    Ok(PathBuf::from(path.map_err(|_|"Windows-Programm-Datenordner ist ungültig.")?))
}
/// Must run elevated. ProgramData is resolved by Windows, not a user setting.
pub(crate) fn stage_machine_uninstaller(target:&Path)->Result<crate::self_install_helper::StagedHelper,String>{
    let parent=uninstall_parent()?;
    stage_checked(&parent,UNINSTALL_NAME,target,&program_data()?,true)
}

/// Stage the registered helper for an elevated standalone setup. Its identity
/// and hash are checked against the installed package before it can run.
pub(crate) fn stage_setup_update_helper(target:&Path)->Result<crate::self_install_helper::StagedHelper,String>{
    let parent=uninstall_parent()?;
    stage_checked(&parent,UNINSTALL_NAME,target,&program_data()?,false)
}

#[cfg(test)]
mod tests {
    use super::stage_checked;
    #[test]
    fn stages_only_the_registered_unmodified_uninstaller(){
        use sha2::{Digest,Sha256};use winreg::{enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS,REG_CREATED_NEW_KEY},RegKey};use crate::self_install_safe_fs::Directory;
        let suffix=format!("{}-{}",std::process::id(),getrandom::u64().unwrap());let root=std::env::temp_dir().join(format!("nms-machine-stage-{suffix}"));std::fs::create_dir(&root).unwrap();let target=root.join("target");let temp=root.join("temp");std::fs::create_dir(&target).unwrap();std::fs::create_dir(&temp).unwrap();
        std::fs::write(target.join("app.exe"),b"app").unwrap();std::fs::write(target.join("uninstall.exe"),b"uninstaller").unwrap();
        let entries=[crate::self_install::PayloadFile{relative:"app.exe".into(),sha256:Sha256::digest(b"app").into()},crate::self_install::PayloadFile{relative:"uninstall.exe".into(),sha256:Sha256::digest(b"uninstaller").into()}];
        let registry=RegKey::predef(HKEY_CURRENT_USER);let key=format!("Software\\NemoryMachineStage-{suffix}");let (parent,disposition)=registry.create_subkey_with_flags(&key,KEY_ALL_ACCESS).unwrap();assert_eq!(disposition,REG_CREATED_NEW_KEY);
        let identity=Directory::open_root(&target).unwrap().identity().unwrap();crate::self_install_registry::register(&parent,"Owned",&target,"0.1.0",identity,&entries).unwrap();
        assert!(stage_checked(&parent,"Owned",&target,&temp,true).is_err());
        let item=stage_checked(&parent,"Owned",&target,&temp,false).unwrap();assert_eq!(std::fs::read(item.path()).unwrap(),b"uninstaller");drop(item);
        std::fs::write(target.join("uninstall.exe"),b"modified").unwrap();assert!(stage_checked(&parent,"Owned",&target,&temp,false).is_err());
        crate::self_install_registry::unregister(&parent,"Owned",&target).unwrap();drop(parent);registry.delete_subkey(key).unwrap();std::fs::remove_file(target.join("app.exe")).unwrap();std::fs::remove_file(target.join("uninstall.exe")).unwrap();std::fs::remove_dir(target).unwrap();std::fs::remove_dir(temp).unwrap();std::fs::remove_dir(root).unwrap();
    }    #[test]
    fn elevation_check_is_read_only_and_returns_a_boolean() {
        super::elevated().expect("Das Windows-Zugriffstoken muss lesbar sein.");
    }
}
