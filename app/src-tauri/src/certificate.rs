use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{fs, io::ErrorKind, net::Ipv4Addr, os::windows::fs::MetadataExt, path::{Path, PathBuf}};

pub(crate) struct CertificateRenewal {
    security: PathBuf,
    stage: PathBuf,
    installed: [bool; 2],
    keep_backup: bool,
}

impl CertificateRenewal {
    const FILES: [&'static str; 2] = ["server-cert.pem", "server-key.pem"];

    pub(crate) fn prepare(root: &Path, ip: Ipv4Addr) -> Result<Self, String> {
        let security = root.join("security");
        let folder = fs::symlink_metadata(&security)
            .map_err(|_| "Sicherheitsverzeichnis nicht zugänglich.")?;
        if !folder.is_dir() || folder.file_attributes() & 0x400 != 0 {
            return Err("Sicherheitsverzeichnis nicht zugänglich.".into());
        }
        for name in Self::FILES {
            match fs::symlink_metadata(security.join(name)) {
                Ok(info) if info.is_file() && info.file_attributes() & 0x400 == 0 => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                _ => return Err("Vorhandene Zertifikatsdateien sind nicht zugänglich.".into()),
            }
        }
        let token = getrandom::u64().map_err(|_| "Zertifikat konnte nicht vorbereitet werden.")?;
        let stage = security.join(format!(".nms-cert-{token:016x}"));
        fs::create_dir(&stage).map_err(|_| "Zertifikat konnte nicht vorbereitet werden.")?;
        let result = Self { security, stage, installed: [false; 2], keep_backup: false };
        crate::provisioning::private_directory(&result.stage)?;
        let (cert, key) = crate::provisioning::generate_certificate(ip)?;
        fs::write(result.stage.join(Self::FILES[0]), cert)
            .and_then(|_| fs::write(result.stage.join(Self::FILES[1]), key))
            .map_err(|_| "Zertifikat konnte nicht vorbereitet werden.")?;
        Ok(result)
    }

    fn backup(&self, name: &str) -> PathBuf {
        self.stage.join(format!("{name}.previous"))
    }

    pub(crate) fn install(&mut self) -> Result<(), String> {
        for (index, name) in Self::FILES.into_iter().enumerate() {
            let target = self.security.join(name);
            match fs::rename(&target, self.backup(name)) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err("Vorhandene Zertifikatsdateien konnten nicht gesichert werden.".into()),
            }
            fs::rename(self.stage.join(name), target)
                .map_err(|_| "Das neue Zertifikat konnte nicht übernommen werden.".to_string())?;
            self.installed[index] = true;
        }
        Ok(())
    }

    pub(crate) fn restore(&mut self) -> Result<(), String> {
        let mut failed = false;
        for (index, name) in Self::FILES.into_iter().enumerate() {
            let target = self.security.join(name);
            let backup = self.backup(name);
            let restored = match fs::rename(&backup, &target) {
                Err(error) if error.kind() == ErrorKind::NotFound && self.installed[index] => {
                    fs::remove_file(target)
                }
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                outcome => outcome,
            };
            failed |= restored.is_err();
        }
        self.keep_backup = failed;
        if failed { return Err("Die vorherigen Zertifikatsdateien konnten nicht wiederhergestellt werden.".into()); }
        Ok(())
    }
}

impl Drop for CertificateRenewal {
    fn drop(&mut self) {
        if self.keep_backup {
            return;
        }
        for name in Self::FILES {
            let _ = fs::remove_file(self.stage.join(name));
            let _ = fs::remove_file(self.backup(name));
        }
        let _ = fs::remove_dir(&self.stage);
    }
}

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
    #[test]
    fn prepares_public_certificate_and_restores_the_pair_after_a_partial_install() {
        let root = std::env::temp_dir().join(format!("nms-cert-renewal-test-{}",
            getrandom::u64().unwrap()));
        let security = root.join("security");
        fs::create_dir_all(&security).unwrap();
        let cert = security.join("server-cert.pem");
        let key = security.join("server-key.pem");
        fs::write(&cert, "old certificate").unwrap();
        fs::write(&key, "old key").unwrap();

        let ip = "192.0.2.23".parse().unwrap();
        let mut renewal = CertificateRenewal::prepare(&root, ip).unwrap();
        fs::remove_file(renewal.stage.join("server-key.pem")).unwrap();
        assert!(renewal.install().is_err());
        renewal.restore().unwrap();
        assert_eq!(fs::read_to_string(&cert).unwrap(), "old certificate");
        assert_eq!(fs::read_to_string(&key).unwrap(), "old key");
        drop(renewal);

        fs::remove_file(&cert).unwrap();
        fs::remove_file(&key).unwrap();
        let mut renewal = CertificateRenewal::prepare(&root, ip).unwrap();
        renewal.install().unwrap();
        assert!(public_certificate(root.to_str().unwrap()).is_ok());
        assert!(fs::read_to_string(&key).unwrap().contains("PRIVATE KEY"));
        drop(renewal);
        assert_eq!(fs::read_dir(&security).unwrap().count(), 2);
        fs::remove_file(cert).unwrap();
        fs::remove_file(key).unwrap();
        fs::remove_dir(security).unwrap();
        fs::remove_dir(root).unwrap();
    }

 #[test] fn exports_only_public_certificate_and_protects_security_directory(){
  let root=std::env::temp_dir().join(format!("nms-cert-{}",std::process::id()));let sec=root.join("security");fs::create_dir_all(&sec).unwrap();
  let original=include_bytes!("../tests/fixtures/test-public-certificate.pem").to_vec();fs::write(sec.join("server-cert.pem"),&original).unwrap();
  let (pem,hash)=public_certificate(root.to_str().unwrap()).unwrap();assert_eq!(hash,"90C2A4F3687F8D199A862CB937445F233CF6234F327765B9B962E27CA92BC18F");assert_eq!(pem,original);
  assert!(write_export(root.to_str().unwrap(),&sec.join("server-key.pem"),&pem).is_err());
  let output=root.join("NMS-Zertifikat.pem");write_export(root.to_str().unwrap(),&output,&pem).unwrap();assert_eq!(fs::read(output).unwrap(),pem);
  fs::write(sec.join("server-cert.pem"),b"-----BEGIN CERTIFICATE-----\nINVALID\n-----END CERTIFICATE-----\n-----BEGIN PRIVATE KEY-----\n").unwrap();assert!(public_certificate(root.to_str().unwrap()).is_err());fs::remove_dir_all(root).unwrap();
 }
}
