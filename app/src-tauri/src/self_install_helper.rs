//! Experimental staging of an uninstall helper into a protected directory.
use sha2::{Digest,Sha256};
use std::{fs,io::{Read,Write},path::{Path,PathBuf}};
use crate::self_install_safe_fs::{Directory,FileIdentity,file_identity,mark_delete};

pub(crate) struct StagedHelper { directory:Option<Directory>, file:Option<fs::File>, identity:Option<FileIdentity>, path:PathBuf, keep:bool }
impl StagedHelper {
 pub(crate) fn path(&self)->&Path{&self.path}
 /// Call only after the protected helper has successfully started.
 pub(crate) fn detach(mut self){self.keep=true}
}
impl Drop for StagedHelper {
 fn drop(&mut self){
  if self.keep{return}
  if self.file.is_none()&&self.identity.is_some(){self.file=self.directory.as_ref().and_then(|d|d.open_file("uninstall-helper.exe").ok()).filter(|f|file_identity(f).ok()==self.identity);}
  if let Some(file)=self.file.take(){let _=mark_delete(&file);drop(file)}
  if let Some(directory)=self.directory.take(){let _=directory.mark_delete();}
 }
}

/// `protected_parent` must be a verified directory whose parent cannot be
/// renamed or modified by less privileged users. The caller is responsible for
/// validating the source installation and expected digest before invoking this.
pub(crate) fn stage(source:&Directory, protected_parent:&Directory, parent_path:&Path, expected:&[u8;32])->Result<StagedHelper,String>{
 let mut random=[0u8;16];getrandom::fill(&mut random).map_err(|_|"Temporärer Helfer konnte nicht erzeugt werden.")?;
 let suffix=random.iter().map(|b|format!("{b:02x}")).collect::<String>();let name=format!(".nms-uninstall-{suffix}");
 let directory=protected_parent.create_secure_directory(&name)?;
 let path=parent_path.join(&name).join("uninstall-helper.exe");
 let mut staged=StagedHelper{directory:Some(directory),file:None,identity:None,path,keep:false};
 let mut input=source.read_file("uninstall.exe").map_err(|_|"Deinstallationsdatei fehlt.")?;
 let output=staged.directory.as_ref().ok_or("Temporärer Ordner fehlt.")?.create_file("uninstall-helper.exe")?;
 let identity:FileIdentity=file_identity(&output)?;staged.identity=Some(identity);staged.file=Some(output);
 let mut hash=Sha256::new();let mut buffer=[0u8;64*1024];
 loop {let n=input.read(&mut buffer).map_err(|_|"Deinstallationsdatei ist nicht lesbar.")?;if n==0{break}hash.update(&buffer[..n]);staged.file.as_mut().ok_or("Temporäre Datei fehlt.")?.write_all(&buffer[..n]).map_err(|_|"Deinstallationshelfer konnte nicht kopiert werden.")?;}
 if hash.finalize().as_slice()!=expected{return Err("Deinstallationsdatei wurde geändert; der Helfer wird nicht gestartet.".into())}
 staged.file.as_mut().ok_or("Temporäre Datei fehlt.")?.sync_all().map_err(|_|"Deinstallationshelfer konnte nicht gespeichert werden.")?;
 drop(staged.file.take());
 let reopened=staged.directory.as_ref().ok_or("Temporärer Ordner fehlt.")?.open_file("uninstall-helper.exe")?;
 if file_identity(&reopened)?!=identity{return Err("Deinstallationshelfer wurde ausgetauscht.".into())}
 staged.file=Some(reopened);
 protected_parent.verify_path(parent_path)?;
 staged.directory.as_ref().ok_or("Temporärer Ordner fehlt.")?.verify_path(&parent_path.join(&name))?;
 Ok(staged)
}

