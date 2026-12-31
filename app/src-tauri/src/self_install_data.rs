//! Data-discovery and protected planning for uninstall review. Removal is not wired.
use serde::Serialize;
use std::path::Path;
use winreg::{enums::{HKEY_CURRENT_USER,KEY_READ},RegKey};
use crate::self_install_progress::{SetupPhase, SetupProgress};
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct Review{pub server_roots:Vec<String>,pub model_roots:Vec<String>,pub profile_files:Vec<String>}
fn load(parent:&RegKey,id:&str)->Result<Review,String>{
 if id.len()>64||!id.bytes().all(|c|c.is_ascii_hexdigit()||c==b'-'){return Err("Installationskennung ist ungültig.".into())}
 let key=parent.open_subkey_with_flags(id,KEY_READ).map_err(|_|"Für diese Installation wurden noch keine Speicherorte hinterlegt.")?;
 let read=|name:&str|->Result<Vec<String>,String>{let raw:String=key.get_value(name).unwrap_or_else(|_|"[]".into());let values:Vec<String>=serde_json::from_str(&raw).map_err(|_|"Gespeicherte Speicherorte sind beschädigt.")?;if values.len()>100||values.iter().any(|s|s.len()>32767||!Path::new(s).is_absolute()||Path::new(s).components().any(|c|matches!(c,std::path::Component::ParentDir))){return Err("Gespeicherte Speicherorte sind ungültig.".into())}Ok(values)};
 let server_roots=read("ServerRoots")?;let model_roots=read("ModelRoots")?;
 let mut files=Vec::new();for root in &server_roots{let ini=Path::new(root).join("config/models.ini");if !ini.is_file(){continue}let text=std::fs::read_to_string(ini).map_err(|_|"Modellprofile sind nicht lesbar.")?;if text.len()>4*1024*1024{return Err("Modellprofile sind zu groß.".into())}for line in text.lines(){let Some((name,value))=line.trim().split_once('=')else{continue};if !name.trim().eq_ignore_ascii_case("model")&&!name.trim().eq_ignore_ascii_case("mmproj"){continue}let value=value.trim();if value.len()>32767||!Path::new(value).is_absolute()||Path::new(value).components().any(|c|matches!(c,std::path::Component::ParentDir)){return Err("Ein Modellprofil enthält einen ungültigen Dateipfad.".into())}if !files.iter().any(|f:&String|f.eq_ignore_ascii_case(value)){files.push(value.to_string())}if files.len()>10000{return Err("Zu viele Profildateien.".into())}}}
 Ok(Review{server_roots,model_roots,profile_files:files})
}
pub(crate) fn installation_id(target:&Path)->Result<String,String>{crate::provisioning::installation_identity(&target.join("nms-installed.marker"))}
pub(crate) fn forget_installation(id:&str)->Result<(),String>{
 use winreg::enums::KEY_WRITE;
 if id.len()>64||!id.bytes().all(|c|c.is_ascii_hexdigit()||c==b'-'){return Err("Installationskennung ist ungültig.".into())}
 let parent=RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(r"Software\Nemory\ModelServer\Installations",KEY_WRITE).map_err(|_|"Speicherort-Eintrag konnte nicht geöffnet werden.")?;
 parent.delete_subkey(id).map_err(|_|"Speicherort-Eintrag konnte nicht entfernt werden.".into())
}
pub(crate) fn discover(target:&Path)->Result<Review,String>{
 let id=installation_id(target)?;
 let parent=RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(r"Software\Nemory\ModelServer\Installations",KEY_READ).map_err(|_|"Für diese Installation wurden noch keine Speicherorte hinterlegt.")?;
 load(&parent,&id)
}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub(crate) struct CleanupSummary{server_roots:Vec<String>,model_roots:Vec<String>,server_files:usize,model_files:usize,profile_files:Vec<String>,app_data_root:Option<String>,app_data_files:usize,model_file_preview:Vec<String>,model_file_preview_truncated:bool}
/// Kept in the elevated process; never trusts a plan supplied by the webview.
#[derive(Clone)]
pub(crate) struct CleanupPlan{servers:Vec<ModelPlan>,models:Vec<ModelPlan>,external:Vec<ExternalFile>,app_data:Option<ModelPlan>}
fn os_folder(id:&windows::core::GUID)->Result<std::path::PathBuf,String>{
 use windows::Win32::{System::Com::CoTaskMemFree,UI::Shell::{SHGetKnownFolderPath,KF_FLAG_DEFAULT}};
 let raw=unsafe{SHGetKnownFolderPath(id,KF_FLAG_DEFAULT,None)}.map_err(|_|"Ein Windows-Systemordner konnte nicht geprüft werden.")?;
 let value=unsafe{raw.to_string()};unsafe{CoTaskMemFree(Some(raw.0.cast()))};Ok(std::path::PathBuf::from(value.map_err(|_|"Ungültiger Windows-Systemordner.")?))
}
#[derive(Clone,Debug,PartialEq,Eq)]
struct ExternalFile{parent:std::path::PathBuf,parent_id:crate::self_install_safe_fs::FileIdentity,file:ModelFile}
fn snapshot_external(path:&Path,protected:&[&Path])->Result<ExternalFile,String>{
 use std::os::windows::fs::MetadataExt;use crate::self_install_safe_fs::{Directory,file_identity};
 let name=path.file_name().and_then(|n|n.to_str()).ok_or("Ungültige Profildatei.")?;
 if !selected_model_name(name){return Err(format!("Unbekannter Profildateityp: {}",path.display()))}
 let parent=validate_test_root(path.parent().ok_or("Profildatei hat keinen Ordner.")?,protected)?;
 let directory=Directory::open_root(&parent)?;let file=directory.open_file(name)?;let meta=file.metadata().map_err(|_|"Profildatei ist nicht lesbar.")?;if meta.file_attributes()&1!=0{return Err("Schreibgeschützte Profildatei kann nicht automatisch entfernt werden.".into())}
 Ok(ExternalFile{parent,parent_id:directory.identity()?,file:ModelFile{relative:name.into(),identity:file_identity(&file)?,length:meta.file_size(),modified:meta.last_write_time()}})
}
fn external_files(path:&Path,protected:&[&Path])->Result<Vec<ExternalFile>,String>{
 let name=path.file_name().and_then(|n|n.to_str()).ok_or("Ungültige Profildatei.")?;
 if !name.to_ascii_lowercase().ends_with(".gguf"){return Err("Profildatei ist keine GGUF-Datei.".into())}
 let mut paths=vec![path.to_path_buf()];
 if let Some((left,right))=name.rsplit_once("-of-"){
  let (prefix,index)=left.rsplit_once('-').ok_or("Ungültiger mehrteiliger Modellname.")?;
  let count=right.strip_suffix(".gguf").or_else(||right.strip_suffix(".GGUF")).and_then(|v|v.parse::<u32>().ok()).ok_or("Ungültige Modellteilanzahl.")?;
  if index!="00001"||!(2..=256).contains(&count){return Err("Mehrteiliges Modell ist nicht eindeutig.".into())}
  let ext=if right.ends_with(".GGUF"){"GGUF"}else{"gguf"};for n in 2..=count{paths.push(path.with_file_name(format!("{prefix}-{n:05}-of-{count:05}.{ext}")))}
 }
 let mut extra=Vec::new();for file in paths{for suffix in ["", ".nms-info.json", ".nms-auto.json", ".nms-part", ".nms-part.json"]{let mut name=file.as_os_str().to_os_string();name.push(suffix);let candidate=std::path::PathBuf::from(name);if suffix.is_empty()||candidate.exists(){extra.push(snapshot_external(&candidate,protected)?);}}}Ok(extra)
}
fn is_within(path:&Path,root:&Path)->bool{let norm=|p:&Path|p.to_string_lossy().replace('/',"\\").trim_end_matches('\\').to_lowercase();let path=norm(path);let root=norm(root);path==root||path.starts_with(&(root+"\\"))}
pub(crate) fn prepare(target:&Path,review:&Review)->Result<(CleanupPlan,CleanupSummary),String>{
 use windows::Win32::UI::Shell::{FOLDERID_Windows,FOLDERID_ProgramFiles,FOLDERID_ProgramFilesX86,FOLDERID_Profile,FOLDERID_LocalAppData,FOLDERID_RoamingAppData,FOLDERID_Documents,FOLDERID_Desktop,FOLDERID_Downloads};
 let forbidden=[os_folder(&FOLDERID_Windows)?,os_folder(&FOLDERID_ProgramFiles)?,os_folder(&FOLDERID_ProgramFilesX86)?,dunce::canonicalize(target).map_err(|_|"Programmordner fehlt.")?];
 let refs:Vec<&Path>=forbidden.iter().map(|p|p.as_path()).collect();let generic=[os_folder(&FOLDERID_Profile)?,os_folder(&FOLDERID_LocalAppData)?,os_folder(&FOLDERID_RoamingAppData)?,os_folder(&FOLDERID_Documents)?,os_folder(&FOLDERID_Desktop)?,os_folder(&FOLDERID_Downloads)?];
 let mut servers=Vec::new();let mut models=Vec::new();
 for (roots,is_server) in [(&review.server_roots,true),(&review.model_roots,false)]{for raw in roots{
  let path=Path::new(raw);if !path.exists(){return Err(format!("Speicherort ist nicht erreichbar: {}",path.display()))}
  let canonical=validate_test_root(path,&refs)?;
  let normalize=|p:&Path|p.to_string_lossy().replace('/',"\\").trim_end_matches('\\').to_lowercase();let n=normalize(&canonical);
  if generic.iter().any(|p|{let u=normalize(p);n==u||u.starts_with(&(n.clone()+"\\"))}){return Err("Ein allgemeiner Benutzerordner kann nicht automatisch entfernt werden.".into())}
  let plan=inventory(&canonical,is_server)?;let target=if is_server{&mut servers}else{&mut models};if !target.iter().any(|p:&ModelPlan|normalize(&p.root)==n){target.push(plan)}
 }}
 for roots in [&servers,&models]{for (index,a) in roots.iter().enumerate(){for b in roots.iter().skip(index+1){disjoint_roots(&a.root,&b.root)?}}}
 for a in &servers{for b in &models{disjoint_roots(&a.root,&b.root)?}}
 let mut external=Vec::new();
 for file in &review.profile_files{let p=dunce::canonicalize(file).map_err(|_|format!("Profildatei ist nicht erreichbar: {file}"))?;if !models.iter().any(|r|is_within(&p,&r.root)){
  if servers.iter().any(|r|is_within(&p,&r.root)){return Err("Ein Modell liegt im Serverordner; bitte Speicherorte zuerst trennen.".into())}
  for item in external_files(&p,&refs)?{if !external.iter().any(|e:&ExternalFile|e.parent==item.parent&&e.file.relative==item.file.relative){external.push(item)}}
 }}
 let marker=target.join("nms-installed.marker");
 let app_data=if marker.is_file(){let id=crate::provisioning::installation_identity(&marker)?;let path=os_folder(&FOLDERID_LocalAppData)?.join("main").join("Nemory Model Server").join("Installations").join(id);if path.exists(){let canonical=validate_test_root(&path,&refs)?;for other in servers.iter().chain(models.iter()){disjoint_roots(&canonical,&other.root)?}Some(inventory(&canonical,true)?)}else{None}}else{None};
 let model_files=models.iter().map(|p|p.files.len()).sum::<usize>()+external.len();
 let mut model_file_preview=Vec::new();for plan in &models{for file in &plan.files{if model_file_preview.len()<200{model_file_preview.push(plan.root.join(&file.relative).to_string_lossy().into_owned())}}}for item in &external{if model_file_preview.len()<200{model_file_preview.push(item.parent.join(&item.file.relative).to_string_lossy().into_owned())}}
 let summary=CleanupSummary{server_roots:review.server_roots.clone(),model_roots:review.model_roots.clone(),server_files:servers.iter().map(|p|p.files.len()).sum(),model_files,profile_files:review.profile_files.clone(),app_data_root:app_data.as_ref().map(|p|p.root.to_string_lossy().into_owned()),app_data_files:app_data.as_ref().map(|p|p.files.len()).unwrap_or(0),model_file_preview,model_file_preview_truncated:model_files>200};
 Ok((CleanupPlan{servers,models,external,app_data},summary))
}
impl CleanupPlan {
 #[cfg(test)]
 fn remove_reviewed(&self) -> Result<(), String> {
  self.remove_reviewed_files_reporting(true, true, |_| {})
 }

