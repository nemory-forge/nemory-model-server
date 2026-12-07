//! Prepare a signed update inside a protected directory for the elevated
//! worker. This module does not install or execute the package.
use std::{fs,io::{Read,Write,Seek,SeekFrom},path::{Path,PathBuf}};
use crate::self_install_safe_fs::{Directory,FileIdentity,file_identity,mark_delete};

pub(crate) struct StagedUpdate{
 directory:Option<Directory>,file:Option<fs::File>,identity:FileIdentity,path:PathBuf,keep:bool,
}
impl StagedUpdate{
 pub(crate) fn path(&self)->&Path{&self.path}
 pub(crate) fn locked_file(&self)->Result<fs::File,String>{
  let file=self.file.as_ref().ok_or("Updatepaket fehlt.")?;
  if file_identity(file)?!=self.identity{return Err("Updatepaket wurde ausgetauscht.".into())}
  file.try_clone().map_err(|_|"Updatepaket kann nicht sicher geöffnet werden.".into())
 }
 pub(crate) fn detach(mut self){self.keep=true;}
}
impl Drop for StagedUpdate{
 fn drop(&mut self){
  if self.keep{return}
  if self.file.is_none(){self.file=self.directory.as_ref().and_then(|d|d.open_file("update.exe").ok()).filter(|f|file_identity(f).ok()==Some(self.identity));}
  if let Some(file)=self.file.take(){let _=mark_delete(&file);drop(file)}
  if let Some(dir)=self.directory.take(){let _=dir.mark_delete();}
 }
}
/// Caller supplies a system-resolved parent that is protected against path
/// replacement, and a public key compiled into the trusted application.
pub(crate) fn stage_signed(source:&Path,parent:&Directory,parent_path:&Path,public:&str,signature:&str,version:&str)->Result<StagedUpdate,String>{
 stage_signed_reporting(source,parent,parent_path,public,signature,version, |_| {})
}
pub(crate) fn stage_signed_reporting(source:&Path,parent:&Directory,parent_path:&Path,public:&str,signature:&str,version:&str,mut report:impl FnMut(crate::self_install_progress::SetupProgress))->Result<StagedUpdate,String>{
 use crate::self_install_progress::{SetupPhase,SetupProgress};
 use std::os::windows::fs::{MetadataExt,OpenOptionsExt};
 use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT,FILE_SHARE_READ,FILE_ATTRIBUTE_REPARSE_POINT};
 if !source.is_absolute(){return Err("Updatepaket ist nicht eindeutig angegeben.".into())}
 let mut input=fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(source).map_err(|_|"Updatepaket ist nicht lesbar oder wird verändert.")?;
 let meta=input.metadata().map_err(|_|"Updatepaket ist nicht lesbar.")?;
 if !meta.is_file()||meta.file_attributes()&FILE_ATTRIBUTE_REPARSE_POINT!=0||meta.len()>8*1024*1024*1024{return Err("Updatepaket ist keine zulässige reguläre Datei.".into())}
 parent.verify_path(parent_path)?;
 let mut random=[0u8;16];getrandom::fill(&mut random).map_err(|_|"Geschützter Updateordner konnte nicht erstellt werden.")?;
 let name=format!(".nms-update-{}",random.iter().map(|b|format!("{b:02x}")).collect::<String>());
 let dir=parent.create_secure_directory(&name)?;
 let output=dir.create_file("update.exe")?;
 let identity=file_identity(&output)?;
 let mut staged=StagedUpdate{directory:Some(dir),file:Some(output),identity,path:parent_path.join(&name).join("update.exe"),keep:false};
 let mut copied=0u64;let mut buf=[0u8;65536];
 report(SetupProgress::counted(SetupPhase::CopyingUpdate,0,meta.len()));
 loop{let n=input.read(&mut buf).map_err(|_|"Updatepaket konnte nicht gelesen werden.")?;if n==0{break}
  copied=copied.checked_add(n as u64).ok_or("Updatepaket ist zu groß.")?;if copied>8*1024*1024*1024{return Err("Updatepaket ist zu groß.".into())}
  staged.file.as_mut().ok_or("Updatepaket fehlt.")?.write_all(&buf[..n]).map_err(|_|"Updatepaket konnte nicht geschützt gespeichert werden.")?;
  report(SetupProgress::counted(SetupPhase::CopyingUpdate,copied,meta.len()));
 }
 staged.file.as_mut().ok_or("Updatepaket fehlt.")?.sync_all().map_err(|_|"Updatepaket konnte nicht gespeichert werden.")?;
 drop(staged.file.take());
 let mut locked=staged.directory.as_ref().ok_or("Updateordner fehlt.")?.open_file("update.exe")?;
 if file_identity(&locked)?!=identity{return Err("Das Updatepaket wurde ausgetauscht.".into())}
 report(SetupProgress::pending(SetupPhase::VerifyingUpdate));
 crate::app_updates::verify_tauri_signature(&mut locked,public,signature,version)?;
 locked.seek(SeekFrom::Start(0)).map_err(|_|"Updatepaket ist nicht lesbar.")?;
 parent.verify_path(parent_path)?;
 staged.directory.as_ref().ok_or("Updateordner fehlt.")?.verify_path(&parent_path.join(&name))?;
 staged.file=Some(locked);Ok(staged)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn protected_stage_rejects_bad_signatures_and_holds_valid_file_locked(){
  let base=std::env::temp_dir().join(format!("nms-stage-update-{}-{}",std::process::id(),getrandom::u64().unwrap()));fs::create_dir(&base).unwrap();
  let source=base.join("source.bin");fs::write(&source,include_bytes!("../tests/fixtures/update-test.bin")).unwrap();
  let stage=base.join("stage");fs::create_dir(&stage).unwrap();let parent=Directory::open_root(&stage).unwrap();let stage=dunce::canonicalize(stage).unwrap();
  let public=include_str!("../tests/fixtures/update-test.pub");let signature=include_str!("../tests/fixtures/update-test.sig");
  assert!(stage_signed(&source,&parent,&stage,public,"invalid","0.1.1").is_err());assert_eq!(fs::read_dir(&stage).unwrap().count(),0);
  let item=stage_signed(&source,&parent,&stage,public,signature,"0.1.1").unwrap();let path=item.path().to_owned();
  assert!(fs::write(&path,b"tampered").is_err());assert_eq!(fs::read(&path).unwrap(),fs::read(&source).unwrap());drop(item);assert!(!path.exists());
  drop(parent);fs::remove_file(source).unwrap();fs::remove_dir(stage).unwrap();fs::remove_dir(base).unwrap();
 }
}

