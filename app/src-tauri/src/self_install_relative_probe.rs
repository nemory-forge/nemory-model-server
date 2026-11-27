//! Test-only experiment with a single-component file open relative to a directory
//! handle. It does not yet implement secure creation, renaming, or deletion.
#[cfg(test)]
mod tests {
    use std::{fs, io::{Read, Write}, os::windows::{ffi::OsStrExt, io::FromRawHandle}, path::{Component, Path}};
    use windows_sys::Win32::{Foundation::{HANDLE, INVALID_HANDLE_VALUE, OBJ_CASE_INSENSITIVE, UNICODE_STRING}, Storage::FileSystem::{CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ADD_FILE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING}, System::IO::IO_STATUS_BLOCK};
    use windows_sys::Wdk::{Foundation::OBJECT_ATTRIBUTES, Storage::FileSystem::{NtCreateFile, FILE_CREATE, FILE_OPEN, FILE_NON_DIRECTORY_FILE, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT}};

    fn file_child(root: HANDLE, name: &str, create: bool) -> Result<fs::File, String> {
        let mut parts = Path::new(name).components();
        if !matches!(parts.next(), Some(Component::Normal(_))) || parts.next().is_some() || name.contains([':', '\\', '/']) { return Err("Nur ein regulärer Dateiname ist zulässig.".into()); }
        let utf16: Vec<u16> = name.encode_utf16().collect();
        if utf16.len() > u16::MAX as usize / 2 { return Err("Dateiname ist zu lang.".into()); }
        let mut unicode = UNICODE_STRING { Length: (utf16.len() * 2) as u16, MaximumLength: (utf16.len() * 2) as u16, Buffer: utf16.as_ptr() as *mut u16 };
        let attributes = OBJECT_ATTRIBUTES { Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32, RootDirectory: root, ObjectName: &mut unicode, Attributes: OBJ_CASE_INSENSITIVE, SecurityDescriptor: std::ptr::null_mut(), SecurityQualityOfService: std::ptr::null_mut() };
        let mut status: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() }; let mut handle: HANDLE = std::ptr::null_mut();
        let result = unsafe { NtCreateFile(&mut handle, if create { FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES } else { FILE_GENERIC_READ }, &attributes, &mut status, std::ptr::null(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, if create { FILE_CREATE } else { FILE_OPEN }, FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT, std::ptr::null(), 0) };
        if result < 0 { return Err(format!("Datei konnte nicht relativ geöffnet werden: {result:#x}")); }
        let file = unsafe { fs::File::from_raw_handle(handle) };
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 { return Err("Verknüpfte Datei ist nicht zulässig.".into()); }
        Ok(file)
    }

    #[test]
    fn relative_open_uses_original_directory_after_path_replacement() {
        let base = std::env::temp_dir().join(format!("nms-relative-probe-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        let original = base.join("original"); let moved = base.join("moved");
        fs::create_dir_all(&original).unwrap(); fs::write(original.join("sample.txt"), b"original").unwrap();
        let original = dunce::canonicalize(&original).unwrap(); let base = dunce::canonicalize(&base).unwrap();
        assert_eq!(original.parent(), Some(base.as_path())); assert_eq!(moved.parent(), Some(base.as_path()));
        let name: Vec<u16> = original.as_os_str().encode_wide().chain(Some(0)).collect();
        let handle = unsafe { CreateFileW(name.as_ptr(), FILE_GENERIC_READ | FILE_ADD_FILE, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, std::ptr::null_mut()) };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        fs::rename(&original, &moved).unwrap(); fs::create_dir(&original).unwrap(); fs::write(original.join("sample.txt"), b"replacement").unwrap();
        let mut file = file_child(handle, "sample.txt", false).unwrap(); let mut data = Vec::new(); file.read_to_end(&mut data).unwrap(); assert_eq!(data, b"original");
        assert!(file_child(handle, "../original/sample.txt", false).is_err());
        let mut created = file_child(handle, "new.bin", true).unwrap(); created.write_all(b"new").unwrap(); drop(created);
        assert_eq!(fs::read(moved.join("new.bin")).unwrap(), b"new");
        assert!(!original.join("new.bin").exists());
        assert!(file_child(handle, "new.bin", true).is_err());
        drop(file); unsafe { windows_sys::Win32::Foundation::CloseHandle(handle); }
        assert_eq!(base.parent(), Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn publish_directory_by_handle_never_overwrites_existing_target() {
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_ADD_SUBDIRECTORY};
        use windows_sys::Wdk::Storage::FileSystem::{NtSetInformationFile, FILE_RENAME_INFORMATION, FileRenameInformation};
        fn open_dir(path: &Path, extra: u32) -> fs::File {
            let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            let handle = unsafe { CreateFileW(name.as_ptr(), FILE_GENERIC_READ | extra, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, std::ptr::null_mut()) };
            assert_ne!(handle, INVALID_HANDLE_VALUE);
            unsafe { fs::File::from_raw_handle(handle) }
        }
        fn rename(source: &fs::File, parent: &fs::File, destination: &str) -> std::io::Result<()> {
            let name: Vec<u16> = destination.encode_utf16().collect();
            let offset = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
            let bytes = (offset + (name.len() + 1) * 2).max(std::mem::size_of::<FILE_RENAME_INFORMATION>());
            let mut memory = vec![0u64; bytes.div_ceil(8)];
            let info = memory.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
            unsafe {
                (*info).Anonymous.ReplaceIfExists = false;
                (*info).RootDirectory = parent.as_raw_handle();
                (*info).FileNameLength = (name.len() * 2) as u32;
                std::ptr::copy_nonoverlapping(name.as_ptr(), (*info).FileName.as_mut_ptr(), name.len());
                let mut status: IO_STATUS_BLOCK = std::mem::zeroed();
                let result = NtSetInformationFile(source.as_raw_handle(), &mut status, info.cast(), bytes as u32, FileRenameInformation);
                if result < 0 { return Err(std::io::Error::other(format!("NTSTATUS {result:#x}"))); }
            }
            Ok(())
        }
        let base = std::env::temp_dir().join(format!("nms-publish-probe-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        let stage = base.join("stage"); let occupied = base.join("occupied"); let published = base.join("published");
        fs::create_dir_all(&stage).unwrap(); fs::create_dir(&occupied).unwrap(); fs::write(occupied.join("keep"), b"keep").unwrap();
        let root = open_dir(&base, FILE_ADD_SUBDIRECTORY); let source = open_dir(&stage, DELETE);
        let collision = rename(&source, &root, "occupied");
        let result = rename(&source, &root, "published");
        drop(source); drop(root);
        let preserved = fs::read(occupied.join("keep")).unwrap(); let moved = published.is_dir();
        let resolved = dunce::canonicalize(&base).unwrap(); assert_eq!(resolved.parent(), Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path())); fs::remove_dir_all(resolved).unwrap();
        assert!(collision.is_err()); assert_eq!(preserved, b"keep");
        assert!(result.is_ok() && moved, "handle-relative directory rename did not succeed: {result:?}");
    }
}