 pub(crate) fn remove_selected(&self, remove_server: bool, remove_models: bool, mut report: impl FnMut(SetupProgress)) -> Result<(), String> {
  report(SetupProgress::pending(SetupPhase::CheckingData));
  let roots: Vec<_> = self.servers.iter().map(|plan| plan.root.to_string_lossy().into_owned()).collect();
  ensure_servers_stopped(&roots)?;
  self.remove_reviewed_files_reporting(remove_server, remove_models, report)
 }

 // The caller checks server processes and collects the user's confirmation.
 #[cfg(test)]
 fn remove_reviewed_files(&self, remove_server: bool, remove_models: bool) -> Result<(), String> {
  self.remove_reviewed_files_reporting(remove_server, remove_models, |_| {})
 }

 fn remove_reviewed_files_reporting(&self, remove_server: bool, remove_models: bool, mut report: impl FnMut(SetupProgress)) -> Result<(), String> {
  // Verify all roots and individually referenced external models before deletion.
  for item in &self.external{let path=item.parent.join(&item.file.relative);if snapshot_external(&path,&[])?!=*item{return Err("Eine externe Modelldatei wurde geändert.".into())}}
  // Verify all roots before beginning; no deletion if the preview is stale.
  for plan in &self.models{if inventory(&plan.root,false)?!=*plan{return Err("Modelldateien haben sich seit der Vorschau geändert.".into())}}
  for plan in &self.servers{if inventory(&plan.root,true)?!=*plan{return Err("Serverdateien haben sich seit der Vorschau geändert.".into())}}
  if let Some(plan)=&self.app_data{if inventory(&plan.root,true)?!=*plan{return Err("App-Daten haben sich seit der Vorschau geändert.".into())}}
  let model_files = self.external.len() + self.models.iter().map(|plan| plan.files.len()).sum::<usize>();
  let server_files = self.servers.iter().chain(self.app_data.iter()).map(|plan| plan.files.len()).sum::<usize>();
  let total = (if remove_models { model_files } else { 0 } + if remove_server { server_files } else { 0 }) as u64;
  report(SetupProgress::counted(SetupPhase::RemovingData, 0, total));
  let mut done = 0;
  let mut processed = || {
    done += 1;
    report(SetupProgress::counted(SetupPhase::RemovingData, done, total));
  };
  if remove_models{for item in &self.external{use crate::self_install_safe_fs::{Directory,file_identity,mark_delete};let directory=Directory::open_root(&item.parent)?;if directory.identity()?!=item.parent_id{return Err("Ein Modellordner wurde ausgetauscht.".into())}let name=item.file.relative.to_str().ok_or("Ungültige Modelldatei.")?;let file=directory.open_file(name)?;use std::os::windows::fs::MetadataExt;let meta=file.metadata().map_err(|_|"Modelldatei ist nicht lesbar.")?;if file_identity(&file)?!=item.file.identity||meta.file_size()!=item.file.length||meta.last_write_time()!=item.file.modified{return Err("Eine Modelldatei wurde ausgetauscht oder geändert.".into())}mark_delete(&file)?;processed();}
  for plan in &self.models{delete_inventory_reporting(&plan.root,plan,false,&mut processed)?}}
  if remove_server{for plan in &self.servers{delete_inventory_reporting(&plan.root,plan,true,&mut processed)?}
  if let Some(plan)=&self.app_data{delete_inventory_reporting(&plan.root,plan,true,&mut processed)?}}
  Ok(())
 }
}
/// Match only the server executable or the gateway script associated with the
/// reviewed roots. Missing process metadata must be treated as an error by the
/// caller; a process named node alone is not sufficient evidence.
fn running_matches(processes:&serde_json::Value,roots:&[String])->Result<Vec<u64>,String>{
 let list=processes.as_array().ok_or("Prozessliste ist ungültig.")?;let mut found=Vec::new();
 let normalize=|value:&str|value.replace('/',"\\").to_lowercase();
 for process in list{
  let name=process.get("name").and_then(serde_json::Value::as_str).ok_or("Prozessname fehlt.")?.to_ascii_lowercase();
  let pid=process.get("pid").and_then(serde_json::Value::as_u64).ok_or("Prozesskennung fehlt.")?;
  let exe=process.get("exe").and_then(serde_json::Value::as_str).ok_or("Ein Prozesspfad kann nicht geprüft werden.")?;
  let args=process.get("args").and_then(serde_json::Value::as_str).ok_or("Prozessparameter können nicht geprüft werden.")?;
  let exe=normalize(exe);let args=normalize(args);
  for root in roots{let root=normalize(root).trim_end_matches('\\').to_string();let server=format!("{root}\\bin\\llama-server.exe");let vulkan=format!("{root}\\bin-vulkan\\llama-server.exe");let gateway=format!("{root}\\network-gateway.cjs");let proxy=format!("{root}\\https-proxy.js");let launcher=format!("{root}\\launcher-v2.ps1");
   if (name=="llama-server.exe"&&(exe==server||exe==vulkan))||(name=="node.exe"&&(args.contains(&gateway)||args.contains(&proxy)))||((name=="powershell.exe"||name=="pwsh.exe")&&args.contains(&launcher)){found.push(pid);break}
  }
 }Ok(found)
}
fn ensure_servers_stopped(roots:&[String])->Result<(),String>{
 use std::process::Stdio;
 let powershell=crate::self_install_cleanup::system_powershell()?;
 let script=r#"$ErrorActionPreference='Stop';[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false)
$items=@(Get-CimInstance Win32_Process -ErrorAction Stop | Where-Object {$_.Name -in @('llama-server.exe','node.exe','powershell.exe','pwsh.exe')} | ForEach-Object {@{name=$_.Name;pid=[uint64]$_.ProcessId;exe=$_.ExecutablePath;args=$_.CommandLine}})
ConvertTo-Json -InputObject $items -Compress -Depth 3"#;
 let modules=powershell.parent().ok_or("Windows-Systemordner fehlt.")?.join("Modules");
 let output=crate::background_command(&powershell.to_string_lossy()).args(["-NoLogo","-NoProfile","-NonInteractive","-Command",script]).env("PSModulePath",modules).stdin(Stdio::null()).output().map_err(|_|"Laufende Server konnten nicht geprüft werden.")?;
 if !output.status.success(){return Err("Laufende Server konnten nicht zuverlässig geprüft werden.".into())}
 let parsed:serde_json::Value=serde_json::from_slice(&output.stdout).map_err(|_|"Prozessliste konnte nicht ausgewertet werden.")?;
 let active=running_matches(&parsed,roots)?;if !active.is_empty(){return Err("Bitte zuerst den Modellserver und laufende Downloads beenden.".into())}Ok(())
}
/// A file is identified by its opened Windows file identity, not just its name.
/// Planning is read-only; actual removal remains test-only until audited.
#[derive(Clone,Debug,PartialEq,Eq)]
struct ModelFile { relative:std::path::PathBuf, identity:crate::self_install_safe_fs::FileIdentity, length:u64, modified:u64 }
#[derive(Clone,Debug,PartialEq,Eq)]
struct ModelPlan {root:std::path::PathBuf, root_identity:crate::self_install_safe_fs::FileIdentity, files:Vec<ModelFile>, dirs:Vec<ModelFile>}
fn selected_model_name(name:&str)->bool{
 let name=name.to_ascii_lowercase();name.ends_with(".gguf")||name.ends_with(".gguf.nms-info.json")||name.ends_with(".gguf.nms-auto.json")||name.ends_with(".gguf.nms-part")||name.ends_with(".gguf.nms-part.json")
}
fn model_inventory(root:&Path)->Result<ModelPlan,String>{ inventory(root,false) }
fn inventory(root:&Path,server_data:bool)->Result<ModelPlan,String>{
 use std::os::windows::fs::MetadataExt;
 use crate::self_install_safe_fs::{Directory,file_identity};
 let canonical=validate_test_root(root,&[])?;let anchor=Directory::open_root(&canonical)?;
 fn visit(anchor:&Directory,absolute:&Path,relative:&Path,out:&mut Vec<ModelFile>,dirs:&mut Vec<ModelFile>,server_data:bool)->Result<(),String>{
  anchor.verify_path(absolute)?;
  for item in std::fs::read_dir(absolute).map_err(|_|"Modellordner nicht lesbar.")?{
   let item=item.map_err(|_|"Modellordner nicht lesbar.")?;let meta=std::fs::symlink_metadata(item.path()).map_err(|_|"Eintrag nicht lesbar.")?;
   if meta.file_attributes()&0x400!=0{return Err("Verknüpfungen im Modellordner müssen gesondert geprüft werden.".into())}
   let name=item.file_name().into_string().map_err(|_|"Ungültiger Dateiname.")?;let rel=relative.join(&name);
   if meta.is_dir(){let child=anchor.open_directory(&name)?;dirs.push(ModelFile{relative:rel.clone(),identity:child.identity()?,length:0,modified:0});visit(&child,&absolute.join(&name),&rel,out,dirs,server_data)?}
   else if meta.is_file()&&(server_data||selected_model_name(&name)||crate::model_store::managed_anchor(&rel)){if meta.file_attributes()&1!=0{return Err(format!("Schreibgeschützte Datei kann nicht automatisch entfernt werden: {}",absolute.join(&name).display()))}let handle=anchor.open_file(&name)?;let file_meta=handle.metadata().map_err(|_|"Modelldatei ist nicht lesbar.")?;out.push(ModelFile{relative:rel,identity:file_identity(&handle)?,length:file_meta.file_size(),modified:file_meta.last_write_time()})}
   if out.len()>100000{return Err("Zu viele Modelldateien.".into())}
  }anchor.verify_path(absolute)?;Ok(())
 }
 let mut result=Vec::new();let mut dirs=Vec::new();visit(&anchor,&canonical,Path::new(""),&mut result,&mut dirs,server_data)?;result.sort_by(|a,b|a.relative.cmp(&b.relative));dirs.sort_by(|a,b|a.relative.cmp(&b.relative));Ok(ModelPlan{root:canonical,root_identity:anchor.identity()?,files:result,dirs})
}
#[cfg(test)]
fn delete_models(root:&Path,expected:&ModelPlan)->Result<(),String>{ delete_inventory(root,expected,false) }
#[cfg(test)]
fn delete_inventory(root:&Path,expected:&ModelPlan,server_data:bool)->Result<(),String>{
 delete_inventory_reporting(root, expected, server_data, || {})
}
fn delete_inventory_reporting(root:&Path,expected:&ModelPlan,server_data:bool,mut processed:impl FnMut())->Result<(),String>{
 use crate::self_install_safe_fs::{Directory,file_identity,mark_delete};
 let actual=inventory(root,server_data)?;if &actual!=expected{return Err("Die Modelldateien haben sich geändert. Bitte erneut prüfen.".into())}
 let canonical=dunce::canonicalize(root).map_err(|_|"Modellordner nicht erreichbar.")?;let base=Directory::open_root(&canonical)?;if canonical!=expected.root||base.identity()?!=expected.root_identity{return Err("Der Modellordner wurde ausgetauscht.".into())}
 for item in &expected.files{
  base.verify_path(&canonical)?;
  let mut dirs=Vec::new();for component in item.relative.parent().ok_or("Ungültiger Modellpfad.")?.components(){let name=component.as_os_str().to_str().ok_or("Ungültiger Modellpfad.")?;dirs.push(dirs.last().unwrap_or(&base).open_directory(name)?)}
  let name=item.relative.file_name().and_then(|n|n.to_str()).ok_or("Ungültiger Modellpfad.")?;let file=dirs.last().unwrap_or(&base).open_file(name)?;
  let meta=file.metadata().map_err(|_|"Modelldatei ist nicht lesbar.")?;use std::os::windows::fs::MetadataExt;if file_identity(&file)?!=item.identity||meta.file_size()!=item.length||meta.last_write_time()!=item.modified{return Err("Eine Modelldatei wurde geändert; Löschung abgebrochen.".into())}mark_delete(&file)?;
  processed();
 }
 if server_data{
  let mut paths:Vec<_>=expected.dirs.iter().collect();paths.sort_by_key(|item|std::cmp::Reverse(item.relative.components().count()));
  for item in paths{let mut opened=Vec::new();for c in item.relative.components(){let name=c.as_os_str().to_str().ok_or("Ungültiger Ordnername.")?;opened.push(opened.last().unwrap_or(&base).open_directory(name)?)}let directory=opened.last().ok_or("Ungültiger Ordnername.")?;if directory.identity()?!=item.identity{return Err("Ein Ordner wurde ausgetauscht.".into())}directory.mark_delete().map_err(|_|"Ein Server- oder App-Datenordner ist nicht leer; verbleibende Dateien wurden erhalten.")?;}
  base.mark_delete().map_err(|_|"Der Datenordner ist nicht leer; verbleibende Dateien wurden erhalten.")?;
 }
 Ok(())
}
/// Refuse generic roots and reparse points before preparing a deletion plan.
/// This is a preflight only; it does not delete anything.
fn validate_test_root(path:&Path,protected:&[&Path])->Result<std::path::PathBuf,String>{
 use std::os::windows::fs::MetadataExt;
 if !path.is_absolute()||path.components().filter(|c|matches!(c,std::path::Component::Normal(_))).count()<2||path.components().any(|c|matches!(c,std::path::Component::ParentDir)){return Err("Der Speicherort ist zu allgemein oder ungültig.".into())}
 for ancestor in path.ancestors(){let meta=std::fs::symlink_metadata(ancestor).map_err(|_|"Speicherort ist nicht vollständig erreichbar.")?;if meta.file_attributes()&0x400!=0{return Err("Verknüpfungen in Speicherorten werden nicht automatisch gelöscht.".into())}}
 let actual=dunce::canonicalize(path).map_err(|_|"Speicherort ist nicht erreichbar.")?;
 for item in protected {
  let protected_root = dunce::canonicalize(item).map_err(|_| "Ein geschützter Ordner konnte nicht eindeutig geprüft werden.")?;
  if is_within(&actual, &protected_root) || is_within(&protected_root, &actual) {
   return Err("Ein geschützter Ordner darf nicht gelöscht werden.".into());
  }
 }
 Ok(actual)
}
/// Preflight prevents a full server cleanup from also traversing a model
/// directory where foreign user files must be kept.
fn disjoint_roots(server:&Path,models:&Path)->Result<(),String>{
 let left=dunce::canonicalize(server).map_err(|_|"Serverordner nicht erreichbar.")?;
 let right=dunce::canonicalize(models).map_err(|_|"Modellordner nicht erreichbar.")?;
 let normalized=|p:&Path|p.to_string_lossy().replace('/',"\\").trim_end_matches('\\').to_lowercase();let left=normalized(&left);let right=normalized(&right);
 if left==right||left.starts_with(&(right.clone()+"\\"))||right.starts_with(&(left+"\\")){return Err("Überlappende Server- und Modellordner können nicht automatisch vollständig entfernt werden.".into())}Ok(())
}
#[cfg(test)] mod tests{
 use super::*;use winreg::enums::{KEY_ALL_ACCESS,REG_CREATED_NEW_KEY};
 #[test]
 fn explicit_model_uninstall_includes_only_anchors_in_the_managed_store() {
  let root=std::env::temp_dir().join(format!("nms-model-store-inventory-{}",getrandom::u64().unwrap()));
  std::fs::create_dir(&root).unwrap();
  let inside=root.join(".nms-store").join("objects");
  let outside=root.join("other");
  std::fs::create_dir_all(&inside).unwrap();
  std::fs::create_dir(&outside).unwrap();
  let hash="a".repeat(64);
  let anchor=inside.join(&hash);
  let unrelated=outside.join(&hash);
  std::fs::write(&anchor,b"managed").unwrap();
  std::fs::write(&unrelated,b"unrelated").unwrap();
  let inventory=model_inventory(&root).unwrap();
  assert_eq!(inventory.files.len(),1);
  delete_models(&root,&inventory).unwrap();
  assert!(!anchor.exists());
  assert_eq!(std::fs::read(unrelated).unwrap(),b"unrelated");
 }
 #[test]fn removes_only_selected_model_files_and_refuses_replaced_files(){
  let root=std::env::temp_dir().join(format!("nms-data-remove-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&root).unwrap();std::fs::create_dir(root.join("sub")).unwrap();
  std::fs::write(root.join("sub/model.gguf"),b"model").unwrap();std::fs::write(root.join("sub/model.gguf.nms-info.json"),b"info").unwrap();std::fs::write(root.join("sub/keep.txt"),b"foreign").unwrap();std::fs::write(root.join("sub/unfinished.gguf.nms-part"),b"partial").unwrap();
  let plan=model_inventory(&root).unwrap();assert_eq!(plan.files.len(),3);std::fs::remove_file(root.join("sub/model.gguf")).unwrap();std::fs::write(root.join("sub/model.gguf"),b"replacement").unwrap();assert!(delete_models(&root,&plan).is_err());assert_eq!(std::fs::read(root.join("sub/keep.txt")).unwrap(),b"foreign");
  let fresh=model_inventory(&root).unwrap();delete_models(&root,&fresh).unwrap();assert!(!root.join("sub/model.gguf").exists());assert!(!root.join("sub/unfinished.gguf.nms-part").exists());assert_eq!(std::fs::read(root.join("sub/keep.txt")).unwrap(),b"foreign");std::fs::remove_file(root.join("sub/keep.txt")).unwrap();std::fs::remove_dir(root.join("sub")).unwrap();std::fs::remove_dir(root).unwrap();
 }
 #[test]fn independent_removal_choices_preserve_unselected_data(){
  for (remove_server,remove_models) in [(false,false),(true,false),(false,true),(true,true)]{
   let base=std::env::temp_dir().join(format!("nms-choice-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();
   let program=base.join("program");let server=base.join("server");let models=base.join("models");let external=base.join("external");for p in [&program,&server,&models,&external]{std::fs::create_dir(p).unwrap()}
   std::fs::write(server.join("launcher.ps1"),b"server").unwrap();std::fs::write(models.join("model.gguf"),b"model").unwrap();std::fs::write(models.join("foreign.txt"),b"foreign").unwrap();std::fs::write(external.join("ext.gguf"),b"ext").unwrap();
   let review=Review{server_roots:vec![server.to_string_lossy().into()],model_roots:vec![models.to_string_lossy().into()],profile_files:vec![external.join("ext.gguf").to_string_lossy().into()]};let(plan,_)=prepare(&program,&review).unwrap();plan.remove_reviewed_files(remove_server,remove_models).unwrap();
   assert_eq!(server.join("launcher.ps1").exists(),!remove_server);assert_eq!(models.join("model.gguf").exists(),!remove_models);assert_eq!(external.join("ext.gguf").exists(),!remove_models);assert!(models.join("foreign.txt").exists());std::fs::remove_dir_all(&base).unwrap();
  }
 }
 #[test]fn complete_preview_counts_test_server_and_only_model_files(){
  let base=std::env::temp_dir().join(format!("nms-preview-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();let program=base.join("program");let server=base.join("server");let models=base.join("models");for p in [&program,&server,&models]{std::fs::create_dir(p).unwrap()}
  std::fs::write(server.join("launcher.ps1"),b"server").unwrap();std::fs::write(models.join("model.gguf"),b"model").unwrap();std::fs::write(models.join("foreign.txt"),b"foreign").unwrap();
  let review=Review{server_roots:vec![server.to_string_lossy().into()],model_roots:vec![models.to_string_lossy().into()],profile_files:vec![]};let (_plan,summary)=prepare(&program,&review).unwrap();assert_eq!(summary.server_files,1);assert_eq!(summary.model_files,1);assert_eq!(std::fs::read(models.join("foreign.txt")).unwrap(),b"foreign");
  std::fs::remove_file(server.join("launcher.ps1")).unwrap();std::fs::remove_file(models.join("model.gguf")).unwrap();std::fs::remove_file(models.join("foreign.txt")).unwrap();for p in [&program,&server,&models]{std::fs::remove_dir(p).unwrap()}std::fs::remove_dir(base).unwrap();
 }
 #[test]fn external_split_model_requires_and_removes_all_parts(){
  let base=std::env::temp_dir().join(format!("nms-split-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();let program=base.join("program");let server=base.join("server");let models=base.join("models");let external=base.join("external");for p in [&program,&server,&models,&external]{std::fs::create_dir(p).unwrap()}
  let first=external.join("model-00001-of-00002.gguf");let second=external.join("model-00002-of-00002.gguf");let foreign=external.join("foreign.txt");std::fs::write(&first,b"first").unwrap();std::fs::write(&foreign,b"keep").unwrap();std::fs::write(server.join("launcher.ps1"),b"fixture").unwrap();
  let review=Review{server_roots:vec![server.to_string_lossy().into()],model_roots:vec![models.to_string_lossy().into()],profile_files:vec![first.to_string_lossy().into()]};assert!(prepare(&program,&review).is_err());assert!(first.exists());std::fs::write(&second,b"second").unwrap();let(plan,summary)=prepare(&program,&review).unwrap();assert_eq!(summary.model_files,2);plan.remove_reviewed().unwrap();assert!(!first.exists()&&!second.exists());assert_eq!(std::fs::read(&foreign).unwrap(),b"keep");
  std::fs::remove_file(foreign).unwrap();assert!(!server.exists());for p in [&program,&models,&external]{std::fs::remove_dir(p).unwrap()}std::fs::remove_dir(base).unwrap();
 }
 #[test]fn external_profile_removes_only_the_referenced_model_and_its_sidecar(){
  let base=std::env::temp_dir().join(format!("nms-external-remove-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();let program=base.join("program");let server=base.join("server");let models=base.join("models");let other=base.join("other");for p in [&program,&server,&models,&other]{std::fs::create_dir(p).unwrap()}
  let model=other.join("profile.gguf");let info=other.join("profile.gguf.nms-info.json");let foreign=other.join("other.gguf");std::fs::write(&model,b"model").unwrap();std::fs::write(&info,b"info").unwrap();std::fs::write(&foreign,b"foreign").unwrap();std::fs::write(server.join("launcher.ps1"),b"server").unwrap();
  let review=Review{server_roots:vec![server.to_string_lossy().into()],model_roots:vec![models.to_string_lossy().into()],profile_files:vec![model.to_string_lossy().into()]};let(plan,summary)=prepare(&program,&review).unwrap();assert_eq!(summary.model_files,2);plan.remove_reviewed().unwrap();assert!(!model.exists());assert!(!info.exists());assert_eq!(std::fs::read(&foreign).unwrap(),b"foreign");std::fs::remove_file(foreign).unwrap();assert!(!server.exists());for p in [&program,&models,&other]{std::fs::remove_dir(p).unwrap()}std::fs::remove_dir(base).unwrap();
 }
 #[test]fn isolated_install_lifecycle_supports_preserve_and_complete_modes(){
  use winreg::{enums::{HKEY_CURRENT_USER,KEY_ALL_ACCESS,REG_CREATED_NEW_KEY},RegKey};
  let base=std::env::temp_dir().join(format!("nms-dual-uninstall-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();let payload=base.join("payload");std::fs::create_dir(&payload).unwrap();std::fs::write(payload.join("app.exe"),b"app").unwrap();std::fs::write(payload.join("uninstall.exe"),b"helper").unwrap();
  let bundle=base.join("bundle");let result=crate::background_command("python").current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer")).arg("-c").arg("import sys;from pathlib import Path;from self_package import build_bundle;build_bundle(Path(sys.argv[1]),Path(sys.argv[2]))").arg(&payload).arg(&bundle).status().unwrap();assert!(result.success());
  let registry=RegKey::predef(HKEY_CURRENT_USER);let keyname=format!("Software\\NmsDual-{}-{}",std::process::id(),getrandom::u64().unwrap());let(parent,created)=registry.create_subkey_with_flags(&keyname,KEY_ALL_ACCESS).unwrap();assert_eq!(created,REG_CREATED_NEW_KEY);
  let target=base.join("program");let server=base.join("server");let models=base.join("models");std::fs::create_dir(&server).unwrap();std::fs::create_dir(&models).unwrap();std::fs::write(server.join("launcher.ps1"),b"fixture").unwrap();std::fs::write(models.join("a.gguf"),b"model").unwrap();std::fs::write(models.join("foreign.txt"),b"foreign").unwrap();
  crate::self_install_lifecycle::install_and_register(&bundle,&target,&parent,"Owned","0.1").unwrap();crate::self_install_lifecycle::uninstall_and_unregister(&target,&parent,"Owned").unwrap();assert!(server.join("launcher.ps1").exists());assert!(models.join("a.gguf").exists());
  crate::self_install_lifecycle::install_and_register(&bundle,&target,&parent,"Owned","0.1").unwrap();let review=Review{server_roots:vec![server.to_string_lossy().into()],model_roots:vec![models.to_string_lossy().into()],profile_files:vec![]};let(plan,_)=prepare(&target,&review).unwrap();plan.remove_reviewed().unwrap();crate::self_install_lifecycle::uninstall_and_unregister(&target,&parent,"Owned").unwrap();assert!(!server.exists());assert!(!models.join("a.gguf").exists());assert_eq!(std::fs::read(models.join("foreign.txt")).unwrap(),b"foreign");
  drop(parent);registry.delete_subkey(keyname).unwrap();std::fs::remove_file(models.join("foreign.txt")).unwrap();std::fs::remove_dir(models).unwrap();std::fs::remove_file(payload.join("app.exe")).unwrap();std::fs::remove_file(payload.join("uninstall.exe")).unwrap();std::fs::remove_dir(payload).unwrap();std::fs::remove_file(bundle).unwrap();std::fs::remove_dir(base).unwrap();
 }
 #[test]fn complete_plan_removes_test_data_and_keeps_foreign_files(){
  let base=std::env::temp_dir().join(format!("nms-complete-remove-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();let program=base.join("program");let server=base.join("server");let models=base.join("models");for p in [&program,&server,&models]{std::fs::create_dir(p).unwrap()}
  std::fs::write(server.join("launcher.ps1"),b"server").unwrap();std::fs::write(models.join("model.gguf"),b"model").unwrap();std::fs::write(models.join("foreign.txt"),b"foreign").unwrap();
  let review=Review{server_roots:vec![server.to_string_lossy().into()],model_roots:vec![models.to_string_lossy().into()],profile_files:vec![]};let (plan,_)=prepare(&program,&review).unwrap();plan.remove_reviewed().unwrap();assert!(!server.join("launcher.ps1").exists());assert!(!models.join("model.gguf").exists());assert_eq!(std::fs::read(models.join("foreign.txt")).unwrap(),b"foreign");
  std::fs::remove_file(models.join("foreign.txt")).unwrap();assert!(!server.exists());for p in [&program,&models]{std::fs::remove_dir(p).unwrap()}std::fs::remove_dir(base).unwrap();
 }
 #[test]#[ignore="read-only Windows process inspection"]fn live_process_inspection(){ensure_servers_stopped(&[r"Z:\NMS-Does-Not-Exist".into()]).unwrap();}
 #[test]#[ignore="starts and stops an isolated fake gateway"]fn live_gateway_blocks_data_removal(){
  use std::process::Stdio;
  let root=std::env::temp_dir().join(format!("nms-running-fixture-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&root).unwrap();let script=root.join("network-gateway.cjs");std::fs::write(&script,"setInterval(()=>{},1000)").unwrap();
  let node=crate::test_paths::tool(r"node-v24.22.3\node-v24.22.3-win-x64\node.exe");
  let mut child=crate::background_command(node.to_str().unwrap()).arg(&script).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
  let result=ensure_servers_stopped(&[root.to_string_lossy().into()]);let _=child.kill();let _=child.wait();std::fs::remove_file(script).unwrap();std::fs::remove_dir(root).unwrap();assert!(result.unwrap_err().contains("Bitte zuerst"));
 }
 #[test]fn running_detection_is_scoped_to_the_reviewed_server(){
  let p=serde_json::json!([{ "name":"llama-server.exe","pid":10,"exe":"D:\\NMS-Fixture\\Server\\bin\\llama-server.exe","args":""},{"name":"node.exe","pid":11,"exe":"C:\\node.exe","args":"node D:\\NMS-Fixture\\Server\\network-gateway.cjs"},{"name":"node.exe","pid":12,"exe":"C:\\node.exe","args":"unrelated"}]);
  assert_eq!(running_matches(&p,&[r"D:\NMS-Fixture\Server".into()]).unwrap(),vec![10,11]);assert!(running_matches(&p,&[r"D:\Other".into()]).unwrap().is_empty());assert!(running_matches(&serde_json::json!([{"name":"node.exe","pid":1}]),&[r"D:\NMS-Fixture\Server".into()]).is_err());
 }
 #[test]fn changed_server_stops_before_any_model_is_removed(){
  let base=std::env::temp_dir().join(format!("nms-stale-plan-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();let program=base.join("program");let server=base.join("server");let models=base.join("models");for p in [&program,&server,&models]{std::fs::create_dir(p).unwrap()}std::fs::write(server.join("launcher.ps1"),b"server").unwrap();std::fs::write(models.join("model.gguf"),b"model").unwrap();
  let review=Review{server_roots:vec![server.to_string_lossy().into()],model_roots:vec![models.to_string_lossy().into()],profile_files:vec![]};let(plan,_)=prepare(&program,&review).unwrap();std::fs::write(server.join("launcher.ps1"),b"changed server").unwrap();assert!(plan.remove_reviewed().is_err());assert_eq!(std::fs::read(models.join("model.gguf")).unwrap(),b"model");std::fs::remove_file(server.join("launcher.ps1")).unwrap();std::fs::remove_file(models.join("model.gguf")).unwrap();for p in [&program,&server,&models]{std::fs::remove_dir(p).unwrap()}std::fs::remove_dir(base).unwrap();
 }
 #[test]fn server_inventory_deletes_only_the_reviewed_test_server_files(){
  let root=std::env::temp_dir().join(format!("nms-server-remove-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&root).unwrap();std::fs::create_dir(root.join("config")).unwrap();std::fs::write(root.join("launcher.ps1"),b"fixture").unwrap();std::fs::write(root.join("config/settings.json"),b"fixture").unwrap();
  let plan=inventory(&root,true).unwrap();assert_eq!(plan.files.len(),2);delete_inventory(&root,&plan,true).unwrap();assert!(!root.join("launcher.ps1").exists());assert!(!root.join("config/settings.json").exists());assert!(!root.exists());
 }
 #[test]fn refuses_a_replaced_model_directory(){
  let base=std::env::temp_dir().join(format!("nms-root-swap-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();let root=base.join("models");let moved=base.join("original");std::fs::create_dir(&root).unwrap();std::fs::write(root.join("a.gguf"),b"original").unwrap();let plan=model_inventory(&root).unwrap();std::fs::rename(&root,&moved).unwrap();std::fs::create_dir(&root).unwrap();std::fs::write(root.join("a.gguf"),b"other").unwrap();assert!(delete_models(&root,&plan).is_err());assert_eq!(std::fs::read(root.join("a.gguf")).unwrap(),b"other");assert_eq!(std::fs::read(moved.join("a.gguf")).unwrap(),b"original");std::fs::remove_file(root.join("a.gguf")).unwrap();std::fs::remove_file(moved.join("a.gguf")).unwrap();std::fs::remove_dir(root).unwrap();std::fs::remove_dir(moved).unwrap();std::fs::remove_dir(base).unwrap();
 }
 #[test]fn refuses_junction_without_touching_its_target(){
  use std::process::Stdio;
  let base=std::env::temp_dir().join(format!("nms-junction-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();let models=base.join("models");let other=base.join("other");std::fs::create_dir(&models).unwrap();std::fs::create_dir(&other).unwrap();std::fs::write(other.join("keep.gguf"),b"foreign").unwrap();let junction=models.join("junction");
  let ps=crate::self_install_cleanup::system_powershell().unwrap();let modules=ps.parent().unwrap().join("Modules");let status=crate::background_command(&ps.to_string_lossy()).args(["-NoLogo","-NoProfile","-NonInteractive","-Command","$ErrorActionPreference='Stop';New-Item -ItemType Junction -Path $env:NMS_JUNCTION -Target $env:NMS_TARGET | Out-Null"]).env("PSModulePath",modules).env("NMS_JUNCTION",&junction).env("NMS_TARGET",&other).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();assert!(status.success());
  assert!(model_inventory(&models).unwrap_err().contains("Verknüpfungen"));assert_eq!(std::fs::read(other.join("keep.gguf")).unwrap(),b"foreign");std::fs::remove_dir(junction).unwrap();std::fs::remove_file(other.join("keep.gguf")).unwrap();std::fs::remove_dir(models).unwrap();std::fs::remove_dir(other).unwrap();std::fs::remove_dir(base).unwrap();
 }
 #[test]fn rejects_overlapping_model_and_server_folders(){let base=std::env::temp_dir().join(format!("nms-overlap-{}-{}",std::process::id(),getrandom::u64().unwrap()));std::fs::create_dir(&base).unwrap();let server=base.join("server");let models=base.join("models");std::fs::create_dir(&server).unwrap();std::fs::create_dir(&models).unwrap();let nested=server.join("models");std::fs::create_dir(&nested).unwrap();assert!(disjoint_roots(&server,&nested).is_err());assert!(disjoint_roots(&server,&server).is_err());assert!(disjoint_roots(&server,&models).is_ok());std::fs::remove_dir(nested).unwrap();std::fs::remove_dir(server).unwrap();std::fs::remove_dir(models).unwrap();std::fs::remove_dir(base).unwrap();}
 #[test]
 fn preflight_rejects_broad_or_protected_roots() {
  let temp = std::env::temp_dir();
  let root = temp.join(format!("nms-data-preflight-{}-{}", std::process::id(), getrandom::u64().unwrap()));
  std::fs::create_dir(&root).unwrap();
  let windows_path = std::fs::canonicalize(&temp).unwrap();
  for protected in [&temp, &windows_path] {
   assert!(validate_test_root(&root, &[protected.as_path()]).is_err());
  }
  assert!(validate_test_root(Path::new(r"C:\"), &[]).is_err());
  assert!(validate_test_root(&root, &[]).is_ok());
  std::fs::remove_dir(root).unwrap();
 }
 #[test]fn discovery_rejects_relative_paths_and_reads_only_the_selected_installation(){let registry=RegKey::predef(HKEY_CURRENT_USER);let name=format!("Software\\NmsDataTest-{}-{}",std::process::id(),getrandom::u64().unwrap());let(parent,created)=registry.create_subkey_with_flags(&name,KEY_ALL_ACCESS).unwrap();assert_eq!(created,REG_CREATED_NEW_KEY);let(key,_)=parent.create_subkey("ab-12").unwrap();key.set_value("ServerRoots",&r#"["D:\\NMS-Fixture\\Server"]"#).unwrap();key.set_value("ModelRoots",&r#"["D:\\NMS-Fixture\\Models"]"#).unwrap();assert_eq!(load(&parent,"ab-12").unwrap().model_roots.len(),1);assert!(load(&parent,"other").is_err());key.set_value("ModelRoots",&r#"["../escape"]"#).unwrap();assert!(load(&parent,"ab-12").is_err());drop(key);parent.delete_subkey("ab-12").unwrap();drop(parent);registry.delete_subkey(name).unwrap();}
}
