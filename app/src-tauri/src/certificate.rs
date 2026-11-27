use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

fn public_certificate(root: &str) -> Result<(Vec<u8>, String), String> {
    let pem = fs::read(Path::new(root).join("security/server-cert.pem"))
        .map_err(|_| "Öffentliches Serverzertifikat nicht gefunden oder nicht lesbar.".to_string())?;
    let text=std::str::from_utf8(&pem).map_err(|_| "Zertifikatsdatei ist ungültig.")?.trim();
    let body=text.strip_prefix("-----BEGIN CERTIFICATE-----").and_then(|s|s.strip_suffix("-----END CERTIFICATE-----"))
        .ok_or("Die Datei enthält kein einzelnes öffentliches PEM-Zertifikat.")?;
    let encoded:String=body.chars().filter(|c|!c.is_ascii_whitespace()).collect();
    let der=STANDARD.decode(encoded).map_err(|_| "Zertifikat ist ungültig.")?;
    if der.is_empty() || reqwest::Certificate::from_pem(&pem).is_err(){return Err("Zertifikat ist ungültig.".into())}
    let fingerprint=Sha256::digest(&der).iter().map(|b|format!("{b:02X}")).collect();
    Ok((pem,fingerprint))
}

fn write_export(root:&str,destination:&Path,pem:&[u8])->Result<(),String>{
    let security=dunce::canonicalize(Path::new(root).join("security")).map_err(|_|"Sicherheitsverzeichnis nicht zugänglich.")?;
    let parent=destination.parent().ok_or("Ungültiger Speicherort.")?;
    let parent=dunce::canonicalize(parent).map_err(|_|"Speicherordner ist nicht zugänglich.")?;
    let is_protected=|path:&Path| {let p=path.to_string_lossy().to_lowercase();let s=security.to_string_lossy().to_lowercase();p==s||p.starts_with(&(s+"\\"))};
    if is_protected(&parent) || destination.exists() && dunce::canonicalize(destination).map(|p|is_protected(&p)).unwrap_or(true) {
        return Err("Bitte einen Speicherort außerhalb des Server-Sicherheitsverzeichnisses wählen.".into());
    }
    fs::write(destination,pem).map_err(|_|"Das Zertifikat konnte nicht gespeichert werden.".to_string())
}

#[tauri::command]
pub fn certificate_fingerprint(server_root:String)->Result<String,String>{Ok(public_certificate(&server_root)?.1)}

#[tauri::command]
pub async fn export_certificate(server_root:String,window:tauri::WebviewWindow)->Result<Option<String>,String>{
    let (pem,_)=public_certificate(&server_root)?;
    let hwnd=window.hwnd().map_err(|_|"Appfenster nicht verfügbar.")?.0 as isize;
    tauri::async_runtime::spawn_blocking(move||{
        use windows_sys::Win32::UI::Controls::Dialogs::{GetSaveFileNameW,CommDlgExtendedError,OPENFILENAMEW,OFN_NOCHANGEDIR,OFN_OVERWRITEPROMPT,OFN_PATHMUSTEXIST};
        use windows_sys::Win32::System::Com::{CoInitializeEx,CoUninitialize,COINIT_APARTMENTTHREADED,COINIT_DISABLE_OLE1DDE};
        if unsafe{CoInitializeEx(std::ptr::null(),(COINIT_APARTMENTTHREADED|COINIT_DISABLE_OLE1DDE) as u32)}<0{return Err("Speicherdialog konnte nicht initialisiert werden.".into())}
        struct ComGuard;impl Drop for ComGuard{fn drop(&mut self){unsafe{CoUninitialize()}}}let _com=ComGuard;
        let wide=|s:&str|->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()};
        let mut filename=vec![0u16;32768];let default=wide("NMS-Zertifikat.pem");filename[..default.len()].copy_from_slice(&default);
        let filter:Vec<u16>="PEM-Zertifikat (*.pem)\0*.pem\0Alle Dateien (*.*)\0*.*\0\0".encode_utf16().collect();
        let title=wide("Öffentliches NMS-Zertifikat speichern");let ext=wide("pem");
        let mut dialog=OPENFILENAMEW{lStructSize:std::mem::size_of::<OPENFILENAMEW>() as u32,hwndOwner:hwnd as _,lpstrFilter:filter.as_ptr(),nFilterIndex:1,lpstrFile:filename.as_mut_ptr(),nMaxFile:filename.len() as u32,lpstrTitle:title.as_ptr(),lpstrDefExt:ext.as_ptr(),Flags:OFN_NOCHANGEDIR|OFN_OVERWRITEPROMPT|OFN_PATHMUSTEXIST,..Default::default()};
        if unsafe{GetSaveFileNameW(&mut dialog)}==0 {let error=unsafe{CommDlgExtendedError()};return if error==0{Ok(None)}else{Err(format!("Speicherdialog konnte nicht geöffnet werden ({error})."))}}
        let len=filename.iter().position(|&c|c==0).unwrap_or(filename.len());
        let destination=std::path::PathBuf::from(std::ffi::OsString::from_wide(&filename[..len]));
        write_export(&server_root,&destination,&pem)?;Ok(Some(destination.to_string_lossy().into_owned()))
    }).await.map_err(|_|"Zertifikatexport konnte nicht ausgeführt werden.".to_string())?
}
use std::os::windows::ffi::OsStringExt;

#[cfg(test)] mod tests{
 use super::*;
 #[test] fn exports_only_public_certificate_and_protects_security_directory(){
  let root=std::env::temp_dir().join(format!("nms-cert-{}",std::process::id()));let sec=root.join("security");fs::create_dir_all(&sec).unwrap();
  let original=include_bytes!("../tests/fixtures/test-public-certificate.pem").to_vec();fs::write(sec.join("server-cert.pem"),&original).unwrap();
  let (pem,hash)=public_certificate(root.to_str().unwrap()).unwrap();assert_eq!(hash,"90C2A4F3687F8D199A862CB937445F233CF6234F327765B9B962E27CA92BC18F");assert_eq!(pem,original);
  assert!(write_export(root.to_str().unwrap(),&sec.join("server-key.pem"),&pem).is_err());
  let output=root.join("NMS-Zertifikat.pem");write_export(root.to_str().unwrap(),&output,&pem).unwrap();assert_eq!(fs::read(output).unwrap(),pem);
  fs::write(sec.join("server-cert.pem"),b"-----BEGIN CERTIFICATE-----\nINVALID\n-----END CERTIFICATE-----\n-----BEGIN PRIVATE KEY-----\n").unwrap();assert!(public_certificate(root.to_str().unwrap()).is_err());fs::remove_dir_all(root).unwrap();
 }
}
