use crate::{
    app_updates,
    self_install_embedded::LockedBundle,
    self_install_machine::{self as machine, UNINSTALL_NAME},
    self_install_registry::{self as registry, update_registry_recovery as metadata},
    self_install_safe_fs::{Directory, file_identity, mark_delete},
    self_install_upgrade::{move_between, recovery},
};
use std::{ffi::OsString, fs, path::{Path,PathBuf}};
use winreg::{RegKey,enums::{HKEY_LOCAL_MACHINE,KEY_READ,KEY_WRITE,KEY_WOW64_64KEY}};

const WORK:&str=".nms-update-work";
const RESULT:&str="NmsUpdateResult";
const RECOVERY_PATH:&str="NmsUpdateRecoveryWorker";
#[cfg(feature="local-update-test")]
pub(crate) fn record_test_error(message:&str){
    if let Ok(parent)=machine::uninstall_parent(){
        if let Ok(key)=parent.open_subkey_with_flags(UNINSTALL_NAME,KEY_WRITE){let _=key.set_value("NmsUpdateTestError",&message);}
    }
}
const RUN_ONCE:&str=r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce";

fn argument(args:&[OsString], index:usize)->Result<&str,String>{
    args.get(index).and_then(|arg|arg.to_str()).ok_or_else(||"Ungültige Update-Anforderung.".into())
}

fn wait(pid:u32, expected:&Path)->Result<(),String>{
    use windows_sys::Win32::{Foundation::{CloseHandle,WAIT_OBJECT_0,ERROR_INVALID_PARAMETER},Storage::FileSystem::SYNCHRONIZE,System::Threading::{OpenProcess,WaitForSingleObject,QueryFullProcessImageNameW,PROCESS_QUERY_LIMITED_INFORMATION}};
    let handle=unsafe{OpenProcess(SYNCHRONIZE|PROCESS_QUERY_LIMITED_INFORMATION,0,pid)};
    if handle.is_null(){
        if std::io::Error::last_os_error().raw_os_error()==Some(ERROR_INVALID_PARAMETER as i32){return Ok(())}
        return Err("Der vorangegangene Prozess konnte nicht geprüft werden.".into());
    }
    let mut name=vec![0u16;32768];let mut len=name.len() as u32;
    let read=unsafe{QueryFullProcessImageNameW(handle,0,name.as_mut_ptr(),&mut len)};
    let matches=read!=0&&Path::new(&String::from_utf16_lossy(&name[..len as usize]))==expected;
    let done=!matches||unsafe{WaitForSingleObject(handle,60_000)}==WAIT_OBJECT_0;
    unsafe{CloseHandle(handle)};
    if done{Ok(())}else{Err("Die laufende App konnte nicht beendet werden. Bitte schließen und erneut versuchen.".into())}
}

fn registered(parent:&RegKey)->Result<(RegKey,PathBuf),String>{
    let key=parent.open_subkey_with_flags(UNINSTALL_NAME,KEY_READ|KEY_WRITE).map_err(|_|"Windows-Installationseintrag fehlt.")?;
    let target=PathBuf::from(key.get_value::<String,_>("InstallLocation").map_err(|_|"Registrierter Installationsordner fehlt.")?);
    Ok((key,target))
}

fn trusted_stage(parent:&Path,path:&Path,prefix:&str,leaf:&str)->Result<Directory,String>{
    let location=path.parent().ok_or("Geschützter Updateordner fehlt.")?;
    if location.parent()!=Some(parent)||path.file_name().and_then(|x|x.to_str())!=Some(leaf)||
        !location.file_name().and_then(|x|x.to_str()).is_some_and(|s|s.starts_with(prefix)){
        return Err("Ungültiger geschützter Updateordner.".into());
    }
    let dir=Directory::open_root(location)?;
    dir.verify_path(location)?;
    dir.verify_privileged_owner()?;
    Ok(dir)
}