#[cfg(test)] mod tests {
 use super::*;
 #[test] #[ignore="launched only as an isolated uninstall-helper child"]
 fn uninstall_helper_fixture(){
  use winreg::{enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS},RegKey};
  let Some(key)=std::env::var_os("NMS_TEST_UNINSTALL_KEY") else{return};let target=std::env::var_os("NMS_TEST_UNINSTALL_TARGET").unwrap();
  let parent=RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(key,KEY_ALL_ACCESS).unwrap();
  let retained=crate::self_install_lifecycle::uninstall_and_unregister(Path::new(&target),&parent,"Owned").unwrap();assert_eq!(retained,[PathBuf::from(".")]);drop(parent);
  crate::self_install_cleanup::schedule_self_cleanup(&std::env::current_exe().unwrap()).unwrap();
 }
 #[test] fn isolated_install_and_uninstall_via_protected_helper(){
  use std::{process::Stdio,time::Duration};use winreg::{enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS,REG_CREATED_NEW_KEY},RegKey};
  let suffix=format!("{}-{}",std::process::id(),getrandom::u64().unwrap());let root=std::env::temp_dir().join(format!("nms-helper-lifecycle-{suffix}"));fs::create_dir(&root).unwrap();
  let payload=root.join("payload");let temp=root.join("temp");fs::create_dir(&payload).unwrap();fs::create_dir(&temp).unwrap();fs::write(payload.join("app.exe"),b"fixture-app").unwrap();fs::copy(std::env::current_exe().unwrap(),payload.join("uninstall.exe")).unwrap();
  let bundle=root.join("bundle.nmspkg");let status=crate::background_command("python").current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer")).arg("-c").arg("import sys;from pathlib import Path;from self_package import build_bundle;build_bundle(Path(sys.argv[1]),Path(sys.argv[2]))").arg(&payload).arg(&bundle).status().unwrap();assert!(status.success());
  let registry=RegKey::predef(HKEY_CURRENT_USER);let key=format!("Software\\NemoryHelperLifecycle-{suffix}");let (parent,disposition)=registry.create_subkey_with_flags(&key,KEY_ALL_ACCESS).unwrap();assert_eq!(disposition,REG_CREATED_NEW_KEY);
  let target=root.join("Program folder");crate::self_install_lifecycle::install_and_register(&bundle,&target,&parent,"Owned","0.1.0").unwrap();
  fs::write(target.join("keep.txt"),b"user data").unwrap();let model=root.join("model.gguf");fs::write(&model,b"keep model").unwrap();
  let expected:[u8;32]=Sha256::digest(fs::read(target.join("uninstall.exe")).unwrap()).into();let source=Directory::open_root(&target).unwrap();let parent_dir=Directory::open_root(&temp).unwrap();let temp=dunce::canonicalize(temp).unwrap();let item=stage(&source,&parent_dir,&temp,&expected).unwrap();let helper=item.path().to_path_buf();let helper_dir=helper.parent().unwrap().to_path_buf();
  let mut child=crate::background_command(&helper.to_string_lossy()).args(["--ignored","--exact","self_install_helper::tests::uninstall_helper_fixture"]).env("NMS_TEST_UNINSTALL_KEY",&key).env("NMS_TEST_UNINSTALL_TARGET",&target).env("NMS_CLEAN_TRACE",root.join("trace.txt")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();item.detach();drop(source);
  assert!(child.wait().unwrap().success());for _ in 0..200{if !helper_dir.exists(){break}std::thread::sleep(Duration::from_millis(100))}assert!(!helper_dir.exists(),"{}",fs::read_to_string(root.join("trace.txt")).unwrap_or_default());
  assert!(parent.open_subkey("Owned").is_err());assert!(!target.join("app.exe").exists());assert!(!target.join("uninstall.exe").exists());assert_eq!(fs::read(target.join("keep.txt")).unwrap(),b"user data");assert_eq!(fs::read(&model).unwrap(),b"keep model");
  drop(parent_dir);drop(parent);registry.delete_subkey(key).unwrap();fs::remove_file(target.join("keep.txt")).unwrap();fs::remove_dir(target).unwrap();fs::remove_file(model).unwrap();fs::remove_file(bundle).unwrap();fs::remove_file(payload.join("app.exe")).unwrap();fs::remove_file(payload.join("uninstall.exe")).unwrap();fs::remove_dir(payload).unwrap();fs::remove_dir(temp).unwrap();if root.join("trace.txt").exists(){fs::remove_file(root.join("trace.txt")).unwrap()}fs::remove_dir(root).unwrap();
 } #[test] fn staged_helper_runs_and_cleans_itself_after_exit(){
  use std::{process::Stdio,time::Duration};
  let root=std::env::temp_dir().join(format!("nms-uninstall-helper-flow-{}-{}",std::process::id(),getrandom::u64().unwrap()));fs::create_dir(&root).unwrap();
  let source=root.join("source");let temp=root.join("temp");fs::create_dir(&source).unwrap();fs::create_dir(&temp).unwrap();let original=source.join("uninstall.exe");fs::copy(std::env::current_exe().unwrap(),&original).unwrap();fs::write(source.join("keep.txt"),b"user data").unwrap();
  let bytes=fs::read(&original).unwrap();let expected:[u8;32]=Sha256::digest(&bytes).into();let source_dir=Directory::open_root(&source).unwrap();let parent=Directory::open_root(&temp).unwrap();let temp=dunce::canonicalize(temp).unwrap();
  let item=stage(&source_dir,&parent,&temp,&expected).unwrap();let executable=item.path().to_path_buf();let directory=executable.parent().unwrap().to_path_buf();
  let mut child=crate::background_command(&executable.to_string_lossy()).args(["--ignored","--exact","self_install_cleanup::tests::cleanup_fixture_child"]).env("NMS_SELF_CLEANUP_FIXTURE","1").env("NMS_CLEAN_TRACE",root.join("trace.txt")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
  item.detach();assert!(child.wait().unwrap().success());for _ in 0..150{if !directory.exists(){break}std::thread::sleep(Duration::from_millis(100))}assert!(!directory.exists(),"{}",fs::read_to_string(root.join("trace.txt")).unwrap_or_default());
  assert_eq!(fs::read(source.join("keep.txt")).unwrap(),b"user data");assert!(original.is_file());drop(parent);drop(source_dir);fs::remove_file(original).unwrap();fs::remove_file(source.join("keep.txt")).unwrap();fs::remove_dir(source).unwrap();fs::remove_dir(temp).unwrap();if root.join("trace.txt").exists(){fs::remove_file(root.join("trace.txt")).unwrap()}fs::remove_dir(root).unwrap();
 } #[test] fn leaves_a_replaced_helper_file_untouched(){
  let root=std::env::temp_dir().join(format!("nms-uninstall-replace-{}-{}",std::process::id(),getrandom::u64().unwrap()));fs::create_dir(&root).unwrap();let source=root.join("source");let temp=root.join("temp");fs::create_dir(&source).unwrap();fs::create_dir(&temp).unwrap();
  fs::write(source.join("uninstall.exe"),b"fixture").unwrap();let source_dir=Directory::open_root(&source).unwrap();let parent=Directory::open_root(&temp).unwrap();let temp=dunce::canonicalize(temp).unwrap();let expected:[u8;32]=Sha256::digest(b"fixture").into();
  let mut item=stage(&source_dir,&parent,&temp,&expected).unwrap();let file=item.path().to_path_buf();let directory=file.parent().unwrap().to_path_buf();drop(item.file.take());fs::remove_file(&file).unwrap();fs::write(&file,b"foreign").unwrap();drop(item);
  assert_eq!(fs::read(&file).unwrap(),b"foreign");fs::remove_file(file).unwrap();fs::remove_dir(directory).unwrap();drop(parent);drop(source_dir);fs::remove_file(source.join("uninstall.exe")).unwrap();fs::remove_dir(source).unwrap();fs::remove_dir(temp).unwrap();fs::remove_dir(root).unwrap();
 } #[test] fn verifies_and_removes_only_the_owned_helper(){
  let root=std::env::temp_dir().join(format!("nms-uninstall-stage-{}-{}",std::process::id(),getrandom::u64().unwrap()));fs::create_dir(&root).unwrap();let source=root.join("source");let temp=root.join("temp");fs::create_dir(&source).unwrap();fs::create_dir(&temp).unwrap();
  fs::write(source.join("uninstall.exe"),b"fixture").unwrap();let source_dir=Directory::open_root(&source).unwrap();let parent=Directory::open_root(&temp).unwrap();let temp=dunce::canonicalize(temp).unwrap();let expected:[u8;32]=Sha256::digest(b"fixture").into();
  let item=stage(&source_dir,&parent,&temp,&expected).unwrap();let file=item.path().to_path_buf();let directory=file.parent().unwrap().to_path_buf();assert_eq!(fs::read(&file).unwrap(),b"fixture");assert!(fs::write(&file,b"tampered").is_err());drop(item);assert!(!directory.exists());
  assert!(stage(&source_dir,&parent,&temp,&[0;32]).is_err());assert_eq!(fs::read_dir(&temp).unwrap().count(),0);
  drop(parent);drop(source_dir);fs::remove_file(source.join("uninstall.exe")).unwrap();fs::remove_dir(source).unwrap();fs::remove_dir(temp).unwrap();fs::remove_dir(root).unwrap();
 }
}
