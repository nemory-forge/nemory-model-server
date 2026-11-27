//! Native UAC handoff. The caller must choose a trusted worker.
use std::{ffi::OsStr, os::windows::ffi::OsStrExt};

/// Quote one argument according to the Windows C runtime command-line rules.
/// Keep UTF-16 intact so non-ASCII installation paths are not changed.
fn quote_arg(value: &OsStr) -> Result<Vec<u16>, String> {
    let value: Vec<u16> = value.encode_wide().collect();
    if value.contains(&0) { return Err("Ein Argument enthält ein ungültiges Nullzeichen.".into()); }
    let mut result = vec![b'"' as u16];
    let mut slashes = 0usize;
    for ch in value {
        if ch == b'\\' as u16 { slashes += 1; continue; }
        if ch == b'"' as u16 {
            result.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2 + 1));
        } else {
            result.extend(std::iter::repeat_n(b'\\' as u16, slashes));
        }
        slashes = 0;
        result.push(ch);
    }
    result.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
    result.push(b'"' as u16);
    Ok(result)
}

pub(crate) fn parameters(args: &[&OsStr]) -> Result<Vec<u16>, String> {
    let mut output = Vec::new();
    for (index, arg) in args.iter().enumerate() {
        if index != 0 { output.push(b' ' as u16); }
        output.extend(quote_arg(arg)?);
    }
    output.push(0);
    Ok(output)
}

/// Starts an explicitly identified worker with the Windows UAC prompt. The
/// worker must already reside in a directory protected from unprivileged path
/// replacement; the caller must not pass arbitrary user-selected executables.
pub(crate) fn launch_elevated(executable:&std::path::Path,args:&[&OsStr])->Result<u32,String>{
    launch_with_verb(executable,args,"runas")
}
pub(crate) fn launch_with_verb(executable:&std::path::Path,args:&[&OsStr],verb:&str)->Result<u32,String>{
    use std::{fs::OpenOptions,os::windows::fs::{MetadataExt,OpenOptionsExt}};
    use windows_sys::Win32::{Foundation::{CloseHandle,WAIT_OBJECT_0},Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT,FILE_FLAG_OPEN_REPARSE_POINT,FILE_SHARE_READ},System::Threading::{GetExitCodeProcess,WaitForSingleObject},UI::{Shell::{ShellExecuteExW,SHELLEXECUTEINFOW,SEE_MASK_NOCLOSEPROCESS},WindowsAndMessaging::SW_HIDE}};
    if !executable.is_absolute(){return Err("Arbeitshilfe ist nicht eindeutig angegeben.".into())}
    let path=dunce::canonicalize(executable).map_err(|_|"Arbeitshilfe ist nicht verfügbar.")?;
    let lock=OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&path).map_err(|_|"Arbeitshilfe kann nicht geschützt geöffnet werden.")?;
    let meta=lock.metadata().map_err(|_|"Arbeitshilfe kann nicht geprüft werden.")?;if !meta.is_file()||meta.file_attributes()&FILE_ATTRIBUTE_REPARSE_POINT!=0{return Err("Arbeitshilfe ist keine reguläre Datei.".into())}
    let wide:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();
    let verb:Vec<u16>=OsStr::new(verb).encode_wide().chain(Some(0)).collect();let params=parameters(args)?;
    let working:Vec<u16>=canonical_windows_system_dir()?.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut info=SHELLEXECUTEINFOW::default();info.lpDirectory=working.as_ptr();info.cbSize=std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;info.fMask=SEE_MASK_NOCLOSEPROCESS;info.lpVerb=verb.as_ptr();info.lpFile=wide.as_ptr();info.lpParameters=params.as_ptr();info.nShow=SW_HIDE;
    if unsafe{ShellExecuteExW(&mut info)}==0{let error=std::io::Error::last_os_error();return Err(if error.raw_os_error()==Some(1223){"Die Windows-Administratorabfrage wurde abgebrochen.".into()}else{format!("Die Arbeitshilfe konnte nicht gestartet werden: {error}")})}
    if info.hProcess.is_null(){return Err("Windows hat keinen Arbeitshilfe-Prozess gemeldet.".into())}
    let result=if unsafe{WaitForSingleObject(info.hProcess,u32::MAX)}!=WAIT_OBJECT_0 {Err("Auf das Ende der Arbeitshilfe konnte nicht gewartet werden.".into())}else{let mut code=0u32;if unsafe{GetExitCodeProcess(info.hProcess,&mut code)}==0{Err("Das Ergebnis der Arbeitshilfe ist nicht verfügbar.".into())}else{Ok(code)}};
    unsafe{CloseHandle(info.hProcess)};drop(lock);result
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::{OsStr, OsString}, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{Foundation::LocalFree, UI::Shell::CommandLineToArgvW};

    #[test]
    #[ignore = "invoked only as the UAC worker fixture"]
    fn elevated_worker_fixture() {
        assert!(crate::self_install_machine::elevated().unwrap(), "Worker was not elevated");
    }

    #[test]
    #[ignore = "requests Windows administrator permission for an isolated fixture"]
    fn real_uac_handoff_runs_elevated_fixture() {
        let executable = std::env::current_exe().unwrap();
        let args = [OsStr::new("--ignored"), OsStr::new("--exact"), OsStr::new("self_install_elevation::tests::elevated_worker_fixture")];
        assert_eq!(super::launch_elevated(&executable, &args).unwrap(), 0);
    }

    #[test]
    fn launches_hidden_windows_executable_and_reports_exit_code() {
        let root = std::env::var_os("SystemRoot").expect("SystemRoot");
        let executable = std::path::PathBuf::from(root).join("System32").join("whoami.exe");
        assert_eq!(super::launch_with_verb(&executable, &[OsStr::new("/ ?" )], "open").unwrap(), 1);
    }

    #[test]
    fn paths_and_quotes_survive_a_windows_argument_roundtrip() {
        let values = ["--worker", r"E:\Programme mit Leerzeichen\Nemory\", "", "ä文字", "a\"b", r"ends\\", "& keine Shell", "$(nichts ausführen)", "ein\tTab", "\"", "\\\"", "\\\\\""];
        // CommandLineToArgvW treats the first token as the program name.
        let mut args = vec![OsStr::new("fixture.exe")];
        args.extend(values.iter().map(OsStr::new));
        let encoded = parameters(&args).unwrap();
        let mut count = 0;
        let argv = unsafe { CommandLineToArgvW(encoded.as_ptr(), &mut count) };
        assert!(!argv.is_null());
        assert_eq!(count as usize, args.len());
        for (index, expected) in args.iter().enumerate() {
            let ptr = unsafe { *argv.add(index) }; let mut len = 0;
            while unsafe { *ptr.add(len) } != 0 { len += 1; }
            let actual = OsString::from_wide(unsafe { std::slice::from_raw_parts(ptr, len) });
            assert_eq!(&actual, expected);
        }
        unsafe { LocalFree(argv.cast()); }
        let invalid = OsString::from_wide(&[b'a' as u16, 0, b'b' as u16]); assert!(parameters(&[invalid.as_os_str()]).is_err());
    }
}

