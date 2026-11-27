//! Experimental cleanup after an uninstaller helper exits. The caller must
//! place the helper in a directory protected from less privileged users.
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest,Sha256};
use std::{fs,io::{BufRead,BufReader,Read},os::windows::process::CommandExt,path::Path,process::{Command,Stdio},sync::mpsc,time::Duration};

const SCRIPT:&str=r#"
$ErrorActionPreference='Stop'
try {
 $pidValue=[int]$env:NMS_CLEAN_PID
 $process=[System.Diagnostics.Process]::GetProcessById($pidValue)
 $null=$process.Handle
 [Console]::Out.WriteLine('READY');[Console]::Out.Flush()
 if(-not $process.WaitForExit(120000)){exit 2}
 $file=$env:NMS_CLEAN_EXE;$dir=$env:NMS_CLEAN_DIR
 if([IO.Path]::GetDirectoryName($file) -ne $dir){exit 3}
 if(-not [IO.File]::Exists($file)){exit 0}
 if(([IO.File]::GetAttributes($file) -band [IO.FileAttributes]::ReparsePoint) -ne 0){exit 4}
 if(([IO.File]::GetAttributes($dir) -band [IO.FileAttributes]::ReparsePoint) -ne 0){exit 5}
 $stream=[IO.File]::OpenRead($file);$hasher=[Security.Cryptography.SHA256]::Create()
 try {$hash=[BitConverter]::ToString($hasher.ComputeHash($stream)).Replace('-','')} finally {$hasher.Dispose();$stream.Dispose()}
 if(-not $hash.Equals($env:NMS_CLEAN_HASH,[StringComparison]::OrdinalIgnoreCase)){exit 6}
 [IO.File]::Delete($file)
 [IO.Directory]::Delete($dir,$false)
 exit 0
} catch {exit 1}
"#;

/// Resolve the trusted Windows executable through the OS, never through PATH
/// or a caller-controlled SystemRoot environment variable.
pub(crate) fn system_directory()->Result<std::path::PathBuf,String>{
 use std::os::windows::ffi::OsStringExt;
 let mut buffer=vec![0u16;32768];
 let count=unsafe{windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(buffer.as_mut_ptr(),buffer.len() as u32)} as usize;
 if count==0||count>=buffer.len(){return Err("Windows-Systemverzeichnis fehlt.".into())}
 Ok(std::path::PathBuf::from(std::ffi::OsString::from_wide(&buffer[..count])))
}

pub(crate) fn system_powershell()->Result<std::path::PathBuf,String>{
 Ok(system_directory()?.join("WindowsPowerShell/v1.0/powershell.exe"))
}
/// Starts a hidden Windows helper and waits for it to hold a handle to this
/// process. It deletes only this unchanged executable and its empty directory
/// after exit. Directory protection and final path verification are required
/// from the caller; no recursive deletion is performed.
pub(crate) fn schedule_self_cleanup(executable:&Path)->Result<(),String>{
 let absolute=dunce::canonicalize(executable).map_err(|_|"Deinstallationshelfer ist nicht verfügbar.")?;
 let running=dunce::canonicalize(std::env::current_exe().map_err(|_|"Deinstallationshelfer ist nicht verfügbar.")?).map_err(|_|"Deinstallationshelfer ist nicht verfügbar.")?;
 if absolute!=running{return Err("Nur der eigene Deinstallationshelfer kann bereinigt werden.".into())}
 let directory=absolute.parent().ok_or("Temporärer Ordner ist ungültig.")?;
 let mut file=fs::File::open(&absolute).map_err(|_|"Deinstallationshelfer ist nicht lesbar.")?;let mut digest=Sha256::new();let mut buffer=[0u8;64*1024];
 loop{let n=file.read(&mut buffer).map_err(|_|"Deinstallationshelfer ist nicht lesbar.")?;if n==0{break}digest.update(&buffer[..n]);}
 let hash=digest.finalize().iter().map(|b|format!("{b:02X}")).collect::<String>();drop(file);
 #[cfg(test)] let script=SCRIPT.replace("exit 2","throw 'wait timeout'").replace("exit 3","throw 'directory mismatch'").replace("exit 4","throw 'file reparse'").replace("exit 5","throw 'directory reparse'").replace("exit 6","throw 'hash mismatch'").replace("} catch {exit 1}","} catch { if($env:NMS_CLEAN_TRACE){[IO.File]::WriteAllText($env:NMS_CLEAN_TRACE,($_ | Out-String))};exit 1}");
 #[cfg(not(test))] let script=SCRIPT.to_owned();
 let wide:Vec<u8>=script.encode_utf16().flat_map(u16::to_le_bytes).collect();let encoded=STANDARD.encode(wide);
 let powershell=system_powershell()?;
 let mut child=Command::new(powershell).args(["-NoLogo","-NoProfile","-NonInteractive","-EncodedCommand",&encoded])
  .env("NMS_CLEAN_PID",std::process::id().to_string()).env("NMS_CLEAN_EXE",&absolute).env("NMS_CLEAN_DIR",directory).env("NMS_CLEAN_HASH",hash)
  .creation_flags(0x08000000).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_|"Bereinigung konnte nicht gestartet werden.")?;
 let out=child.stdout.take().ok_or("Bereinigung konnte nicht bestätigt werden.")?;let (tx,rx)=mpsc::channel();
 std::thread::spawn(move||{let mut line=String::new();let _=BufReader::new(out).read_line(&mut line);let _=tx.send(line);});
 if rx.recv_timeout(Duration::from_secs(15)).ok().as_deref()!=Some("READY\r\n") {let _=child.kill();let _=child.wait();return Err("Bereinigung konnte nicht bestätigt werden.".into())}
 // The hidden helper continues independently after this process exits.
 Ok(())
}

