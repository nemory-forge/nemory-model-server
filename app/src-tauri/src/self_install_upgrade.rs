//! Experimental update swap. Not wired into the installer.
//! Only isolated tests may use this until restart recovery and trusted
//! elevation/registration are implemented.
use std::{collections::HashSet,path::{Path,PathBuf}};
use crate::self_install::{PayloadFile,verify_installed_payload};
use crate::self_install_safe_fs::{Directory,move_open_file};

#[cfg(test)]
fn remove_update_fixture(path:&Path){
 let resolved=dunce::canonicalize(path).unwrap();let intended=dunce::canonicalize(std::env::temp_dir()).unwrap();
 assert_eq!(resolved.parent(),Some(intended.as_path()));assert!(resolved.file_name().unwrap().to_string_lossy().starts_with("nms-"));
 std::fs::remove_dir_all(resolved).unwrap();
}
#[derive(Clone,Copy)]enum Root{Active,Staged,Backup}
struct Move{from:Root,to:Root,path:PathBuf}
pub(crate) struct UpdateSwap<'a>{active:&'a Directory,staged:&'a Directory,backup:&'a Directory,journal:Vec<Move>}
fn parents(root:&Directory,path:&Path,create:bool)->Result<Vec<Directory>,String>{
 let mut dirs=Vec::new();
 for component in path.parent().ok_or("Ungültiger Pfad.")?.components(){
  let name=component.as_os_str().to_str().ok_or("Ungültiger Pfad.")?;
  let parent=dirs.last().unwrap_or(root);
  let dir=match parent.open_directory(name){Ok(dir)=>dir,Err(e) if create=>parent.create_directory(name).map_err(|_|e)?,Err(e)=>return Err(e)};
  dirs.push(dir);
 }
 Ok(dirs)
}
pub(crate) fn move_between(from:&Directory,to:&Directory,path:&Path,create:bool)->Result<(),String>{
 let source=parents(from,path,false)?;let destination=parents(to,path,create)?;
 let name=path.file_name().and_then(|v|v.to_str()).ok_or("Ungültiger Dateiname.")?;
 let file=source.last().unwrap_or(from).open_file(name)?;
 move_open_file(&file,destination.last().unwrap_or(to),name)
}
impl<'a> UpdateSwap<'a>{
 fn root(&self,root:Root)->&Directory{match root{Root::Active=>self.active,Root::Staged=>self.staged,Root::Backup=>self.backup}}
 fn step(&mut self,from:Root,to:Root,path:&Path)->Result<(),String>{
  move_between(self.root(from),self.root(to),path,true)?;
  self.journal.push(Move{from,to,path:path.into()});Ok(())
 }
 pub(crate) fn rollback(&mut self)->Result<(),String>{
  while let Some(step)=self.journal.pop(){
   if let Err(e)=move_between(self.root(step.to),self.root(step.from),&step.path,false){
    self.journal.push(step);return Err(format!("Rücknahme nicht vollständig: {e}"))
   }
  }Ok(())
 }
 pub(crate) fn commit(mut self){self.journal.clear();}
}
impl Drop for UpdateSwap<'_>{fn drop(&mut self){let _=self.rollback();}}
pub(crate) fn apply<'a>(active:&'a Directory,staged:&'a Directory,backup:&'a Directory,old:&[PayloadFile],new:&[PayloadFile],fail_after:Option<usize>)->Result<UpdateSwap<'a>,String>{
 verify_installed_payload(active,old)?;verify_installed_payload(staged,new)?;
 let normalize=|p:&Path|p.to_string_lossy().replace('/',"\\").to_lowercase();
 let oldset:HashSet<_>=old.iter().map(|f|normalize(&f.relative)).collect();
 let newset:HashSet<_>=new.iter().map(|f|normalize(&f.relative)).collect();
 if oldset.len()!=old.len()||newset.len()!=new.len(){return Err("Doppelte Dateinamen im Update sind nicht zulässig.".into())}
 let previous_marker=old.iter().find(|f|normalize(&f.relative)=="nms-installed.marker").ok_or("Installationskennung fehlt.")?;
 let next_marker=new.iter().find(|f|normalize(&f.relative)=="nms-installed.marker").ok_or("Installationskennung fehlt im Update.")?;
 if previous_marker.sha256!=next_marker.sha256{return Err("Das Update würde die Installationskennung verändern.".into())}
 let mut txn=UpdateSwap{active,staged,backup,journal:Vec::new()};let mut moved=0;
 for (from,to,files) in [(Root::Active,Root::Backup,old),(Root::Staged,Root::Active,new)]{
  for item in files{
   if normalize(&item.relative)=="nms-installed.marker"{continue}
   let result=(||{txn.step(from,to,&item.relative)?;moved+=1;if fail_after==Some(moved){return Err("Simulierter Updatefehler.".into())}Ok(())})();
   if let Err(error)=result{return match txn.rollback(){Ok(())=>Err(error),Err(rollback)=>Err(format!("{error} {rollback}"))}}
  }
 }
 Ok(txn)
}
#[cfg(test)]mod tests{
 use super::*;use sha2::{Digest,Sha256};
 fn file(p:&str,data:&[u8])->PayloadFile{PayloadFile{relative:p.into(),sha256:Sha256::digest(data).into()}}
 #[test]fn test_rollback_and_commit_keep_marker_and_user_data(){
  for failure in [Some(1),Some(4),None]{
   let base=std::env::temp_dir().join(format!("nms-upgrade-{}-{}",std::process::id(),getrandom::u64().unwrap()));
   for child in ["active","staged","backup"]{std::fs::create_dir_all(base.join(child).join("bin")).unwrap()}
   let active=base.join("active");let staged=base.join("staged");
   for (path,content) in [("app.exe",b"old".as_slice()),("bin/runtime.dll",b"old-runtime"),("legacy.dll",b"legacy"),("nms-installed.marker",b"marker")]{std::fs::write(active.join(path),content).unwrap()}
   for (path,content) in [("app.exe",b"new".as_slice()),("bin/runtime.dll",b"new-runtime"),("new.dll",b"added"),("nms-installed.marker",b"marker")]{std::fs::write(staged.join(path),content).unwrap()}
   std::fs::write(active.join("foreign.txt"),b"keep").unwrap();
   let old=[file("app.exe",b"old"),file("bin/runtime.dll",b"old-runtime"),file("legacy.dll",b"legacy"),file("nms-installed.marker",b"marker")];
   let new=[file("app.exe",b"new"),file("bin/runtime.dll",b"new-runtime"),file("new.dll",b"added"),file("nms-installed.marker",b"marker")];
   let a=Directory::open_root(&active).unwrap();let s=Directory::open_root(&staged).unwrap();let b=Directory::open_root(&base.join("backup")).unwrap();
   let marker=crate::self_install_safe_fs::file_identity(&a.open_file("nms-installed.marker").unwrap()).unwrap();
   std::fs::write(staged.join("nms-installed.marker"),b"other").unwrap();
   let changed_marker=[file("app.exe",b"new"),file("bin/runtime.dll",b"new-runtime"),file("new.dll",b"added"),file("nms-installed.marker",b"other")];
   {let rejected=apply(&a,&s,&b,&old,&changed_marker,None);assert!(rejected.is_err());}
   assert_eq!(std::fs::read(active.join("app.exe")).unwrap(),b"old");std::fs::write(staged.join("nms-installed.marker"),b"marker").unwrap();
   {let result=apply(&a,&s,&b,&old,&new,failure);
   match result{Err(_) if failure.is_some()=>assert_eq!(std::fs::read(active.join("app.exe")).unwrap(),b"old"),Ok(txn) if failure.is_none()=>{txn.commit();assert_eq!(std::fs::read(active.join("app.exe")).unwrap(),b"new")},_=>panic!("unexpected update result")};}
   assert_eq!(active.join("legacy.dll").exists(),failure.is_some());assert_eq!(active.join("new.dll").exists(),failure.is_none());
   assert_eq!(std::fs::read(active.join("foreign.txt")).unwrap(),b"keep");assert_eq!(marker,crate::self_install_safe_fs::file_identity(&a.open_file("nms-installed.marker").unwrap()).unwrap());
   drop(a);drop(s);drop(b);remove_update_fixture(&base);
  }
 }
}