/// Holds the verified image locked from signature verification through process
/// creation. The elevated worker must also reverify its image before changes.
pub(crate) struct SignedWorker{
 process:windows_sys::Win32::Foundation::HANDLE,
 _image:std::fs::File,
}
impl Drop for SignedWorker{
 fn drop(&mut self){unsafe{windows_sys::Win32::Foundation::CloseHandle(self.process)};}
}
impl SignedWorker{
 pub(crate) fn pid(&self)->u32{unsafe{windows_sys::Win32::System::Threading::GetProcessId(self.process)}}
 #[cfg(test)]
 fn wait(self)->Result<u32,String>{
  use windows_sys::Win32::{Foundation::WAIT_OBJECT_0,System::Threading::{WaitForSingleObject,GetExitCodeProcess}};
  if unsafe{WaitForSingleObject(self.process,30_000)}!=WAIT_OBJECT_0{return Err("Testhelfer ist nicht rechtzeitig beendet.".into())}
  let mut status=0;if unsafe{GetExitCodeProcess(self.process,&mut status)}==0{return Err("Ergebnis nicht verfügbar.".into())}Ok(status)
 }
}
fn start_signed_with_verb(executable:&std::path::Path,args:&[&OsStr],public_key:&str,signature:&str,version:&str,verb:&str)->Result<SignedWorker,String>{
 use std::{fs::OpenOptions,os::windows::fs::{MetadataExt,OpenOptionsExt}};
 use windows_sys::Win32::{Foundation::CloseHandle,Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT,FILE_FLAG_OPEN_REPARSE_POINT,FILE_SHARE_READ},UI::{Shell::{ShellExecuteExW,SHELLEXECUTEINFOW,SEE_MASK_NOCLOSEPROCESS},WindowsAndMessaging::SW_HIDE}};
 if !executable.is_absolute(){return Err("Updatepaket ist nicht eindeutig angegeben.".into())}
 let path=dunce::canonicalize(executable).map_err(|_|"Updatepaket ist nicht verfügbar.")?;
 let mut image=OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&path).map_err(|_|"Updatepaket kann nicht geschützt geöffnet werden.")?;
 let meta=image.metadata().map_err(|_|"Updatepaket kann nicht geprüft werden.")?;
 if !meta.is_file()||meta.file_attributes()&FILE_ATTRIBUTE_REPARSE_POINT!=0{return Err("Updatepaket ist keine reguläre Datei.".into())}
 crate::app_updates::verify_tauri_signature(&mut image,public_key,signature,version)?;
 let wide:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();
 let verb:Vec<u16>=OsStr::new(verb).encode_wide().chain(Some(0)).collect();let params=parameters(args)?;
 let mut info=SHELLEXECUTEINFOW::default();info.cbSize=std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;info.fMask=SEE_MASK_NOCLOSEPROCESS;info.lpVerb=verb.as_ptr();info.lpFile=wide.as_ptr();info.lpParameters=params.as_ptr();info.nShow=SW_HIDE;
 if unsafe{ShellExecuteExW(&mut info)}==0{let error=std::io::Error::last_os_error();return Err(if error.raw_os_error()==Some(1223){"Die Windows-Administratorabfrage wurde abgebrochen.".into()}else{format!("Der Updatehelfer konnte nicht gestartet werden: {error}")})}
 if info.hProcess.is_null(){return Err("Windows hat keinen Updatehelfer-Prozess gemeldet.".into())}
 if unsafe{windows_sys::Win32::System::Threading::GetProcessId(info.hProcess)}==0{unsafe{CloseHandle(info.hProcess)};return Err("Der Updatehelfer konnte nicht eindeutig geprüft werden.".into())}
 Ok(SignedWorker{process:info.hProcess,_image:image})
}
pub(crate) fn start_signed_elevated(executable:&std::path::Path,args:&[&OsStr],public_key:&str,signature:&str,version:&str)->Result<SignedWorker,String>{
 start_signed_with_verb(executable,args,public_key,signature,version,"runas")
}
#[cfg(test)]
mod signed_launch_tests{
 use super::*;use std::process::Stdio;
 #[test]#[ignore="launched only as a signed local test worker"]
 fn signed_worker_fixture(){}
 #[test]#[ignore="signs a local test executable with the dedicated test key"]
 fn signed_worker_blocks_tampering_and_bad_signature_before_launch(){
  let base=std::env::temp_dir().join(format!("nms-signed-launch-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();
  let exe=base.join("worker.exe");std::fs::copy(std::env::current_exe().unwrap(),&exe).unwrap();
  let node=r"E:\Development\Tools\NemoryModelServer\node-v24.22.3\node-v24.22.3-win-x64\node.exe";let cli=r"E:\Development\Tools\NemoryModelServer\tauri-cli\node_modules\@tauri-apps\cli\tauri.js";let key=r"E:\Development\Tools\NemoryModelServer\nms-update-signature-test\test.key";
  let output=crate::background_command(node).arg(cli).args(["signer","sign","--private-key-path",key,"--password","test-only","--app-version","0.1.1"]).arg(&exe).stdin(Stdio::null()).output().unwrap();assert!(output.status.success());
  let sig=std::fs::read_to_string(base.join("worker.exe.sig")).unwrap();let public=include_str!("../tests/fixtures/update-test.pub");
  let args=[OsStr::new("--ignored"),OsStr::new("--exact"),OsStr::new("self_install_elevation::signed_launch_tests::signed_worker_fixture")];
  assert!(start_signed_with_verb(&exe,&args,public,"invalid","0.1.1","open").is_err());
  let worker=start_signed_with_verb(&exe,&args,public,&sig,"0.1.1","open").unwrap();assert_ne!(worker.pid(),0);assert!(std::fs::write(&exe,b"tampered").is_err());assert_eq!(worker.wait().unwrap(),0);
  std::fs::remove_file(base.join("worker.exe.sig")).unwrap();std::fs::remove_file(&exe).unwrap();std::fs::remove_dir(base).unwrap();
 }
}

#[cfg(test)]
mod signed_uac_tests{
 use super::*;use std::process::Stdio;
 #[test]#[ignore="launched only as the signed elevated local test worker"]
 fn signed_elevated_worker_fixture(){
  use sha2::{Digest,Sha256};use crate::self_install::PayloadFile;use crate::self_install_safe_fs::Directory;
  assert!(crate::self_install_machine::elevated().unwrap());
  let exe=std::env::current_exe().unwrap();let base=exe.parent().unwrap();let trace=base.join("failure.txt");std::panic::set_hook(Box::new(move|e|{let _=std::fs::write(&trace,e.to_string());}));
  assert!(base.file_name().unwrap().to_string_lossy().starts_with("nms-signed-uac-"));
  assert_eq!(dunce::canonicalize(base.parent().unwrap()).unwrap(),dunce::canonicalize(r"E:\Development\Tools\NemoryModelServer\temp").unwrap());
  let stage_path=dunce::canonicalize(base.join("protected-stage")).unwrap();let stage_parent=Directory::open_root(&stage_path).unwrap();
  let signed=crate::self_install_update_stage::stage_signed(&base.join("signed-fixture.bin"),&stage_parent,&stage_path,include_str!("../tests/fixtures/update-test.pub"),include_str!("../tests/fixtures/update-test.sig"),"0.1.1").unwrap();
  assert!(std::fs::write(signed.path(),b"tampered").is_err());drop(signed);drop(stage_parent);
  let active=Directory::open_root(&base.join("active")).unwrap();let staged=Directory::open_root(&base.join("staged")).unwrap();let backup=Directory::open_root(&base.join("backup")).unwrap();
  let entry=|name:&str,bytes:&[u8]|PayloadFile{relative:name.into(),sha256:Sha256::digest(bytes).into()};
  let old=[entry("app.exe",b"old"),entry("uninstall.exe",b"uninstaller"),entry("nms-installed.marker",b"marker")];
  let new=[entry("app.exe",b"new"),entry("uninstall.exe",b"uninstaller"),entry("nms-installed.marker",b"marker")];
  use winreg::{RegKey,enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS}};
  let name=format!("Software\\{}",base.file_name().unwrap().to_string_lossy());
  let reg=RegKey::predef(HKEY_CURRENT_USER);let parent=reg.open_subkey_with_flags(&name,KEY_ALL_ACCESS).unwrap();
  crate::self_install_registry::update_registry_recovery::begin(&parent,"Owned",&base.join("active")).unwrap();
  let swap=crate::self_install_upgrade::apply(&active,&staged,&backup,&old,&new,None).unwrap();
  crate::self_install_registry::update_registry_recovery::install_metadata(&parent,"Owned",&base.join("active"),&new,"0.1.1").unwrap();
  crate::self_install_registry::update_registry_recovery::finish(&parent,"Owned",&base.join("active")).unwrap();swap.commit();
 }
 #[test]#[ignore="requests Windows UAC for a dedicated signed local test executable"]
 fn signed_worker_runs_through_real_windows_uac(){println!("Test parent elevated: {}",crate::self_install_machine::elevated().unwrap());
  let base=std::env::temp_dir().join(format!("nms-signed-uac-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();
  for name in ["active","staged","backup","protected-stage"]{std::fs::create_dir(base.join(name)).unwrap()}
  std::fs::write(base.join("signed-fixture.bin"),include_bytes!("../tests/fixtures/update-test.bin")).unwrap();
  std::fs::write(base.join("active/app.exe"),b"old").unwrap();std::fs::write(base.join("staged/app.exe"),b"new").unwrap();
  for name in ["active","staged"]{std::fs::write(base.join(name).join("nms-installed.marker"),b"marker").unwrap();std::fs::write(base.join(name).join("uninstall.exe"),b"uninstaller").unwrap()}
  use sha2::{Digest,Sha256};use crate::self_install::PayloadFile;use crate::self_install_safe_fs::Directory;use winreg::{RegKey,enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS}};
  let entry=|name:&str,bytes:&[u8]|PayloadFile{relative:name.into(),sha256:Sha256::digest(bytes).into()};
  let old=[entry("app.exe",b"old"),entry("uninstall.exe",b"uninstaller"),entry("nms-installed.marker",b"marker")];
  let reg=RegKey::predef(HKEY_CURRENT_USER);let regname=format!("Software\\{}",base.file_name().unwrap().to_string_lossy());let(parent,_)=reg.create_subkey_with_flags(&regname,KEY_ALL_ACCESS).unwrap();
  let active=Directory::open_root(&base.join("active")).unwrap();crate::self_install_registry::register(&parent,"Owned",&base.join("active"),"0.1.0",active.identity().unwrap(),&old).unwrap();drop(active);
  std::fs::write(base.join("profile.ini"),b"user profile").unwrap();std::fs::write(base.join("model.gguf"),b"user model").unwrap();
  let exe=base.join("worker.exe");std::fs::copy(std::env::current_exe().unwrap(),&exe).unwrap();
  let node=r"E:\Development\Tools\NemoryModelServer\node-v24.22.3\node-v24.22.3-win-x64\node.exe";let cli=r"E:\Development\Tools\NemoryModelServer\tauri-cli\node_modules\@tauri-apps\cli\tauri.js";let key=r"E:\Development\Tools\NemoryModelServer\nms-update-signature-test\test.key";
  let output=crate::background_command(node).arg(cli).args(["signer","sign","--private-key-path",key,"--password","test-only","--app-version","0.1.1"]).arg(&exe).stdin(Stdio::null()).output().unwrap();assert!(output.status.success());
  let sig=std::fs::read_to_string(base.join("worker.exe.sig")).unwrap();let public=include_str!("../tests/fixtures/update-test.pub");
  let args=[OsStr::new("--ignored"),OsStr::new("--exact"),OsStr::new("self_install_elevation::signed_uac_tests::signed_elevated_worker_fixture")];
  assert!(start_signed_elevated(&exe,&args,public,"invalid","0.1.1").is_err());
  assert_eq!(std::fs::read(base.join("active/app.exe")).unwrap(),b"old");
  let worker=start_signed_elevated(&exe,&args,public,&sig,"0.1.1").unwrap();assert_ne!(worker.pid(),0);assert!(std::fs::write(&exe,b"tampered").is_err());assert_eq!(worker.wait().unwrap(),0);
  assert_eq!(std::fs::read(base.join("active/app.exe")).unwrap(),b"new");assert_eq!(std::fs::read_dir(base.join("protected-stage")).unwrap().count(),0);
  assert_eq!(std::fs::read(base.join("profile.ini")).unwrap(),b"user profile");assert_eq!(std::fs::read(base.join("model.gguf")).unwrap(),b"user model");
  let entry=parent.open_subkey("Owned").unwrap();assert_eq!(entry.get_value::<String,_>("DisplayVersion").unwrap(),"0.1.1");drop(entry);
  let active=Directory::open_root(&base.join("active")).unwrap();crate::self_install::verify_installed_payload(&active,&crate::self_install_registry::registered_files(&parent,"Owned").unwrap()).unwrap();drop(active);
  crate::self_install_registry::unregister(&parent,"Owned",&base.join("active")).unwrap();drop(parent);reg.delete_subkey(regname).unwrap();
  let resolved=dunce::canonicalize(&base).unwrap();assert_eq!(resolved.parent(),Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));assert!(resolved.file_name().unwrap().to_string_lossy().starts_with("nms-signed-uac-"));std::fs::remove_dir_all(resolved).unwrap();
 }
}

#[cfg(test)]
mod signed_uac_recovery_tests{
 use super::*;use sha2::{Digest,Sha256};use crate::self_install::PayloadFile;use crate::self_install_safe_fs::Directory;
 use winreg::{RegKey,enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS}};
 fn fixture_base()->std::path::PathBuf{
  let exe=std::env::current_exe().unwrap();let base=exe.parent().unwrap();
  assert!(base.file_name().unwrap().to_string_lossy().starts_with("nms-uac-recovery-"));
  assert_eq!(dunce::canonicalize(base.parent().unwrap()).unwrap(),dunce::canonicalize(r"E:\Development\Tools\NemoryModelServer\temp").unwrap());
  base.to_path_buf()
 }
 fn files(app:&[u8])->Vec<PayloadFile>{
  let entry=|name:&str,data:&[u8]|PayloadFile{relative:name.into(),sha256:Sha256::digest(data).into()};
  vec![entry("app.exe",app),entry("uninstall.exe",b"uninstaller"),entry("nms-installed.marker",b"marker")]
 }
 #[test]#[ignore="run only as a signed elevated crash fixture"]
 fn signed_crash_fixture(){
  assert!(crate::self_install_machine::elevated().unwrap());let base=fixture_base();
  let a=Directory::open_root(&base.join("active")).unwrap();let s=Directory::open_root(&base.join("staged")).unwrap();let b=Directory::open_root(&base.join("backup")).unwrap();
  let reg=RegKey::predef(HKEY_CURRENT_USER);let name=format!("Software\\{}",base.file_name().unwrap().to_string_lossy());let parent=reg.open_subkey_with_flags(name,KEY_ALL_ACCESS).unwrap();
  let plan=crate::self_install_upgrade::recovery::prepare(&a,&s,&b,&files(b"old"),&files(b"new")).unwrap();
  crate::self_install_registry::update_registry_recovery::begin(&parent,"Owned",&base.join("active")).unwrap();
  let step=&plan.steps[0];crate::self_install_upgrade::move_between(crate::self_install_upgrade::recovery::root(step.from,&a,&s,&b),crate::self_install_upgrade::recovery::root(step.to,&a,&s,&b),&step.path,true).unwrap();
  std::process::exit(77);
 }
 #[test]#[ignore="run only as a signed elevated recovery fixture"]
 fn signed_recovery_fixture(){
  assert!(crate::self_install_machine::elevated().unwrap());let base=fixture_base();
  let a=Directory::open_root(&base.join("active")).unwrap();let s=Directory::open_root(&base.join("staged")).unwrap();let b=Directory::open_root(&base.join("backup")).unwrap();
  let reg=RegKey::predef(HKEY_CURRENT_USER);let name=format!("Software\\{}",base.file_name().unwrap().to_string_lossy());let parent=reg.open_subkey_with_flags(name,KEY_ALL_ACCESS).unwrap();
  crate::self_install_upgrade::recovery::recover(&a,&s,&b).unwrap();
  crate::self_install_registry::update_registry_recovery::recover(&parent,"Owned",&base.join("active")).unwrap();
 }
 #[test]#[ignore="runs two signed elevated fixture processes and stops one deliberately"]
 fn signed_elevated_worker_recovers_after_abrupt_exit(){
  use std::process::Stdio;
  let base=std::env::temp_dir().join(format!("nms-uac-recovery-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();
  for name in ["active","staged","backup"]{std::fs::create_dir(base.join(name)).unwrap()}
  for (name,app) in [("active",b"old".as_slice()),("staged",b"new".as_slice())]{let dir=base.join(name);std::fs::write(dir.join("app.exe"),app).unwrap();std::fs::write(dir.join("uninstall.exe"),b"uninstaller").unwrap();std::fs::write(dir.join("nms-installed.marker"),b"marker").unwrap();}
  std::fs::write(base.join("model.gguf"),b"model").unwrap();std::fs::write(base.join("profile.ini"),b"profile").unwrap();
  let reg=RegKey::predef(HKEY_CURRENT_USER);let regname=format!("Software\\{}",base.file_name().unwrap().to_string_lossy());let(parent,_)=reg.create_subkey_with_flags(&regname,KEY_ALL_ACCESS).unwrap();
  let active=Directory::open_root(&base.join("active")).unwrap();crate::self_install_registry::register(&parent,"Owned",&base.join("active"),"0.1.0",active.identity().unwrap(),&files(b"old")).unwrap();drop(active);
  let exe=base.join("worker.exe");std::fs::copy(std::env::current_exe().unwrap(),&exe).unwrap();
  let node=r"E:\Development\Tools\NemoryModelServer\node-v24.22.3\node-v24.22.3-win-x64\node.exe";let cli=r"E:\Development\Tools\NemoryModelServer\tauri-cli\node_modules\@tauri-apps\cli\tauri.js";let key=r"E:\Development\Tools\NemoryModelServer\nms-update-signature-test\test.key";
  assert!(crate::background_command(node).arg(cli).args(["signer","sign","--private-key-path",key,"--password","test-only","--app-version","0.1.1"]).arg(&exe).stdin(Stdio::null()).output().unwrap().status.success());
  let sig=std::fs::read_to_string(base.join("worker.exe.sig")).unwrap();let pubkey=include_str!("../tests/fixtures/update-test.pub");
  let crash=[OsStr::new("--ignored"),OsStr::new("--exact"),OsStr::new("self_install_elevation::signed_uac_recovery_tests::signed_crash_fixture")];
  assert_eq!(start_signed_elevated(&exe,&crash,pubkey,&sig,"0.1.1").unwrap().wait().unwrap(),77);
  assert!(!base.join("active/app.exe").exists());
  let recovery=[OsStr::new("--ignored"),OsStr::new("--exact"),OsStr::new("self_install_elevation::signed_uac_recovery_tests::signed_recovery_fixture")];
  assert_eq!(start_signed_elevated(&exe,&recovery,pubkey,&sig,"0.1.1").unwrap().wait().unwrap(),0);
  assert_eq!(std::fs::read(base.join("active/app.exe")).unwrap(),b"old");
  assert_eq!(std::fs::read(base.join("model.gguf")).unwrap(),b"model");assert_eq!(std::fs::read(base.join("profile.ini")).unwrap(),b"profile");
  let entry=parent.open_subkey("Owned").unwrap();assert_eq!(entry.get_value::<String,_>("DisplayVersion").unwrap(),"0.1.0");drop(entry);
  crate::self_install_registry::unregister(&parent,"Owned",&base.join("active")).unwrap();drop(parent);reg.delete_subkey(regname).unwrap();
  let resolved=dunce::canonicalize(&base).unwrap();assert_eq!(resolved.parent(),Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));assert!(resolved.file_name().unwrap().to_string_lossy().starts_with("nms-uac-recovery-"));std::fs::remove_dir_all(resolved).unwrap();
 }
}

pub(crate) fn launch_registered(executable: &std::path::Path, args: &[&OsStr], hash: &[u8;32]) -> Result<u32,String> {
    use sha2::{Digest,Sha256};
    use std::fs::OpenOptions;
    use std::io::Read;
    use std::os::windows::fs::{MetadataExt,OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        FILE_GENERIC_READ, FILE_SHARE_WRITE, FILE_ATTRIBUTE_REPARSE_POINT,
    };
    let canonical=dunce::canonicalize(executable).map_err(|_|"Installierter Helfer fehlt.")?;
    if canonical!=executable {return Err("Der Helferpfad stimmt nicht mit der registrierten Installation überein.".into())}
    let mut ancestors:Vec<_>=canonical.ancestors().skip(1).collect();
    ancestors.reverse();
    let mut locks=Vec::new();
    for dir in ancestors {
        let handle=OpenOptions::new().access_mode(FILE_GENERIC_READ)
            .share_mode(FILE_SHARE_READ|FILE_SHARE_WRITE).custom_flags(FILE_FLAG_BACKUP_SEMANTICS|FILE_FLAG_OPEN_REPARSE_POINT)
            .open(dir).map_err(|_|"Der Installationspfad kann nicht sicher gesperrt werden.")?;
        let meta=handle.metadata().map_err(|_|"Der Installationspfad ist nicht prüfbar.")?;
        if !meta.is_dir()||meta.file_attributes()&FILE_ATTRIBUTE_REPARSE_POINT!=0 {
            return Err("Der Installationspfad enthält eine Verknüpfung.".into());
        }
        locks.push(handle);
    }
    let mut image=OpenOptions::new().read(true).share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&canonical).map_err(|_|"Installierter Helfer ist gesperrt.")?;
    let meta=image.metadata().map_err(|_|"Installierter Helfer ist nicht prüfbar.")?;
    if !meta.is_file()||meta.file_attributes()&FILE_ATTRIBUTE_REPARSE_POINT!=0 {return Err("Ungültiger Installationshelfer.".into())}
    let mut digest=Sha256::new();
    let mut buffer=[0;65536];
    loop {
        let n=image.read(&mut buffer).map_err(|_|"Installierter Helfer ist nicht lesbar.")?;
        if n==0 {break}
        digest.update(&buffer[..n]);
    }
    if digest.finalize().as_slice()!=hash {return Err("Der installierte Helfer stimmt nicht mit dem Windows-Installationseintrag überein.".into())}
    let result=launch_elevated(&canonical,args);
    drop(image);
    drop(locks);
    result
}

pub(crate) fn canonical_windows_system_dir()->Result<std::path::PathBuf,String>{
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf=vec![0u16;32768];
    let size=unsafe{GetSystemDirectoryW(buf.as_mut_ptr(),buf.len() as u32)} as usize;
    if size==0||size>=buf.len(){return Err("Windows-Systemverzeichnis fehlt.".into())}
    Ok(std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..size])))
}
