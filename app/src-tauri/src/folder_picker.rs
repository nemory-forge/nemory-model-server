#[tauri::command]
pub async fn select_folder(window:tauri::WebviewWindow,purpose:String,initial:Option<String>,language:Option<String>)->Result<Option<String>,String>{
 let title=match (purpose.as_str(), language.as_deref().unwrap_or("de")) {
  ("server", "en") => "Choose server folder",
  ("model", "en") => "Choose model folder",
  ("install", "en") => "Choose installation folder",
  ("server", _) => "Serverordner auswählen",
  ("model", _) => "Modellordner auswählen",
  ("install", _) => "Installationsordner auswählen",
  _ => return Err("Ungültige Ordnerauswahl.".into()),
 };
 let hwnd=window.hwnd().map_err(|_|"Appfenster nicht verfügbar.")?.0 as isize;
 tauri::async_runtime::spawn_blocking(move||{
  use windows::{core::PCWSTR,Win32::{Foundation::HWND,System::Com::{CoCreateInstance,CoInitializeEx,CoTaskMemFree,CoUninitialize,CLSCTX_INPROC_SERVER,COINIT_APARTMENTTHREADED,COINIT_DISABLE_OLE1DDE},UI::Shell::{FileOpenDialog,IFileOpenDialog,IShellItem,SHCreateItemFromParsingName,FOS_FORCEFILESYSTEM,FOS_PICKFOLDERS,SIGDN_FILESYSPATH}}};
  unsafe{CoInitializeEx(None,COINIT_APARTMENTTHREADED|COINIT_DISABLE_OLE1DDE).ok().map_err(|_|"Ordnerauswahl konnte nicht initialisiert werden.")?};
  struct ComGuard;impl Drop for ComGuard{fn drop(&mut self){unsafe{CoUninitialize()}}}let _com=ComGuard;
  let dialog:IFileOpenDialog=unsafe{CoCreateInstance(&FileOpenDialog,None,CLSCTX_INPROC_SERVER)}.map_err(|_|"Ordnerauswahl konnte nicht geöffnet werden.")?;
  let title:Vec<u16>=title.encode_utf16().chain(Some(0)).collect();
  unsafe{dialog.SetOptions(dialog.GetOptions().map_err(|_|"Ordnerauswahl konnte nicht vorbereitet werden.")?|FOS_PICKFOLDERS|FOS_FORCEFILESYSTEM).map_err(|_|"Ordnerauswahl konnte nicht vorbereitet werden.")?;dialog.SetTitle(PCWSTR(title.as_ptr())).map_err(|_|"Ordnerauswahl konnte nicht vorbereitet werden.")?;}
  if let Some(initial)=initial {use std::os::windows::ffi::OsStrExt;let path=std::path::Path::new(&initial);if let Some(folder)=path.ancestors().find(|p|p.is_dir()){let wide:Vec<u16>=folder.as_os_str().encode_wide().chain(Some(0)).collect();let item:windows::core::Result<IShellItem>=unsafe{SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()),None)};if let Ok(item)=item{let _=unsafe{dialog.SetFolder(&item)};}}}
  if let Err(e)=unsafe{dialog.Show(Some(HWND(hwnd as _)))}{if e.code().0 as u32==0x800704c7{return Ok(None)}return Err("Ordnerauswahl konnte nicht angezeigt werden.".into())}
  let item=unsafe{dialog.GetResult()}.map_err(|_|"Der ausgewählte Ordner ist nicht verfügbar.")?;
  let path=unsafe{item.GetDisplayName(SIGDN_FILESYSPATH)}.map_err(|_|"Der ausgewählte Ordner ist nicht als Dateipfad verfügbar.")?;
  let result=unsafe{path.to_string()}.map_err(|_|"Der ausgewählte Ordnerpfad ist ungültig.".to_string());unsafe{CoTaskMemFree(Some(path.0 as _))};result.map(Some)
 }).await.map_err(|_|"Ordnerauswahl konnte nicht ausgeführt werden.".to_string())?
}