#[cfg(test)]
#[tokio::test]
#[ignore="creates and signs only isolated local updater fixtures using the test key"]
async fn signed_update_gate_swaps_only_valid_local_fixture(){
 use sha2::{Digest,Sha256};use std::path::Path;use crate::self_install::{PayloadFile,verify_installed_payload};
 let base=std::env::temp_dir().join(format!("nms-signed-upgrade-{}-{}",std::process::id(),getrandom::u64().unwrap()));
 std::fs::create_dir(&base).unwrap();
 let old=base.join("old-payload");let new=base.join("new-payload");std::fs::create_dir(&old).unwrap();std::fs::create_dir(&new).unwrap();
 for (dir,data) in [(&old,b"old application".as_slice()),(&new,b"new application".as_slice())]{
  std::fs::write(dir.join("app.exe"),data).unwrap();std::fs::write(dir.join("uninstall.exe"),b"uninstaller").unwrap();std::fs::write(dir.join("nms-installed.marker"),b"stable marker").unwrap();
  let gateway=dir.join("runtime-payload/runtime");std::fs::create_dir_all(&gateway).unwrap();
  std::fs::write(gateway.join("node.exe"),b"bundled gateway runtime").unwrap();
 }
 let bundled=old.join("runtime-payload/bin");std::fs::create_dir_all(&bundled).unwrap();
 std::fs::write(bundled.join("llama-server.exe"),b"bundled runtime").unwrap();
 let server=base.join("server-data");std::fs::create_dir_all(server.join("bin")).unwrap();
 let active_runtime=server.join("bin/llama-server.exe");std::fs::write(&active_runtime,b"installed runtime").unwrap();
 let profile=server.join("user-profile.ini");let model=base.join("user-model.gguf");std::fs::write(&profile,b"profile").unwrap();std::fs::write(&model,b"model").unwrap();
 let stub=base.join("stub.exe");let mut bytes=vec![0;128];bytes[..2].copy_from_slice(b"MZ");std::fs::write(&stub,bytes).unwrap();
 let oldpkg=base.join("old.pkg");let newpkg=base.join("new.pkg");let oldexe=base.join("old.exe");let newexe=base.join("new.exe");
 for (payload,pkg,exe) in [(&old,&oldpkg,&oldexe),(&new,&newpkg,&newexe)]{
  let ok=crate::background_command("python").current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer"))
   .arg("-c").arg("import sys;from pathlib import Path;from self_package import build_bundle,join_stub_and_bundle;build_bundle(Path(sys.argv[1]),Path(sys.argv[2]));join_stub_and_bundle(Path(sys.argv[3]),Path(sys.argv[2]),Path(sys.argv[4]))")
   .arg(payload).arg(pkg).arg(&stub).arg(exe).status().unwrap();assert!(ok.success());
 }
 let node=r"E:\Development\Tools\NemoryModelServer\node-v24.22.3\node-v24.22.3-win-x64\node.exe";
 let cli=r"E:\Development\Tools\NemoryModelServer\tauri-cli\node_modules\@tauri-apps\cli\tauri.js";
 let key=r"E:\Development\Tools\NemoryModelServer\nms-update-signature-test\test.key";
 let signed=crate::background_command(node).arg(cli).args(["signer","sign","--private-key-path",key,"--password","test-only","--app-version","0.1.1"]).arg(&newexe).output().unwrap();assert!(signed.status.success());
 let sig=std::fs::read_to_string(base.join("new.exe.sig")).unwrap();let key=include_str!("../tests/fixtures/update-test.pub");
 let installed=base.join("installed");let oldfiles=crate::self_install_embedded::install_embedded(&oldexe,&installed).unwrap();
 let install_dir=Directory::open_root(&installed).unwrap();verify_installed_payload(&install_dir,&oldfiles).unwrap();
 use winreg::{RegKey,enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS}};
 let registry=RegKey::predef(HKEY_CURRENT_USER);let regname=format!("Software\\NmsSignedUpgrade-{}-{}",std::process::id(),getrandom::u64().unwrap());let(parent,_)=registry.create_subkey_with_flags(&regname,KEY_ALL_ACCESS).unwrap();
 crate::self_install_registry::register(&parent,"Owned",&installed,"0.1.0",install_dir.identity().unwrap(),&oldfiles).unwrap();
 use std::io::{Read,Write};use std::net::TcpListener;
 let client=reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
 let payload=std::fs::read(&newexe).unwrap();let mut valid_file=None;
 for valid in [false,true]{
  let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();let content=payload.clone();
  let server=std::thread::spawn(move||{let(mut socket,_)=listener.accept().unwrap();let mut buf=[0;1024];let _=socket.read(&mut buf);write!(socket,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",content.len()).unwrap();socket.write_all(&content).unwrap()});
  let destination=base.join(if valid{"download.exe"}else{"invalid-download.exe"});
  let output=std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&destination).unwrap();
  let result=crate::app_updates::download_verified_into(&client,&format!("http://{addr}/test"),output,key,if valid{&sig}else{"invalid"},"0.1.1",|_|{}).await;
  assert_eq!(result.is_ok(),valid);drop(result);server.join().unwrap();
  assert_eq!(std::fs::read(installed.join("app.exe")).unwrap(),b"old application");
  if valid{valid_file=Some(destination)}
 }
 let stage=base.join("stage");let mut package=crate::self_install_embedded::LockedBundle::open(&valid_file.unwrap()).unwrap();let newfiles=package.transaction(&stage).unwrap().commit();
 let staging=Directory::open_root(&stage).unwrap();std::fs::create_dir(base.join("backup")).unwrap();let backup=Directory::open_root(&base.join("backup")).unwrap();
 crate::self_install_registry::update_registry_recovery::begin(&parent,"Owned",&installed).unwrap();
 let swap=apply(&install_dir,&staging,&backup,&oldfiles,&newfiles,None).unwrap();
 crate::self_install_registry::update_registry_recovery::install_metadata(&parent,"Owned",&installed,&newfiles,"0.1.1").unwrap();
 crate::self_install_registry::update_registry_recovery::finish(&parent,"Owned",&installed).unwrap();swap.commit();
 let entry=parent.open_subkey("Owned").unwrap();assert_eq!(entry.get_value::<String,_>("DisplayVersion").unwrap(),"0.1.1");drop(entry);
 verify_installed_payload(&install_dir,&crate::self_install_registry::registered_files(&parent,"Owned").unwrap()).unwrap();
 assert_eq!(std::fs::read(installed.join("app.exe")).unwrap(),b"new application");
 assert!(!installed.join("runtime-payload/bin/llama-server.exe").exists());
 assert_eq!(std::fs::read(&active_runtime).unwrap(),b"installed runtime");
 assert_eq!(std::fs::read(&profile).unwrap(),b"profile");assert_eq!(std::fs::read(&model).unwrap(),b"model");
 let marker=PayloadFile{relative:"nms-installed.marker".into(),sha256:Sha256::digest(b"stable marker").into()};verify_installed_payload(&install_dir,&[marker]).unwrap();
 drop(package);drop(install_dir);drop(staging);drop(backup);
 let retained=crate::self_install_lifecycle::uninstall_and_unregister(&installed,&parent,"Owned").unwrap();
 assert!(retained.is_empty(),"Unexpected remnants: {retained:?}");
 assert!(!installed.exists());
 drop(parent);registry.delete_subkey(regname).unwrap();remove_update_fixture(&base);
}

#[cfg(test)]
#[tokio::test]
#[ignore = "requires two local release installers and a signature made with the isolated test key"]
async fn signed_release_packages_install_upgrade_and_uninstall_in_isolation() {
    use std::{fs, io::{Read, Write}, net::TcpListener};
    use winreg::{RegKey, enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_CREATED_NEW_KEY}};
    use crate::{self_install::verify_installed_payload, self_install_embedded::LockedBundle,
        self_install_lifecycle::{install_embedded_and_register, uninstall_and_unregister},
        self_install_registry::{registered_files, update_registry_recovery}};

    let old = std::env::var_os("NMS_TEST_RELEASE_OLD").expect("old installer");
    let new = std::path::PathBuf::from(std::env::var_os("NMS_TEST_RELEASE_NEW").expect("new installer"));
    let signature = fs::read_to_string(std::env::var_os("NMS_TEST_RELEASE_SIGNATURE").expect("test signature")).unwrap();
    let old_version = std::env::var("NMS_TEST_RELEASE_OLD_VERSION").unwrap();
    let new_version = std::env::var("NMS_TEST_RELEASE_NEW_VERSION").unwrap();
    let test_key = std::env::var_os("NMS_TEST_RELEASE_PUBLIC_KEY")
        .map(|path| fs::read_to_string(path).expect("isolated public key"))
        .unwrap_or_else(|| include_str!("../tests/fixtures/update-test.pub").to_owned());
    let name = format!("nms-release-lifecycle-{}-{}", std::process::id(), getrandom::u64().unwrap());
    let base = std::env::temp_dir().join(&name);
    fs::create_dir(&base).unwrap();
    let target = base.join("installed");
    let registry = RegKey::predef(HKEY_CURRENT_USER);
    let branch = format!("Software\\{name}");
    let (parent, disposition) = registry.create_subkey_with_flags(&branch, KEY_ALL_ACCESS).unwrap();
    assert_eq!(disposition, REG_CREATED_NEW_KEY);

    let fresh = base.join("fresh");
    let fresh_files = install_embedded_and_register(&new, &fresh, &parent, "Fresh", &new_version).unwrap();
    {
        let installed = Directory::open_root(&fresh).unwrap();
        verify_installed_payload(&installed, &fresh_files).unwrap();
    }
    assert_eq!(parent.open_subkey("Fresh").unwrap().get_value::<String, _>("DisplayVersion").unwrap(), new_version);
    assert!(uninstall_and_unregister(&fresh, &parent, "Fresh").unwrap().is_empty());
    assert!(!fresh.exists());

    let entry = "Owned";
    let old_files = install_embedded_and_register(std::path::Path::new(&old), &target, &parent, entry, &old_version).unwrap();
    let active = Directory::open_root(&target).unwrap();
    verify_installed_payload(&active, &old_files).unwrap();
    let profile = base.join("profile.ini");
    let model = base.join("model.gguf");
    fs::write(&profile, b"keep profile").unwrap();
    fs::write(&model, b"keep model").unwrap();
    assert!(crate::app_updates::verify_tauri_signature(fs::File::open(&new).unwrap(), &test_key, "invalid", &new_version).is_err());
    assert!(crate::app_updates::verify_tauri_signature(fs::File::open(&new).unwrap(), &test_key, &signature, &old_version).is_err());
    verify_installed_payload(&active, &old_files).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        let _ = socket.read(&mut request).unwrap();
        let mut source = fs::File::open(new).unwrap();
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            source.metadata().unwrap().len()).unwrap();
        std::io::copy(&mut source, &mut socket).unwrap();
    });
    let downloaded = base.join("download.exe");
    let output = fs::OpenOptions::new().read(true).write(true).create_new(true).open(&downloaded).unwrap();
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let verified = crate::app_updates::download_verified_into(&client, &format!("http://{addr}/test"), output,
        &test_key, &signature, &new_version, |_| {}).await.unwrap();
    drop(verified);
    server.join().unwrap();

    let stage = base.join("stage");
    let backup_path = base.join("backup");
    fs::create_dir(&backup_path).unwrap();
    let mut bundle = LockedBundle::open(&downloaded).unwrap();
    let new_files = bundle.transaction(&stage).unwrap().commit();
    assert_ne!(old_files.iter().find(|f| f.relative == std::path::Path::new("app.exe")).unwrap().sha256,
        new_files.iter().find(|f| f.relative == std::path::Path::new("app.exe")).unwrap().sha256);
    let staging = Directory::open_root(&stage).unwrap();
    let backup = Directory::open_root(&backup_path).unwrap();
    update_registry_recovery::begin(&parent, entry, &target).unwrap();
    let swap = apply(&active, &staging, &backup, &old_files, &new_files, None).unwrap();
    update_registry_recovery::install_metadata(&parent, entry, &target, &new_files, &new_version).unwrap();
    update_registry_recovery::finish(&parent, entry, &target).unwrap();
    swap.commit();
    assert_eq!(parent.open_subkey(entry).unwrap().get_value::<String, _>("DisplayVersion").unwrap(), new_version);
    verify_installed_payload(&active, &registered_files(&parent, entry).unwrap()).unwrap();
    drop((bundle, active, staging, backup));

    assert!(uninstall_and_unregister(&target, &parent, entry).unwrap().is_empty());
    assert!(!target.exists());
    assert_eq!(fs::read(profile).unwrap(), b"keep profile");
    assert_eq!(fs::read(model).unwrap(), b"keep model");
    drop(parent);
    registry.delete_subkey(branch).unwrap();
    remove_update_fixture(&base);
}