#[cfg(test)]
#[test]
#[ignore="stages and extracts a 1.6 GiB local test installer; no production installation"]
fn staged_signed_installer_is_read_from_the_same_locked_handle(){
 let base=std::env::temp_dir().join(format!("nms-signed-bundle-{}-{}",std::process::id(),getrandom::u64().unwrap()));
 fs::create_dir(&base).unwrap();let parent=Directory::open_root(&base).unwrap();let resolved=dunce::canonicalize(&base).unwrap();
 let test=Path::new(r"E:\Development\Tools\NemoryModelServer\nms-signed-update-test");
 let input=test.join("nemory-model-server_x64-setup.exe");let sig=fs::read_to_string(test.join("nemory-model-server_x64-setup.exe.sig")).unwrap();let key=include_str!("../tests/fixtures/update-test.pub");
 assert!(stage_signed(&input,&parent,&resolved,key,"invalid","0.1.0").is_err());assert_eq!(fs::read_dir(&base).unwrap().count(),0);
 let staged=stage_signed(&input,&parent,&resolved,key,&sig,"0.1.0").unwrap();
 let mut package=crate::self_install_embedded::LockedBundle::from_locked_file(staged.locked_file().unwrap()).unwrap();
 let target=base.join("install");let transaction=package.transaction(&target).unwrap();assert!(target.join("app.exe").is_file());assert!(target.join("uninstall.exe").is_file());
 transaction.rollback().unwrap();assert!(!target.exists());drop(package);drop(staged);assert_eq!(fs::read_dir(&base).unwrap().count(),0);drop(parent);fs::remove_dir(base).unwrap();
}
