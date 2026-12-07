use serde_json::{json,Value};
use std::{path::Path,os::windows::ffi::OsStrExt};
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumePathNameW};

#[tauri::command]
pub fn model_storage(model_root:String)->Result<Value,String>{
 let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner ist nicht erreichbar.".to_owned())?;
 if !root.is_dir(){return Err("Der Modellordner ist kein Verzeichnis.".into())}
 let (available,total)=free_space(&root)?;
 Ok(json!({"available":available,"total":total}))
}

pub(crate) fn free_space(path: &Path) -> Result<(u64,u64),String> {
 let wide:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();
 let mut available=0u64;let mut total=0u64;
 let ok=unsafe{GetDiskFreeSpaceExW(wide.as_ptr(),&mut available,&mut total,std::ptr::null_mut())};
 if ok==0{return Err("Freier Speicherplatz konnte nicht ermittelt werden.".into())}
 Ok((available,total))
}

pub(crate) fn volume_path(path: &Path) -> Result<String,String> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut volume = vec![0u16; 32768];
    let len = volume.len() as u32;
    if unsafe { GetVolumePathNameW(path.as_ptr(), volume.as_mut_ptr(), len) } == 0 {
        return Err("Laufwerk des Downloads konnte nicht ermittelt werden.".into());
    }
    let end = volume.iter().position(|&ch| ch == 0).unwrap_or(volume.len());
    Ok(String::from_utf16_lossy(&volume[..end]).to_lowercase())
}

#[cfg(test)]
mod tests {
    #[test]
    fn reports_available_space_for_an_existing_directory() {
        let path = std::env::temp_dir();
        assert!(!super::volume_path(&dunce::canonicalize(&path).unwrap()).unwrap().is_empty());
        let value = super::model_storage(path.to_str().unwrap().to_owned()).unwrap();
        let available = value["available"].as_u64().unwrap();
        let total = value["total"].as_u64().unwrap();
        assert!(total > 0 && available <= total);
    }
}
