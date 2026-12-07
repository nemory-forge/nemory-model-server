//! Test-only reader for an appended setup package. A checksum detects damage;
//! it is not an Authenticode signature or publisher verification.
use sha2::{Digest, Sha256};
use std::{fs, io::{Read, Seek, SeekFrom}, path::Path};
use crate::self_install::{install_stream, install_transaction, install_transaction_reporting, validate_stream, InstallTransaction, PayloadFile};

fn open_verified_embedded(path: &Path) -> Result<(fs::File, u64), String> {
    let mut bundle = LockedBundle::open_for_setup(path)?;
    bundle.verify(|_, _| {})?;
    Ok((bundle.file, bundle.length))
}

fn open_locked(path: &Path) -> Result<fs::File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ};
    // Keep the same, write/delete-denying handle from verification through
    // extraction so the package cannot be replaced between the two steps.
    fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path).map_err(|_| "Setup-Datei ist nicht lesbar oder wird gerade verändert.".into())
}

/// Keeps one write/delete-denying handle from package verification through extraction.
pub(crate) struct LockedBundle { file: fs::File, length: u64, offset: u64, expected: [u8; 32], verified: bool }
impl LockedBundle {
 pub(crate) fn open_for_setup(path: &Path) -> Result<Self, String> {
    Self::read_footer(open_locked(path)?)
 }
 fn read_footer(mut file: fs::File) -> Result<Self, String> {
    use std::os::windows::fs::MetadataExt;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 { return Err("Setup-Datei ist keine reguläre Datei.".into()); }
    let size = metadata.len();
    if size < 64 + 16 + 56 { return Err("Setup-Datei ist unvollständig.".into()); }
    file.seek(SeekFrom::Start(size - 56)).map_err(|e| e.to_string())?;
    let mut footer = [0u8; 56]; file.read_exact(&mut footer).map_err(|_| "Setup-Ende ist unvollständig.")?;
    if &footer[..8] != b"NMSSET01" { return Err("Setup-Paket fehlt.".into()); }
    let offset = u64::from_le_bytes(footer[8..16].try_into().unwrap());
    let length = u64::from_le_bytes(footer[16..24].try_into().unwrap());
    if offset < 64 || length < 16 || offset.checked_add(length) != Some(size - 56) { return Err("Ungültige Paketgrenzen.".into()); }
    Ok(Self {file, length, offset, expected:footer[24..].try_into().unwrap(), verified:false})
 }
    pub(crate) fn verify(&mut self, mut report: impl FnMut(u64, u64)) -> Result<(), String> {
        self.verified = false;
        self.rewind()?;
        report(0, self.length);
        let mut remaining = self.length;
        let mut hash = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        while remaining > 0 {
            let size = remaining.min(buf.len() as u64) as usize;
            self.file.read_exact(&mut buf[..size]).map_err(|_| "Setup-Paket ist unvollständig.")?;
            hash.update(&buf[..size]);
            remaining -= size as u64;
            report(self.length - remaining, self.length);
        }
        if hash.finalize().as_slice() != self.expected {return Err("Die Setup-Paketprüfsumme stimmt nicht.".into())}
        self.rewind()?;
        self.verified = true;
        Ok(())
    }
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        Self::from_locked_file(open_locked(path)?)
    }
    pub(crate) fn from_locked_file(file:fs::File)->Result<Self,String>{
        let mut bundle = Self::read_footer(file)?;
        bundle.verify(|_, _| {})?;
        Ok(bundle)
    }
    fn rewind(&mut self)->Result<(),String>{self.file.seek(SeekFrom::Start(self.offset)).map(|_|()).map_err(|e|e.to_string())}
    pub(crate) fn transaction(&mut self,target:&Path)->Result<InstallTransaction,String>{
        self.transaction_reporting(target, |_, _| {})
    }
    pub(crate) fn transaction_reporting(&mut self, target: &Path, report: impl FnMut(u64, u64)) -> Result<InstallTransaction,String> {
        if !self.verified { return Err("Setup-Paket wurde nicht geprüft.".into()); }
        self.rewind()?;
        install_transaction_reporting(&mut (&mut self.file).take(self.length), target, report)
    }
    pub(crate) fn extract_prerequisite(&mut self,expected:&[u8;32],output:&mut impl std::io::Write)->Result<(),String>{
        if !self.verified { return Err("Setup-Paket wurde nicht geprüft.".into()); }
        self.rewind()?;crate::self_install::extract_stream_file(&mut (&mut self.file).take(self.length),Path::new("prerequisites/WebView2Setup.exe"),expected,output)
    }
}

/// The output must already be securely created, remain protected, and be
/// discarded on failure. The expected digest must come from the native build.
pub(crate) fn extract_embedded_prerequisite(path: &Path, expected: &[u8; 32], output: &mut impl std::io::Write) -> Result<(), String> {
    let (file, length) = open_verified_embedded(path)?;
    crate::self_install::extract_stream_file(&mut file.take(length), Path::new("prerequisites/WebView2Setup.exe"), expected, output)
}
pub(crate) fn validate_embedded(path: &Path) -> Result<Vec<PayloadFile>, String> {
    let (file, length) = open_verified_embedded(path)?;
    validate_stream(&mut file.take(length))
}

