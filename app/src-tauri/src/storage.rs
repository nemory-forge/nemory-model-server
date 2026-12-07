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

pub(crate) fn is_solid_state(path: &Path) -> Option<bool> {
    use std::{mem::size_of, ptr::{null, null_mut}};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            GetVolumeNameForVolumeMountPointW, OPEN_EXISTING},
        System::{IO::DeviceIoControl, Ioctl::{DEVICE_SEEK_PENALTY_DESCRIPTOR,
            IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY,
            StorageDeviceSeekPenaltyProperty}},
    };
    let path = dunce::canonicalize(path).ok()?;
    let mount: Vec<u16> = volume_path(&path).ok()?.encode_utf16().chain(Some(0)).collect();
    let mut volume = [0u16; 64];
    if unsafe { GetVolumeNameForVolumeMountPointW(mount.as_ptr(), volume.as_mut_ptr(), volume.len() as u32) } == 0 {
        return None;
    }
    let end = volume.iter().position(|&character| character == 0)?;
    if end == 0 || volume[end - 1] != b'\\' as u16 { return None; }
    volume[end - 1] = 0;
    let handle = unsafe { CreateFileW(volume.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        null(), OPEN_EXISTING, 0, null_mut()) };
    if handle == INVALID_HANDLE_VALUE { return None; }
    let query = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
    // Read the BOOLEAN as a byte to avoid assuming a driver writes a Rust bool.
    let mut result = [0u8; size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>()];
    let mut received = 0;
    let ok = unsafe {
        let success = DeviceIoControl(handle, IOCTL_STORAGE_QUERY_PROPERTY, (&query as *const STORAGE_PROPERTY_QUERY).cast(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32, result.as_mut_ptr().cast(), result.len() as u32,
            &mut received, null_mut());
        CloseHandle(handle);
        success
    };
    let offset = std::mem::offset_of!(DEVICE_SEEK_PENALTY_DESCRIPTOR, IncursSeekPenalty);
    if ok == 0 || received as usize <= offset { return None; }
    match result[offset] { 0 => Some(true), 1 => Some(false), _ => None }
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