fn bootstrap(exe:&Path,args:&[OsString],key:&RegKey,target:&Path)->Result<(),String>{
    if exe!=target.join("uninstall.exe"){return Err("Die Updateanforderung muss vom installierten Helfer kommen.".into())}
    let source=Path::new(args.get(2).ok_or("Updatepaket fehlt.")?);
    let signature=argument(args,3)?;
    let version=argument(args,4)?;
    let pid=argument(args,5)?.parse::<u32>().map_err(|_|"Ungültige Prozesskennung.")?;
    let id=argument(args,6)?;
    if id.len()!=32||!id.bytes().all(|b|b.is_ascii_hexdigit()){return Err("Ungültige Updatekennung.".into())}
    start_update(source,signature,version,pid,id,key,target,machine::stage_machine_uninstaller,|_| {})
}

pub(crate) fn start_update(
    source:&Path, signature:&str, version:&str, pid:u32, id:&str, key:&RegKey, target:&Path,
    stage_helper:impl FnOnce(&Path)->Result<crate::self_install_helper::StagedHelper,String>,
    mut report:impl FnMut(crate::self_install_progress::SetupProgress),
)->Result<(),String>{
    use crate::self_install_progress::{SetupPhase,SetupProgress};
    let current:String=key.get_value("DisplayVersion").map_err(|_|"Installierte Version fehlt.")?;
    if !semver::Version::parse(version).map_err(|_|"Ungültige Updateversion.")?.cmp_precedence(&semver::Version::parse(&current).map_err(|_|"Installierte Version ist ungültig.")?).is_gt(){
        return Err("Die Updateversion ist nicht neuer als die installierte Version.".into());
    }
    let public=app_updates::public_key().ok_or("Update-Prüfschlüssel fehlt.")?;
    let program_data=dunce::canonicalize(machine::program_data()?).map_err(|_|"Geschützter Windows-Datenordner fehlt.")?;
    let parent_dir=Directory::open_root(&program_data)?;
    let staged=crate::self_install_update_stage::stage_signed_reporting(source,&parent_dir,&program_data,public,signature,version,&mut report)?;
    let worker=stage_helper(target)?;
    // A Windows process holds its working directory open without delete sharing.
    // The worker must be able to open and later remove its own stage directory.
    let working_directory=crate::self_install_elevation::canonical_windows_system_dir()?;
    key.set_value(RESULT,&format!("{id}:pending")).map_err(|_|"Update-Status konnte nicht gesetzt werden.")?;
    let bootstrap_pid=std::process::id().to_string();
    let process=crate::background_command(&worker.path().to_string_lossy()).arg("--nms-update-apply")
        .arg(staged.path()).args([signature,version,&pid.to_string(),id,&bootstrap_pid])
        .current_dir(working_directory)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    if process.is_err(){
        let _=key.set_value(RESULT,&format!("{id}:failed"));
        return Err("Der geschützte Updatehelfer konnte nicht gestartet werden.".into());
    }
    staged.detach();
    worker.detach();
    report(SetupProgress::pending(SetupPhase::ApplyingUpdate));
    Ok(())
}