#[cfg(test)]
#[test]
fn upgrade_refuses_to_overwrite_a_foreign_file_and_rolls_back(){
 use sha2::{Digest,Sha256};
 let base=std::env::temp_dir().join(format!("nms-upgrade-conflict-{}-{}",std::process::id(),getrandom::u64().unwrap()));
 for dir in ["active","staged","backup"]{std::fs::create_dir_all(base.join(dir)).unwrap()}
 for (dir,app) in [("active",b"old".as_slice()),("staged",b"new".as_slice())]{std::fs::write(base.join(dir).join("app.exe"),app).unwrap();std::fs::write(base.join(dir).join("nms-installed.marker"),b"marker").unwrap();}
 std::fs::write(base.join("active/foreign.txt"),b"keep").unwrap();std::fs::write(base.join("staged/foreign.txt"),b"new-owned").unwrap();
 let file=|name:&str,bytes:&[u8]|PayloadFile{relative:name.into(),sha256:Sha256::digest(bytes).into()};
 let old=[file("app.exe",b"old"),file("nms-installed.marker",b"marker")];let new=[file("app.exe",b"new"),file("foreign.txt",b"new-owned"),file("nms-installed.marker",b"marker")];
 let a=Directory::open_root(&base.join("active")).unwrap();let s=Directory::open_root(&base.join("staged")).unwrap();let b=Directory::open_root(&base.join("backup")).unwrap();
 {let result=apply(&a,&s,&b,&old,&new,None);assert!(result.is_err());}
 assert_eq!(std::fs::read(base.join("active/foreign.txt")).unwrap(),b"keep");assert_eq!(std::fs::read(base.join("active/app.exe")).unwrap(),b"old");assert_eq!(std::fs::read(base.join("staged/app.exe")).unwrap(),b"new");
 drop(a);drop(s);drop(b);remove_update_fixture(&base);
}

