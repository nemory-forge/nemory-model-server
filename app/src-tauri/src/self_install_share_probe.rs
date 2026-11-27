//! Isolated experiment: does a second process respect a directory share lock?
//! This module is not used by the application or installer.
#[cfg(test)]
mod tests {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
    use windows_sys::Win32::{Foundation::{CloseHandle, INVALID_HANDLE_VALUE}, Storage::FileSystem::{CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING}};

    #[test]
    #[ignore = "diagnostic: this attempted directory guard is known to fail on the development PC"]
    fn check_directory_rename_from_separate_process() {
        let base = std::env::temp_dir().join(format!("nms-share-probe-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        std::fs::create_dir(&base).unwrap();
        let parent = dunce::canonicalize(base.parent().unwrap()).unwrap();
        let resolved = dunce::canonicalize(&base).unwrap(); assert_eq!(resolved.parent(), Some(parent.as_path()));
        let moved = parent.join(format!("nms-share-moved-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        assert!(!moved.exists()); assert_eq!(moved.parent(), Some(parent.as_path()));
        let wide: Vec<u16> = OsStr::new(&resolved).encode_wide().chain(Some(0)).collect();
        let handle = unsafe { CreateFileW(wide.as_ptr(), FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, std::ptr::null_mut()) };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        let code = "$ErrorActionPreference='Stop';try { Move-Item -LiteralPath $env:NMS_SHARE_SOURCE -Destination $env:NMS_SHARE_TARGET -ErrorAction Stop; exit 0 } catch { exit 5 }";
        let outcome = crate::background_command("powershell.exe").args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", code])
            .env("NMS_SHARE_SOURCE", &resolved).env("NMS_SHARE_TARGET", &moved).status().unwrap();
        unsafe { CloseHandle(handle); }
        let did_move = moved.exists();
        if did_move { std::fs::remove_dir(&moved).unwrap(); } else { std::fs::remove_dir(&resolved).unwrap(); }
        assert!(!did_move && !outcome.success(), "A second process could rename the directory despite the open handle; this guard is unsafe");
    }
}