pub(crate) fn wait_for_setup_result(key:&RegKey,id:&str)->Result<(),String>{
    let deadline=std::time::Instant::now()+std::time::Duration::from_secs(12*60);
    loop {
        let result=key.get_value::<String,_>(RESULT).map_err(|_|"Das Ergebnis der Installation konnte nicht bestätigt werden.")?;
        match result.split_once(':'){
            Some((request,"ok")) if request==id => return Ok(()),
            Some((request,"failed")) if request==id => return Err("Das Update ist fehlgeschlagen.".into()),
            Some((request,"recovery")) if request==id => return Err("Starte Windows neu, damit die App-Installation wiederhergestellt werden kann.".into()),
            Some((request,"pending")) if request==id && std::time::Instant::now()<deadline => (),
            _ => return Err("Das Ergebnis der Installation konnte nicht bestätigt werden.".into()),
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

fn remove_work(active:&Directory,target:&Path,work:Directory)->Result<(),String>{
    let path=target.join(WORK);
    active.verify_path(target)?;
    work.verify_path(&path)?;
    work.verify_privileged_owner()?;
    let identity=work.identity()?;
    drop(work);
    let current=active.open_directory(WORK)?;
    if current.identity()?!=identity{return Err("Der Updateordner wurde ausgetauscht.".into())}
    current.verify_path(&path)?;
    fs::remove_dir_all(&path).map_err(|e|format!("Updateordner konnte nicht bereinigt werden: {e}"))
}

fn verify_applied(active:&Directory, files:&[crate::self_install::PayloadFile])->Result<(),String>{
    for name in ["app.exe","uninstall.exe","nms-installed.marker"] {
        if !files.iter().any(|f|f.relative==Path::new(name)){return Err(format!("Datei fehlt im Update: {name}"))}
    }
    crate::self_install::verify_installed_payload(active,files)
}

fn sync_key(key:&RegKey)->Result<(),String>{
    let status=unsafe{windows_sys::Win32::System::Registry::RegFlushKey(key.raw_handle())};
    if status!=0{return Err(format!("Updatezustand konnte nicht gesichert werden ({status})."))}
    Ok(())
}

fn install_package(parent:&RegKey,key:&RegKey,target:&Path,active:&Directory,package:&mut LockedBundle,exe:&Path,version:&str)->Result<(),String>{
    let work=active.create_secure_directory(WORK)?;
    let work_path=target.join(WORK);
    work.verify_path(&work_path)?;
    let attempt=(||->Result<(),String>{
        let staging_path=work_path.join("payload");
        let bundle=package.transaction(&staging_path)?;
        let staging=work.open_directory("payload")?;
        if staging.identity()?!=bundle.identity()?{return Err("Das vorbereitete Paket wurde ausgetauscht.".into())}
        verify_applied(&staging,bundle.files())?;
        let new=bundle.commit();
        let old=registry::registered_files(parent,UNINSTALL_NAME)?;
        let backup=work.create_directory("backup")?;
        let plan=recovery::prepare(active,&staging,&backup,&old,&new)?;
        let once=RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(RUN_ONCE,KEY_WRITE|KEY_WOW64_64KEY).map_err(|_|"Windows-Wiederherstellungsstart ist nicht verfügbar.")?;
        let command=format!("\"{}\" --nms-update-recover",exe.display());
        if command.encode_utf16().count()>260{return Err("Der Windows-Wiederherstellungspfad ist zu lang.".into())}
        key.set_value(RECOVERY_PATH,&exe.to_string_lossy().as_ref()).map_err(|_|"Wiederherstellungspfad kann nicht gespeichert werden.")?;
        sync_key(key)?;
        once.set_value(UNINSTALL_NAME,&command).map_err(|_|"Windows-Wiederherstellungsstart konnte nicht registriert werden.")?;
        sync_key(&once)?;
        metadata::begin(parent,UNINSTALL_NAME,target)?;
        let apply=(||->Result<(),String>{
            for step in &plan.steps {
                let from=recovery::root(step.from,active,&staging,&backup);
                let to=recovery::root(step.to,active,&staging,&backup);
                move_between(from,to,&step.path,true)?;
            }
            verify_applied(active,&new)?;
            metadata::install_metadata(parent,UNINSTALL_NAME,target,&new,version)?;
            metadata::finish(parent,UNINSTALL_NAME,target)
        })();
        if let Err(error)=apply {
            if key.get_raw_value(metadata::PENDING).is_ok(){
                recovery::recover(active,&staging,&backup)?;
                metadata::recover(parent,UNINSTALL_NAME,target)?;
            }
            return Err(error);
        }
        Ok(())
    })();
    if key.get_raw_value(metadata::PENDING).is_err(){
        remove_work(active,target,work)?;
    }
    attempt
}

fn lock_app(target:&Path)->Result<crate::InstanceGuard,String>{
    use windows_sys::Win32::{Foundation::{CloseHandle,GetLastError,ERROR_ALREADY_EXISTS},System::Threading::CreateMutexW};
    let name:Vec<u16>=crate::instance_mutex_name(&target.join("app.exe")).encode_utf16().chain(Some(0)).collect();
    let handle=unsafe{CreateMutexW(std::ptr::null(),0,name.as_ptr())};
    if handle.is_null(){return Err("App-Start konnte für die Aktualisierung nicht gesperrt werden.".into())}
    if unsafe{GetLastError()}==ERROR_ALREADY_EXISTS{
        unsafe{CloseHandle(handle)};
        return Err("Die App läuft noch. Bitte schließen und erneut versuchen.".into());
    }
    Ok(crate::InstanceGuard(handle))
}

fn verify_installed_helper(locked:&fs::File, exe:&Path, registered:&RegKey)->Result<(),String>{
    use sha2::{Digest,Sha256};
    use std::io::Read;
    let raw:String=registered.get_value("NmsFiles").map_err(|_|"Programmdateiliste fehlt.")?;
    let entries:Vec<crate::self_install::PayloadFile>=serde_json::from_str(&raw).map_err(|_|"Programmdateiliste ungültig.")?;
    let expected=entries.iter().find(|f|f.relative==Path::new("uninstall.exe")).ok_or("Installationshelfer fehlt.")?;
    let current=fs::File::open(exe).map_err(|_|"Der laufende Updatehelfer ist nicht lesbar.")?;
    if file_identity(locked)?!=file_identity(&current)?{return Err("Der Updatehelfer wurde ausgetauscht.".into())}
    let mut hash=Sha256::new();
    let mut reader=locked;
    let mut buf=[0u8;65536];
    loop{let count=reader.read(&mut buf).map_err(|_|"Updatehelfer nicht lesbar.")?;if count==0{break}hash.update(&buf[..count]);}
    if hash.finalize().as_slice()!=expected.sha256{return Err("Der Updatehelfer stimmt nicht mit der registrierten Kopie überein.".into())}
    Ok(())
}

pub(crate) fn entry(exe:&Path,args:&[OsString])->Result<(),String>{
    let parent=machine::uninstall_parent()?;
    let (key,target)=registered(&parent)?;
    match argument(args,1)?{
        "--nms-update"=>{registry::check_ownership_read_only(&parent,UNINSTALL_NAME,&target)?;bootstrap(exe,args,&key,&target)},
        "--nms-update-apply"=>{
            let path=PathBuf::from(args.get(2).ok_or("Geschütztes Updatepaket fehlt.")?);
            let signature=argument(args,3)?;
            let version=argument(args,4)?;
            let pid=argument(args,5)?.parse::<u32>().map_err(|_|"Ungültige Prozesskennung.")?;
            let id=argument(args,6)?;
            let bootstrap_pid=argument(args,7)?.parse::<u32>().map_err(|_|"Ungültige Prozesskennung.")?;
            let mut guard=None;
            let mut app_guard=None;
            let mut published=None;
            let mut verified_worker=false;
            let result=(||->Result<(),String>{
                let program_data=dunce::canonicalize(machine::program_data()?).map_err(|_|"Geschützter Windows-Datenordner fehlt.")?;
                let worker=trusted_stage(&program_data,exe,".nms-uninstall-","uninstall-helper.exe")
                    .map_err(|error|format!("Der geschützte Updatehelfer konnte nicht geöffnet werden. {error}"))?;
                let worker_lock=worker.read_file("uninstall-helper.exe")?;
                verify_installed_helper(&worker_lock,exe,&key)?;
                verified_worker=true;
                let staged=published.insert(trusted_stage(&program_data,&path,".nms-update-","update.exe")?);
                let mut file=staged.open_file("update.exe")?;
                app_updates::verify_tauri_signature(&mut file,app_updates::public_key().ok_or("Update-Prüfschlüssel fehlt.")?,signature,version)?;
                let mut package=LockedBundle::from_locked_file(file)?;
                wait(bootstrap_pid,&target.join("uninstall.exe"))?;
                wait(pid,&target.join("app.exe"))?;
                guard=crate::uninstall_instance_guard(&target)?;
                if guard.is_none(){return Err("Eine andere Installation oder Deinstallation läuft.".into())}
                let active=registry::check_ownership(&parent,UNINSTALL_NAME,&target)?;
                if key.get_raw_value(metadata::PENDING).is_ok(){return Err("Eine Wiederherstellung steht aus. Windows neu starten und als Administrator anmelden.".into())}
                app_guard=Some(lock_app(&target)?);
                crate::self_installer_wizard::ensure_installed_app_stopped(&target)?;
                let current:String=key.get_value("DisplayVersion").map_err(|_|"Installierte Version fehlt.")?;
                if !semver::Version::parse(version).map_err(|_|"Ungültige Updateversion.")?.cmp_precedence(&semver::Version::parse(&current).map_err(|_|"Installierte Version ist ungültig.")?).is_gt(){return Err("Dieses Update ist nicht neuer als die aktuelle Installation.".into())}
                install_package(&parent,&key,&target,&active,&mut package,exe,version)
            })();
            if let Some(staged)=published{
                if let Ok(file)=staged.open_file("update.exe"){let _=mark_delete(&file);}
                let _=staged.mark_delete();
            }
            let pending=key.get_raw_value(metadata::PENDING).is_ok();
            if !pending&&key.get_value::<String,_>(RECOVERY_PATH).ok().as_deref()==exe.to_str(){
                if let Ok(once)=RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(RUN_ONCE,KEY_WRITE|KEY_WOW64_64KEY){let _=once.delete_value(UNINSTALL_NAME);}
                let _=key.delete_value(RECOVERY_PATH);
            }
            if verified_worker&&(!pending||key.get_value::<String,_>(RECOVERY_PATH).ok().as_deref()!=exe.to_str()){
                let _=crate::self_install_cleanup::schedule_self_cleanup(exe);
            }
            drop(app_guard);
            drop(guard);
            let _=key.set_value(RESULT,&format!("{id}:{}",if result.is_ok(){"ok"}else if pending{"recovery"}else{"failed"}));
            result
        }
        "--nms-update-recover"=>{
            let stored:String=key.get_value(RECOVERY_PATH).map_err(|_|"Keine Update-Wiederherstellung registriert.")?;
            if Path::new(&stored)!=exe{return Err("Der Wiederherstellungshelfer ist nicht registriert.".into())}
            let program_data=dunce::canonicalize(machine::program_data()?).map_err(|_|"Geschützter Windows-Datenordner fehlt.")?;
            let _trusted=trusted_stage(&program_data,exe,".nms-uninstall-","uninstall-helper.exe")?;
            let Some(_guard)=crate::uninstall_instance_guard(&target)? else{return Err("Eine andere Aktualisierung läuft.".into())};
            let _app_guard=lock_app(&target)?;
            crate::self_installer_wizard::ensure_installed_app_stopped(&target)?;
            let active=registry::check_ownership(&parent,UNINSTALL_NAME,&target)?;
            let work=active.open_directory(WORK)?;
            work.verify_privileged_owner()?;
            if key.get_raw_value(metadata::PENDING).is_ok(){
                recovery::recover(&active,&work.open_directory("payload")?,&work.open_directory("backup")?)?;
                metadata::recover(&parent,UNINSTALL_NAME,&target)?;
            }
            remove_work(&active,&target,work)?;
            let _=key.delete_value(RECOVERY_PATH);
            crate::self_install_cleanup::schedule_self_cleanup(exe)
        }
        _=>Err("Unbekannter Updatebefehl.".into()),
    }
}
