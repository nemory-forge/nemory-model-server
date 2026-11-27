//! Machine-wide shortcuts; delete only links whose recorded contents match.
use std::{fs,io::Read,os::windows::ffi::OsStrExt,path::{Path,PathBuf}};
use sha2::{Digest,Sha256};
use serde::{Serialize,Deserialize};
use winreg::{RegKey,enums::{KEY_READ,KEY_WRITE}};
use windows::{core::{Interface,PCWSTR},Win32::{System::Com::{CoCreateInstance,CoInitializeEx,CoUninitialize,CoTaskMemFree,IPersistFile,CLSCTX_INPROC_SERVER,COINIT_APARTMENTTHREADED},UI::Shell::{FOLDERID_CommonPrograms,FOLDERID_PublicDesktop,SHGetKnownFolderPath,KF_FLAG_DEFAULT,IShellLinkW,ShellLink}}};

#[derive(Serialize,Deserialize)]
struct Entry{path:PathBuf,sha256:[u8;32]}
fn digest(mut file:impl Read)->Result<[u8;32],String>{let mut h=Sha256::new();let mut buf=[0u8;65536];loop{let n=file.read(&mut buf).map_err(|_|"Verknüpfung ist nicht lesbar.")?;if n==0{break}h.update(&buf[..n])}Ok(h.finalize().into())}
fn known(id:&windows::core::GUID)->Result<PathBuf,String>{let raw=unsafe{SHGetKnownFolderPath(id,KF_FLAG_DEFAULT,None)}.map_err(|_|"Windows-Verknüpfungsordner ist nicht verfügbar.")?;let path=unsafe{raw.to_string()};unsafe{CoTaskMemFree(Some(raw.0.cast()))};Ok(PathBuf::from(path.map_err(|_|"Windows-Verknüpfungsordner ist ungültig.")?))}
fn wide(path:&Path)->Vec<u16>{path.as_os_str().encode_wide().chain(Some(0)).collect()}
struct Com;impl Drop for Com{fn drop(&mut self){unsafe{CoUninitialize()}}}
fn create_one(dir:&Path,target:&Path)->Result<Option<Entry>,String>{
 let dir=dunce::canonicalize(dir).map_err(|_|"Verknüpfungsordner fehlt.")?;
 let link=dir.join("Nemory Model Server.lnk");if link.exists(){return Ok(None)}
 let mut r=[0u8;16];getrandom::fill(&mut r).map_err(|_|"Zufallswert fehlt.")?;let temp=dir.join(format!(".nms-link-{}.tmp",r.iter().map(|b|format!("{b:02x}")).collect::<String>()));
 fs::OpenOptions::new().write(true).create_new(true).open(&temp).map_err(|_|"Temporäre Verknüpfung konnte nicht angelegt werden.")?;
 let result=(||->Result<Entry,String>{
  let hr=unsafe{CoInitializeEx(None,COINIT_APARTMENTTHREADED)};hr.ok().map_err(|_|"Windows-Shell konnte nicht initialisiert werden.")?;let _com=Com;
  let shell:IShellLinkW=unsafe{CoCreateInstance(&ShellLink,None,CLSCTX_INPROC_SERVER)}.map_err(|_|"Windows-Verknüpfung konnte nicht erzeugt werden.")?;
  let path=wide(target);unsafe{shell.SetPath(PCWSTR(path.as_ptr()))}.map_err(|_|"Verknüpfungsziel konnte nicht gesetzt werden.")?;
  let persist:IPersistFile=shell.cast().map_err(|_|"Windows-Verknüpfung ist nicht speicherbar.")?;
  let name=wide(&temp);unsafe{persist.Save(PCWSTR(name.as_ptr()),true)}.map_err(|_|"Windows-Verknüpfung konnte nicht gespeichert werden.")?;
  let sha=digest(fs::File::open(&temp).map_err(|_|"Verknüpfung ist nicht lesbar.")?)?;
  fs::hard_link(&temp,&link).map_err(|_|"Verknüpfung konnte nicht veröffentlicht werden; eine vorhandene Datei bleibt erhalten.")?;
  Ok(Entry{path:link,sha256:sha})
 })();let _=fs::remove_file(temp);result.map(Some)
}
fn entries(key:&RegKey)->Result<Vec<Entry>,String>{let raw:Option<String>=key.get_value("NmsShortcuts").ok();match raw{None=>Ok(Vec::new()),Some(raw)=>serde_json::from_str(&raw).map_err(|_|"Verknüpfungsliste ist beschädigt.".into())}}
fn remove_one(entry:&Entry)->Result<bool,String>{
 let parent=entry.path.parent().ok_or("Verknüpfungspfad ist ungültig.")?;let expected=known(&FOLDERID_CommonPrograms).ok().into_iter().chain(known(&FOLDERID_PublicDesktop).ok()).filter_map(|p|dunce::canonicalize(p).ok()).any(|p|dunce::canonicalize(parent).ok().as_ref()==Some(&p));
 if !expected||entry.path.file_name().is_none_or(|x|!x.eq_ignore_ascii_case("Nemory Model Server.lnk")){return Err("Unbekannte Verknüpfung bleibt erhalten.".into())}
 let directory=crate::self_install_safe_fs::Directory::open_root(parent)?;let file=match directory.open_file("Nemory Model Server.lnk"){Ok(f)=>f,Err(_)=>return Ok(false)};
 if digest(&file)?!=entry.sha256{return Ok(false)}crate::self_install_safe_fs::mark_delete(&file)?;Ok(true)
}
pub(crate) fn install(parent:&RegKey,name:&str,target:&Path)->Vec<String>{
 let key=match parent.open_subkey_with_flags(name,KEY_READ|KEY_WRITE){Ok(k)=>k,Err(_)=>return vec!["Verknüpfungen konnten nicht registriert werden.".into()]};let mut list=Vec::<Entry>::new();let mut warnings=Vec::new();
 for id in [&FOLDERID_CommonPrograms,&FOLDERID_PublicDesktop]{let result=known(id).and_then(|d|create_one(&d,&target.join("app.exe")));match result{Ok(Some(entry))=>{list.push(entry);let encoded=serde_json::to_string(&list).unwrap();if key.set_value("NmsShortcuts",&encoded).is_err(){let last=list.pop().unwrap();let _=remove_one(&last);warnings.push("Verknüpfung konnte nicht registriert werden.".into());}},Ok(None)=>warnings.push("Eine vorhandene Verknüpfung wurde nicht überschrieben.".into()),Err(e)=>warnings.push(e)}}warnings
}
pub(crate) fn remove(parent:&RegKey,name:&str)->Vec<PathBuf>{let Ok(key)=parent.open_subkey_with_flags(name,KEY_READ) else{return Vec::new()};let Ok(list)=entries(&key) else{return vec![PathBuf::from("Verknüpfungsliste ungültig")]};list.into_iter().filter_map(|entry|match remove_one(&entry){Ok(true)=>None,_=>Some(entry.path)}).collect()}

#[cfg(test)] mod tests{use super::*;#[test]fn shortcut_preserves_existing_link_and_creates_real_shell_link(){let root=std::env::temp_dir().join(format!("nms-shortcut-test-{}-{}",std::process::id(),getrandom::u64().unwrap()));fs::create_dir(&root).unwrap();let target=root.join("app.exe");fs::write(&target,b"fixture").unwrap();let entry=create_one(&root,&target).unwrap().unwrap();assert!(entry.path.is_file());assert!(fs::metadata(&entry.path).unwrap().len()>32);assert!(create_one(&root,&target).unwrap().is_none());fs::remove_file(entry.path).unwrap();fs::remove_file(target).unwrap();fs::remove_dir(root).unwrap();}}