pub(crate) fn install_embedded(path: &Path, target: &Path) -> Result<Vec<PayloadFile>, String> {
    let (file, length) = open_verified_embedded(path)?;
    install_stream(&mut file.take(length), target)
}

pub(crate) fn embedded_transaction(path: &Path, target: &Path) -> Result<InstallTransaction, String> {
    let (file, length) = open_verified_embedded(path)?;
    install_transaction(&mut file.take(length), target)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locked_package_survives_parent_rename_without_using_replacement() {
        let dir=std::env::temp_dir().join(format!("nms-locked-package-{}-{}",std::process::id(),getrandom::u64().unwrap()));
        let original=dir.join("original");let input=dir.join("input");fs::create_dir_all(&original).unwrap();fs::create_dir(&input).unwrap();
        fs::write(input.join("app.exe"),b"original").unwrap();let stub=dir.join("stub.exe");let mut data=vec![0;128];data[..2].copy_from_slice(b"MZ");fs::write(&stub,data).unwrap();
        let bundle=dir.join("bundle");let setup=original.join("setup.exe");
        let result=crate::background_command("python").current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer")).arg("-c").arg("import sys;from pathlib import Path;from self_package import build_bundle,join_stub_and_bundle;build_bundle(Path(sys.argv[1]),Path(sys.argv[2]));join_stub_and_bundle(Path(sys.argv[3]),Path(sys.argv[2]),Path(sys.argv[4]))").arg(&input).arg(&bundle).arg(&stub).arg(&setup).status().unwrap();assert!(result.success());
        let mut locked=LockedBundle::open(&setup).unwrap();let moved=dir.join("moved");let renamed=fs::rename(&original,&moved).is_ok();if renamed{fs::create_dir(&original).unwrap();fs::write(original.join("setup.exe"),b"replaced").unwrap();}else{assert!(fs::write(&setup,b"replaced").is_err());}
        let target=dir.join("installed");locked.transaction(&target).unwrap().commit();assert_eq!(fs::read(target.join("app.exe")).unwrap(),b"original");drop(locked);
        fs::remove_file(target.join("app.exe")).unwrap();fs::remove_dir(target).unwrap();fs::remove_file(original.join("setup.exe")).unwrap();fs::remove_dir(original).unwrap();if renamed{fs::remove_file(moved.join("setup.exe")).unwrap();fs::remove_dir(moved).unwrap();}fs::remove_file(input.join("app.exe")).unwrap();fs::remove_dir(input).unwrap();fs::remove_file(bundle).unwrap();fs::remove_file(stub).unwrap();fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn builder_and_embedded_reader_agree_and_detect_tampering() {
        let dir = std::env::temp_dir().join(format!("nms-embedded-test-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        let input = dir.join("input"); fs::create_dir_all(&input).unwrap();
        fs::write(input.join("app.exe"), b"fixture").unwrap();
        fs::create_dir(input.join("prerequisites")).unwrap();
        fs::write(input.join("prerequisites/WebView2Setup.exe"), b"fixture-webview").unwrap();
        let stub = dir.join("stub.exe"); let mut stub_data = vec![0u8; 128]; stub_data[..2].copy_from_slice(b"MZ"); fs::write(&stub, stub_data).unwrap();
        let bundle = dir.join("payload.nmspkg"); let setup = dir.join("prototype.exe");
        let status = crate::background_command("python").current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../installer"))
            .arg("-c").arg("import sys; from pathlib import Path; from self_package import build_bundle,join_stub_and_bundle; build_bundle(Path(sys.argv[1]),Path(sys.argv[2])); join_stub_and_bundle(Path(sys.argv[3]),Path(sys.argv[2]),Path(sys.argv[4]))")
            .arg(&input).arg(&bundle).arg(&stub).arg(&setup).status().unwrap();
        assert!(status.success()); assert_eq!(validate_embedded(&setup).unwrap().len(), 2);
        let expected: [u8; 32] = Sha256::digest(b"fixture-webview").into();
        let mut extracted = Vec::new();
        extract_embedded_prerequisite(&setup, &expected, &mut extracted).unwrap();
        assert_eq!(extracted, b"fixture-webview");
        assert!(extract_embedded_prerequisite(&setup, &[0; 32], &mut Vec::new()).is_err());
        let (locked, _) = open_verified_embedded(&setup).unwrap();
        assert!(fs::write(&setup, b"changed").is_err());
        drop(locked);
        let target = dir.join("test install");
        assert_eq!(install_embedded(&setup, &target).unwrap().len(), 2);
        assert_eq!(fs::read(target.join("app.exe")).unwrap(), b"fixture");
        assert!(install_embedded(&setup, &target).is_err());
        let mut bytes = fs::read(&setup).unwrap(); bytes[128 + 16] ^= 1; fs::write(&setup, bytes).unwrap();
        assert!(validate_embedded(&setup).is_err());
        let failed_target = dir.join("corrupted install");
        assert!(install_embedded(&setup, &failed_target).is_err()); assert!(!failed_target.exists());
        let actual = dunce::canonicalize(&dir).unwrap(); assert_eq!(actual.parent(), Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));
        fs::remove_dir_all(actual).unwrap();
    }
}