// Test-only recovery prototype: the complete move plan is flushed before
// any rename. A recovery pass identifies files by OS identity, not path
// alone; it will never overwrite an unexpected object.
pub(crate) mod recovery {
 use super::*;
 use std::io::{Read,Write};
 use crate::self_install_safe_fs::{file_identity,FileIdentity};
 #[derive(serde::Serialize,serde::Deserialize,Clone,Copy)] pub(crate) enum Side{Active,Staged,Backup}
 #[derive(serde::Serialize,serde::Deserialize)] pub(crate) struct Step{pub(crate) from:Side,pub(crate) to:Side,pub(crate) path:PathBuf,id:FileIdentity}
 #[derive(serde::Serialize,serde::Deserialize)] pub(crate) struct Plan{schema:u8,active:FileIdentity,staged:FileIdentity,backup:FileIdentity,pub(crate) steps:Vec<Step>}
 pub(crate) fn root<'a>(which:Side,active:&'a Directory,staged:&'a Directory,backup:&'a Directory)->&'a Directory{match which{Side::Active=>active,Side::Staged=>staged,Side::Backup=>backup}}
 fn identity(root:&Directory,path:&Path)->Option<FileIdentity>{let dirs=parents(root,path,false).ok()?;let name=path.file_name()?.to_str()?;let file=dirs.last().unwrap_or(root).open_file(name).ok()?;file_identity(&file).ok()}
 pub(crate) fn prepare(active:&Directory,staged:&Directory,backup:&Directory,old:&[PayloadFile],new:&[PayloadFile])->Result<Plan,String>{
  verify_installed_payload(active,old)?;verify_installed_payload(staged,new)?;
  let norm=|p:&Path|p.to_string_lossy().replace('/',"\\").to_lowercase();
  let x=old.iter().find(|f|norm(&f.relative)=="nms-installed.marker").ok_or("Marker fehlt")?;
  let y=new.iter().find(|f|norm(&f.relative)=="nms-installed.marker").ok_or("Marker fehlt")?;
  if x.sha256!=y.sha256{return Err("Marker geändert".into())}
  let mut steps=Vec::new();
  for(from,to,files,dir) in [(Side::Active,Side::Backup,old,active),(Side::Staged,Side::Active,new,staged)]{
   for item in files{if norm(&item.relative)=="nms-installed.marker"{continue}
    if !crate::self_install::relative_file(&item.relative){return Err("Ungültiger Pfad".into())}
    let id=identity(dir,&item.relative).ok_or("Dateikennung fehlt")?;
    steps.push(Step{from,to,path:item.relative.clone(),id});
   }
  }
  let plan=Plan{schema:1,active:active.identity()?,staged:staged.identity()?,backup:backup.identity()?,steps};
  let bytes=serde_json::to_vec(&plan).map_err(|_|"Journal fehlerhaft")?;
  if bytes.len()>4*1024*1024{return Err("Journal zu groß".into())}
  let mut file=backup.create_file("nms-update-journal.json")?;
  file.write_all(&bytes).and_then(|_|file.sync_all()).map_err(|_|"Journal konnte nicht gesichert werden")?;
  Ok(plan)
 }
 pub(crate) fn recover(active:&Directory,staged:&Directory,backup:&Directory)->Result<(),String>{
  let file=backup.open_file("nms-update-journal.json")?;let mut bytes=Vec::new();
  file.take(4*1024*1024+1).read_to_end(&mut bytes).map_err(|_|"Journal nicht lesbar")?;
  if bytes.len()>4*1024*1024{return Err("Journal zu groß".into())}
  let plan:Plan=serde_json::from_slice(&bytes).map_err(|_|"Journal ungültig")?;
  if plan.schema!=1||plan.steps.len()>100_000||active.identity()!=Ok(plan.active)||staged.identity()!=Ok(plan.staged)||backup.identity()!=Ok(plan.backup){return Err("Update-Verzeichnisse haben sich geändert".into())}
  for step in plan.steps.iter().rev(){
   if !crate::self_install::relative_file(&step.path){return Err("Journalpfad ungültig".into())}
   let from=root(step.from,active,staged,backup);let to=root(step.to,active,staged,backup);
   if identity(from,&step.path)==Some(step.id){continue}
   if identity(to,&step.path)!=Some(step.id){return Err(format!("Datei wurde ausgetauscht: {}",step.path.display()))}
   move_between(to,from,&step.path,false)?;
  }
  Ok(())
 }
 #[test]fn recovery_refuses_replaced_backup_file(){
  use sha2::{Digest,Sha256};
  let base=std::env::temp_dir().join(format!("nms-update-replaced-{}-{}",std::process::id(),getrandom::u64().unwrap()));
  for dir in ["active","staged","backup"]{std::fs::create_dir_all(base.join(dir)).unwrap()}
  for (dir,data) in [("active",b"old".as_slice()),("staged",b"new".as_slice())]{std::fs::write(base.join(dir).join("app.exe"),data).unwrap();std::fs::write(base.join(dir).join("nms-installed.marker"),b"marker").unwrap()}
  let entry=|name:&str,data:&[u8]|PayloadFile{relative:name.into(),sha256:Sha256::digest(data).into()};
  let old=[entry("app.exe",b"old"),entry("nms-installed.marker",b"marker")];let new=[entry("app.exe",b"new"),entry("nms-installed.marker",b"marker")];
  let a=Directory::open_root(&base.join("active")).unwrap();let s=Directory::open_root(&base.join("staged")).unwrap();let b=Directory::open_root(&base.join("backup")).unwrap();
  let plan=prepare(&a,&s,&b,&old,&new).unwrap();let step=&plan.steps[0];move_between(root(step.from,&a,&s,&b),root(step.to,&a,&s,&b),&step.path,true).unwrap();
  std::fs::remove_file(base.join("backup/app.exe")).unwrap();std::fs::write(base.join("backup/app.exe"),b"foreign").unwrap();
  assert!(recover(&a,&s,&b).is_err());assert_eq!(std::fs::read(base.join("backup/app.exe")).unwrap(),b"foreign");assert!(!base.join("active/app.exe").exists());assert_eq!(std::fs::read(base.join("staged/app.exe")).unwrap(),b"new");
  drop(a);drop(s);drop(b);remove_update_fixture(&base);
 }
 #[test]fn combined_file_and_registry_recovery_after_interruption(){
  use sha2::{Digest,Sha256};use winreg::{RegKey,enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS}};
  for stop in 0..=5{
   let id=format!("{}-{}",std::process::id(),getrandom::u64().unwrap());let base=std::env::temp_dir().join(format!("nms-combined-recover-{id}"));
   for dir in ["active","staged","backup"]{std::fs::create_dir_all(base.join(dir)).unwrap()}
   for(dir,app)in[("active",b"old".as_slice()),("staged",b"new".as_slice())]{
    std::fs::write(base.join(dir).join("app.exe"),app).unwrap();std::fs::write(base.join(dir).join("uninstall.exe"),b"uninstall").unwrap();std::fs::write(base.join(dir).join("nms-installed.marker"),b"marker").unwrap();
   }
   std::fs::write(base.join("active/foreign.txt"),b"keep").unwrap();
   let entry=|name:&str,data:&[u8]|PayloadFile{relative:name.into(),sha256:Sha256::digest(data).into()};
   let old=[entry("app.exe",b"old"),entry("uninstall.exe",b"uninstall"),entry("nms-installed.marker",b"marker")];
   let new=[entry("app.exe",b"new"),entry("uninstall.exe",b"uninstall"),entry("nms-installed.marker",b"marker")];
   let a=Directory::open_root(&base.join("active")).unwrap();let s=Directory::open_root(&base.join("staged")).unwrap();let b=Directory::open_root(&base.join("backup")).unwrap();
   let reg=RegKey::predef(HKEY_CURRENT_USER);let name=format!("Software\\NmsCombinedTest-{id}");let(parent,_)=reg.create_subkey_with_flags(&name,KEY_ALL_ACCESS).unwrap();
   crate::self_install_registry::register(&parent,"Owned",&base.join("active"),"0.1.0",a.identity().unwrap(),&old).unwrap();
   let plan=prepare(&a,&s,&b,&old,&new).unwrap();crate::self_install_registry::update_registry_recovery::begin(&parent,"Owned",&base.join("active")).unwrap();
   for op in plan.steps.iter().take(stop){move_between(root(op.from,&a,&s,&b),root(op.to,&a,&s,&b),&op.path,true).unwrap()}
   if stop>plan.steps.len(){crate::self_install_registry::update_registry_recovery::install_metadata(&parent,"Owned",&base.join("active"),&new,"0.1.1").unwrap()}
   recover(&a,&s,&b).unwrap();crate::self_install_registry::update_registry_recovery::recover(&parent,"Owned",&base.join("active")).unwrap();
   assert_eq!(std::fs::read(base.join("active/app.exe")).unwrap(),b"old");assert_eq!(std::fs::read(base.join("active/foreign.txt")).unwrap(),b"keep");
   let key=parent.open_subkey("Owned").unwrap();assert_eq!(key.get_value::<String,_>("DisplayVersion").unwrap(),"0.1.0");drop(key);
   let files=crate::self_install_registry::registered_files(&parent,"Owned").unwrap();verify_installed_payload(&a,&files).unwrap();
   crate::self_install_registry::unregister(&parent,"Owned",&base.join("active")).unwrap();drop(parent);reg.delete_subkey(name).unwrap();drop(a);drop(s);drop(b);remove_update_fixture(&base);
  }
 }
 #[test]fn recover_each_interrupted_step_without_overwrite(){
  use sha2::{Digest,Sha256};
  for stop in 0..=4{
   let base=std::env::temp_dir().join(format!("nms-update-recover-{}-{}",std::process::id(),getrandom::u64().unwrap()));
   for dir in ["active","staged","backup"]{std::fs::create_dir_all(base.join(dir)).unwrap()}
   let write=|dir:&str,name:&str,bytes:&[u8]|std::fs::write(base.join(dir).join(name),bytes).unwrap();
   write("active","app.exe",b"old");write("active","runtime.dll",b"old runtime");write("active","nms-installed.marker",b"marker");
   write("staged","app.exe",b"new");write("staged","runtime.dll",b"new runtime");write("staged","nms-installed.marker",b"marker");
   write("active","foreign.txt",b"keep");
   let entry=|name:&str,data:&[u8]|PayloadFile{relative:name.into(),sha256:Sha256::digest(data).into()};
   let old=[entry("app.exe",b"old"),entry("runtime.dll",b"old runtime"),entry("nms-installed.marker",b"marker")];
   let new=[entry("app.exe",b"new"),entry("runtime.dll",b"new runtime"),entry("nms-installed.marker",b"marker")];
   let a=Directory::open_root(&base.join("active")).unwrap();let s=Directory::open_root(&base.join("staged")).unwrap();let b=Directory::open_root(&base.join("backup")).unwrap();
   let plan=prepare(&a,&s,&b,&old,&new).unwrap();
   for step in plan.steps.iter().take(stop){move_between(root(step.from,&a,&s,&b),root(step.to,&a,&s,&b),&step.path,true).unwrap()}
   recover(&a,&s,&b).unwrap();recover(&a,&s,&b).unwrap();
   assert_eq!(std::fs::read(base.join("active/app.exe")).unwrap(),b"old");
   assert_eq!(std::fs::read(base.join("active/runtime.dll")).unwrap(),b"old runtime");
   assert_eq!(std::fs::read(base.join("staged/app.exe")).unwrap(),b"new");
   assert_eq!(std::fs::read(base.join("active/foreign.txt")).unwrap(),b"keep");
   drop(a);drop(s);drop(b);remove_update_fixture(&base);
  }
 }
}