#[cfg(test)] mod tests {
 use super::*;
 #[test] #[ignore="launched only as a copied child test process"]
 fn cleanup_fixture_child(){
  if std::env::var_os("NMS_SELF_CLEANUP_FIXTURE").is_none(){return}
  schedule_self_cleanup(&std::env::current_exe().unwrap()).unwrap();
 }
 #[test]
 fn leaves_unrelated_files_in_the_temporary_directory(){
  let root=std::env::temp_dir().join(format!("nms-cleanup-keep-{}-{}",std::process::id(),getrandom::u64().unwrap()));
  fs::create_dir(&root).unwrap();let worker=root.join("worker");fs::create_dir(&worker).unwrap();let exe=worker.join("fixture.exe");let keep=worker.join("keep.txt");fs::copy(std::env::current_exe().unwrap(),&exe).unwrap();fs::write(&keep,b"keep").unwrap();
  let status=crate::background_command(&exe.to_string_lossy()).args(["--ignored","--exact","self_install_cleanup::tests::cleanup_fixture_child"])
   .env("NMS_SELF_CLEANUP_FIXTURE","1").env("NMS_CLEAN_TRACE",root.join("trace.txt")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();assert!(status.success());
  for _ in 0..150 {if !exe.exists()&&root.join("trace.txt").exists(){break}std::thread::sleep(Duration::from_millis(100));}
  assert!(!exe.exists());assert_eq!(fs::read(&keep).unwrap(),b"keep");
  fs::remove_file(keep).unwrap();if root.join("trace.txt").exists(){fs::remove_file(root.join("trace.txt")).unwrap()}fs::remove_dir(worker).unwrap();fs::remove_dir(root).unwrap();
 } #[test]
 fn cleans_only_the_copied_helper_after_it_exits(){
  let root=std::env::temp_dir().join(format!("nms-cleanup-fixture-{}-{}",std::process::id(),getrandom::u64().unwrap()));
  fs::create_dir(&root).unwrap();let worker=root.join("worker");fs::create_dir(&worker).unwrap();let exe=worker.join("fixture.exe");fs::copy(std::env::current_exe().unwrap(),&exe).unwrap();
  let status=crate::background_command(&exe.to_string_lossy()).args(["--ignored","--exact","self_install_cleanup::tests::cleanup_fixture_child"])
   .env("NMS_SELF_CLEANUP_FIXTURE","1").env("NMS_CLEAN_TRACE",root.join("trace.txt")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();assert!(status.success());
  for _ in 0..150 {if !worker.exists(){break}std::thread::sleep(Duration::from_millis(100));}
  assert!(!worker.exists(),"Der temporäre Helfer wurde nicht entfernt: {}",fs::read_to_string(root.join("trace.txt")).unwrap_or_else(|_|"keine Diagnose".into()));if root.join("trace.txt").exists(){fs::remove_file(root.join("trace.txt")).unwrap()}fs::remove_dir(root).unwrap();
 }
}
