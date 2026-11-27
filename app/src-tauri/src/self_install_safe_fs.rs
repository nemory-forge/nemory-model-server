//! Experimental handle-relative filesystem operations for the installer.
//! Not connected to production until installation and rollback use these end to end.
use std::{fs, io, os::windows::{ffi::OsStrExt, io::{AsRawHandle, FromRawHandle}}, path::{Component, Path}};
use windows_sys::{Wdk::{Foundation::OBJECT_ATTRIBUTES, Storage::FileSystem::{NtCreateFile, NtSetInformationFile, FILE_CREATE, FILE_OPEN, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT, FileRenameInformation}}, Win32::{Foundation::{CloseHandle, LocalFree, HANDLE, INVALID_HANDLE_VALUE, OBJ_CASE_INSENSITIVE, UNICODE_STRING}, Security::{Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1}, GetTokenInformation, PSECURITY_DESCRIPTOR, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser}, Storage::FileSystem::{CreateFileW, GetFileInformationByHandle, GetFinalPathNameByHandleW, SetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileDispositionInfo, OPEN_EXISTING}, System::{IO::IO_STATUS_BLOCK, Threading::{GetCurrentProcess, OpenProcessToken}}}};

pub(crate) struct Directory { file: fs::File }

struct Token(HANDLE);
impl Drop for Token { fn drop(&mut self) { unsafe { CloseHandle(self.0); } } }
struct LocalMemory(*mut core::ffi::c_void);
impl Drop for LocalMemory { fn drop(&mut self) { unsafe { LocalFree(self.0); } } }

fn secure_stage_descriptor() -> Result<LocalMemory, String> {
    let mut raw_token: HANDLE = std::ptr::null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw_token) } == 0 { return Err("Windows-Berechtigungen konnten nicht geprüft werden.".into()); }
    let token = Token(raw_token);
    let mut elevation = TOKEN_ELEVATION::default(); let mut required = 0u32;
    if unsafe { GetTokenInformation(token.0, TokenElevation, (&mut elevation as *mut TOKEN_ELEVATION).cast(), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut required) } == 0 { return Err("Windows-Berechtigungen konnten nicht geprüft werden.".into()); }
    let sddl = if elevation.TokenIsElevated != 0 {
        // The elevated worker and SYSTEM can write; regular users can read and run
        // installed program files, but cannot alter the staging directory.
        "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;GRGX;;;BU)".to_string()
    } else {
        // Development/per-user execution: grant only the current user and SYSTEM.
        let mut size = 0u32;
        unsafe { GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut size); }
        if size == 0 { return Err("Windows-Benutzer konnte nicht ermittelt werden.".into()); }
        let mut memory = vec![0u64; (size as usize).div_ceil(8)];
        if unsafe { GetTokenInformation(token.0, TokenUser, memory.as_mut_ptr().cast(), size, &mut size) } == 0 { return Err("Windows-Benutzer konnte nicht ermittelt werden.".into()); }
        let user = unsafe { &*(memory.as_ptr().cast::<TOKEN_USER>()) };
        let mut sid_ptr = std::ptr::null_mut();
        if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut sid_ptr) } == 0 { return Err("Windows-Benutzerkennung konnte nicht ermittelt werden.".into()); }
        let owned = LocalMemory(sid_ptr.cast()); let mut len = 0usize;
        while unsafe { *sid_ptr.add(len) } != 0 { len += 1; }
        let sid = String::from_utf16(unsafe { std::slice::from_raw_parts(sid_ptr, len) }).map_err(|_| "Ungültige Windows-Benutzerkennung.")?;
        drop(owned);
        format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})")
    };
    let wide: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(wide.as_ptr(), SDDL_REVISION_1, &mut descriptor, std::ptr::null_mut()) } == 0 { return Err("Installationsordner konnte nicht geschützt werden.".into()); }
    Ok(LocalMemory(descriptor))
}

fn single_component(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none() && !name.contains([':', '\\', '/', '\0'])
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct FileIdentity { pub(crate) volume: u32, pub(crate) high: u32, pub(crate) low: u32 }

pub(crate) fn file_identity(file: &fs::File) -> Result<FileIdentity, String> {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 { return Err(io::Error::last_os_error().to_string()); }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 { return Err("Verknüpfungen sind nicht zulässig.".into()); }
    Ok(FileIdentity { volume: info.dwVolumeSerialNumber, high: info.nFileIndexHigh, low: info.nFileIndexLow })
}

/// Mark only the object referred to by this handle for deletion. The directory
/// operation fails when files unknown to this installer are still present.
pub(crate) fn mark_delete(file: &fs::File) -> Result<(), String> {
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe { SetFileInformationByHandle(file.as_raw_handle(), FileDispositionInfo, (&disposition as *const FILE_DISPOSITION_INFO).cast(), std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32) } == 0 {
        return Err(format!("Eigene Datei oder Ordner konnte nicht entfernt werden: {}", io::Error::last_os_error()));
    }
    Ok(())
}

impl Directory {
    fn final_path(&self) -> Result<String, String> {
        let mut final_name = vec![0u16; 32768];
        let size = unsafe { GetFinalPathNameByHandleW(self.file.as_raw_handle(), final_name.as_mut_ptr(), final_name.len() as u32, 0) } as usize;
        if size == 0 || size >= final_name.len() { return Err("Zielordner konnte nicht eindeutig geprüft werden.".into()); }
        let actual = String::from_utf16(&final_name[..size]).map_err(|_| "Ungültiger Zielordner.")?;
        Ok(dunce::simplified(Path::new(&actual)).to_string_lossy().to_string())
    }

    pub(crate) fn verify_path(&self, expected: &Path) -> Result<(), String> {
        if !self.final_path()?.eq_ignore_ascii_case(&expected.to_string_lossy()) { return Err("Zielordner wurde während der Installation verschoben.".into()); }
        Ok(())
    }

    pub(crate) fn open_root(path: &Path) -> Result<Self, String> {Self::open_root_with_access(path,false)}
    pub(crate) fn open_read_root(path: &Path) -> Result<Self, String> {Self::open_root_with_access(path,true)}
    fn open_root_with_access(path:&Path, read_only:bool)->Result<Self,String>{
        let canonical = dunce::canonicalize(path).map_err(|_| "Zielverzeichnis ist nicht verfügbar.")?;
        let name: Vec<u16> = canonical.as_os_str().encode_wide().chain(Some(0)).collect();
        let handle = unsafe { CreateFileW(name.as_ptr(), if read_only {FILE_GENERIC_READ} else {FILE_GENERIC_READ | FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY | DELETE},
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, std::ptr::null(), OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, std::ptr::null_mut()) };
        if handle == INVALID_HANDLE_VALUE { return Err(format!("Zielordner kann nicht geöffnet werden: {}", io::Error::last_os_error())); }
        let file = unsafe { fs::File::from_raw_handle(handle) };
        file_identity(&file)?;
        let directory = Self { file }; directory.verify_path(&canonical)?; Ok(directory)
    }

    fn open_child(&self, name: &str, directory: bool, create: bool, protected: bool, read_only:bool) -> Result<fs::File, String> {
        if !single_component(name) { return Err("Ungültiger Dateiname.".into()); }
        let utf16: Vec<u16> = name.encode_utf16().collect();
        if utf16.len() > u16::MAX as usize / 2 { return Err("Dateiname ist zu lang.".into()); }
        let mut unicode = UNICODE_STRING { Length: (utf16.len() * 2) as u16, MaximumLength: (utf16.len() * 2) as u16, Buffer: utf16.as_ptr() as *mut u16 };
        let descriptor = if protected { Some(secure_stage_descriptor()?) } else { None };
        let attributes = OBJECT_ATTRIBUTES { Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32, RootDirectory: self.file.as_raw_handle(), ObjectName: &mut unicode, Attributes: OBJ_CASE_INSENSITIVE, SecurityDescriptor: descriptor.as_ref().map_or(std::ptr::null(), |v| v.0.cast()), SecurityQualityOfService: std::ptr::null_mut() };
        let mut status: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() }; let mut handle: HANDLE = std::ptr::null_mut();
        let desired = if directory { FILE_GENERIC_READ | FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY | DELETE } else if create { FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES | DELETE } else if read_only {FILE_GENERIC_READ} else { FILE_GENERIC_READ | DELETE };
        let options = (if directory { FILE_DIRECTORY_FILE } else { FILE_NON_DIRECTORY_FILE }) | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT;
        // Windows may require open descendants to share all access when the
        // parent is renamed. The protected stage ACL controls who may alter them.
        let sharing = if !directory && !create { FILE_SHARE_READ } else { FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE };
        let result = unsafe { NtCreateFile(&mut handle, desired, &attributes, &mut status, std::ptr::null(), 0,
            sharing, if create { FILE_CREATE } else { FILE_OPEN }, options, std::ptr::null(), 0) };
        if result < 0 { return Err(format!("Datei oder Ordner konnte nicht neu angelegt werden: {result:#x}")); }
        let file = unsafe { fs::File::from_raw_handle(handle) }; file_identity(&file)?; Ok(file)
    }
    pub(crate) fn create_directory(&self, name: &str) -> Result<Self, String> { Ok(Self { file: self.open_child(name, true, true, false,false)? }) }
    pub(crate) fn create_secure_directory(&self, name: &str) -> Result<Self, String> {
        let directory=Self { file: self.open_child(name, true, true, true,false)? };
        if crate::self_install_machine::elevated()? {
            if let Err(error)=directory.verify_privileged_owner(){let _=directory.mark_delete();return Err(error)}
        }
        Ok(directory)
    }
    pub(crate) fn verify_privileged_owner(&self)->Result<(),String>{
        use windows_sys::Win32::Security::{Authorization::{GetSecurityInfo,SE_FILE_OBJECT},CreateWellKnownSid,EqualSid,OWNER_SECURITY_INFORMATION,WinBuiltinAdministratorsSid,WinLocalSystemSid};
        let mut owner=std::ptr::null_mut();let mut descriptor=std::ptr::null_mut();
        let status=unsafe{GetSecurityInfo(self.file.as_raw_handle(),SE_FILE_OBJECT,OWNER_SECURITY_INFORMATION,&mut owner,std::ptr::null_mut(),std::ptr::null_mut(),std::ptr::null_mut(),&mut descriptor)};
        if status!=0||owner.is_null()||descriptor.is_null(){if !descriptor.is_null(){unsafe{LocalFree(descriptor.cast());}}return Err("Eigentümer des temporären Ordners konnte nicht geprüft werden.".into())}
        let _owned=LocalMemory(descriptor.cast());
        let matches=|kind|{let mut buffer=[0u32;32];let mut size=std::mem::size_of_val(&buffer) as u32;let sid=buffer.as_mut_ptr().cast();unsafe{CreateWellKnownSid(kind,std::ptr::null_mut(),sid,&mut size)!=0&&EqualSid(owner,sid)!=0}};
        if !matches(WinBuiltinAdministratorsSid)&&!matches(WinLocalSystemSid){return Err("Temporärer Ordner hat keinen geschützten Administrator-Eigentümer.".into())}Ok(())
    }
    pub(crate) fn create_file(&self, name: &str) -> Result<fs::File, String> { self.open_child(name, false, true, false,false) }
    pub(crate) fn open_directory(&self, name: &str) -> Result<Self, String> { Ok(Self { file: self.open_child(name, true, false, false,false)? }) }
    pub(crate) fn open_file(&self, name: &str) -> Result<fs::File, String> { self.open_child(name, false, false, false,false) }
    pub(crate) fn read_file(&self,name:&str)->Result<fs::File,String>{self.open_child(name,false,false,false,true)}
    pub(crate) fn identity(&self) -> Result<FileIdentity, String> { file_identity(&self.file) }
    pub(crate) fn mark_delete(&self) -> Result<(), String> { mark_delete(&self.file) }

    /// Move this already-open directory beneath `parent`; never replace a target.
    pub(crate) fn publish(&self, parent: &Directory, name: &str) -> Result<(), String> {
        if !single_component(name) { return Err("Ungültiger Zielname.".into()); }
        let name: Vec<u16> = name.encode_utf16().collect();
        let offset = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
        let bytes = (offset + (name.len() + 1) * 2).max(std::mem::size_of::<FILE_RENAME_INFORMATION>());
        let mut memory = vec![0u64; bytes.div_ceil(8)]; let info = memory.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        unsafe {
            (*info).Anonymous.ReplaceIfExists = false;
            (*info).RootDirectory = parent.file.as_raw_handle();
            (*info).FileNameLength = (name.len() * 2) as u32;
            std::ptr::copy_nonoverlapping(name.as_ptr(), (*info).FileName.as_mut_ptr(), name.len());
            let mut status: IO_STATUS_BLOCK = std::mem::zeroed();
            let result = NtSetInformationFile(self.file.as_raw_handle(), &mut status, info.cast(), bytes as u32, FileRenameInformation);
            if result < 0 { return Err(format!("Zielordner konnte nicht übernommen werden: {result:#x}")); }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn creation_and_publish_stay_with_open_directory_after_path_swap() {
        let base = std::env::temp_dir().join(format!("nms-safe-fs-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        fs::create_dir(&base).unwrap();
        let root = Directory::open_root(&base).unwrap();
        let stage = root.create_directory("stage").unwrap();
        let occupied = root.create_directory("occupied").unwrap();
        occupied.create_file("keep.txt").unwrap().write_all(b"keep").unwrap();
        assert!(stage.publish(&root, "occupied").is_err());
        fs::rename(base.join("stage"), base.join("moved")).unwrap();
        fs::create_dir(base.join("stage")).unwrap();
        stage.create_file("our-file.txt").unwrap().write_all(b"ours").unwrap();
        assert!(!base.join("stage/our-file.txt").exists());
        assert_eq!(fs::read(base.join("moved/our-file.txt")).unwrap(), b"ours");
        stage.publish(&root, "published").unwrap();
        assert_eq!(fs::read(base.join("published/our-file.txt")).unwrap(), b"ours");
        assert!(base.join("stage").is_dir()); assert_eq!(fs::read(base.join("occupied/keep.txt")).unwrap(), b"keep");
        assert!(root.create_file("../escape").is_err());
        drop(occupied); drop(stage); drop(root);
        let resolved = dunce::canonicalize(&base).unwrap(); assert_eq!(resolved.parent(), Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));
        fs::remove_dir_all(resolved).unwrap();
    }
    #[test]
    fn rollback_removes_only_our_handles_and_retains_unknown_files() {
        let base = std::env::temp_dir().join(format!("nms-safe-delete-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        fs::create_dir(&base).unwrap(); let root = Directory::open_root(&base).unwrap();
        let stage = root.create_directory("stage").unwrap();
        let mut own = stage.create_file("own.txt").unwrap(); own.write_all(b"ours").unwrap();
        fs::write(base.join("stage/user.txt"), b"keep").unwrap();
        mark_delete(&own).unwrap(); drop(own);
        assert!(!base.join("stage/own.txt").exists());
        assert!(stage.mark_delete().is_err()); drop(stage); drop(root);
        assert_eq!(fs::read(base.join("stage/user.txt")).unwrap(), b"keep");
        let resolved = dunce::canonicalize(&base).unwrap(); assert_eq!(resolved.parent(), Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));
        fs::remove_dir_all(resolved).unwrap();
    }
    #[test] #[ignore="requires Windows UAC and a separate unprivileged access probe"]
    fn elevated_stage_waits_for_unprivileged_probe(){
        use std::time::{Duration,Instant};
        assert!(crate::self_install_machine::elevated().unwrap());
        let coordination=std::env::var_os("NMS_ELEVATED_COORD").expect("Testkoordination fehlt");let coordination=Path::new(&coordination);
        let programdata=std::env::var_os("ProgramData").expect("ProgramData fehlt");let programdata=dunce::canonicalize(programdata).unwrap();
        let parent=Directory::open_root(&programdata).unwrap();let name=format!("nms-elevated-probe-{}-{}",std::process::id(),getrandom::u64().unwrap());
        let directory=parent.create_secure_directory(&name).unwrap();directory.verify_privileged_owner().unwrap();
        directory.create_file("fixture.txt").unwrap().write_all(b"fixture").unwrap();
        fs::write(coordination.join("ready.txt"),programdata.join(&name).to_string_lossy().as_bytes()).unwrap();
        let until=Instant::now()+Duration::from_secs(60);while !coordination.join("done.txt").exists()&&Instant::now()<until{std::thread::sleep(Duration::from_millis(100));}
        let file=directory.open_file("fixture.txt").unwrap();mark_delete(&file).unwrap();drop(file);directory.mark_delete().unwrap();drop(directory);drop(parent);
        assert!(coordination.join("done.txt").exists(),"Unprivilegierter Test wurde nicht abgeschlossen");
    }    #[test] #[ignore="requires explicit Windows UAC approval and creates only a temporary fixture"]
    fn elevated_stage_is_owned_by_administrators(){
        assert!(crate::self_install_machine::elevated().unwrap(),"Test benötigt ein erhöhtes Windows-Token");
        let base=std::env::temp_dir().join(format!("nms-elevated-stage-{}-{}",std::process::id(),getrandom::u64().unwrap()));
        fs::create_dir(&base).unwrap();let parent=Directory::open_root(&base).unwrap();let directory=parent.create_secure_directory("stage").unwrap();
        directory.verify_privileged_owner().unwrap();let file=directory.create_file("fixture.txt").unwrap();drop(file);
        let reopened=directory.open_file("fixture.txt").unwrap();mark_delete(&reopened).unwrap();drop(reopened);directory.mark_delete().unwrap();drop(directory);drop(parent);fs::remove_dir(base).unwrap();
    }    #[test]
    fn temporary_stage_has_protected_permissions() {
        use windows_sys::Win32::Security::{GetKernelObjectSecurity, GetSecurityDescriptorControl, DACL_SECURITY_INFORMATION, SE_DACL_PROTECTED, SECURITY_DESCRIPTOR_CONTROL};
        let base = std::env::temp_dir().join(format!("nms-secure-stage-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        fs::create_dir(&base).unwrap(); let root = Directory::open_root(&base).unwrap();
        let stage = root.create_secure_directory("stage").unwrap();
        let mut required = 0u32;
        unsafe { GetKernelObjectSecurity(stage.file.as_raw_handle(), DACL_SECURITY_INFORMATION, std::ptr::null_mut(), 0, &mut required); }
        assert!(required > 0);
        let mut data = vec![0u64; (required as usize).div_ceil(8)];
        assert_ne!(unsafe { GetKernelObjectSecurity(stage.file.as_raw_handle(), DACL_SECURITY_INFORMATION, data.as_mut_ptr().cast(), required, &mut required) }, 0);
        let mut control: SECURITY_DESCRIPTOR_CONTROL = 0; let mut revision = 0u32;
        assert_ne!(unsafe { GetSecurityDescriptorControl(data.as_mut_ptr().cast(), &mut control, &mut revision) }, 0);
        assert_ne!(control & SE_DACL_PROTECTED, 0);
        stage.create_file("test.txt").unwrap().write_all(b"fixture").unwrap();
        drop(stage); drop(root);
        let resolved = dunce::canonicalize(&base).unwrap(); assert_eq!(resolved.parent(), Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));
        fs::remove_dir_all(resolved).unwrap();
    }
    #[test]
    fn protected_stage_can_be_published() {
        let base = std::env::temp_dir().join(format!("nms-secure-publish-{}-{}", std::process::id(), getrandom::u64().unwrap()));
        fs::create_dir(&base).unwrap(); let root = Directory::open_root(&base).unwrap();
        let stage = root.create_secure_directory("stage").unwrap();
        let file = stage.create_file("inside.txt").unwrap();
        let open_result = stage.publish(&root, "published");
        drop(file);
        let result = stage.publish(&root, "published");
        drop(stage); drop(root);
        let resolved = dunce::canonicalize(&base).unwrap(); assert_eq!(resolved.parent(), Some(dunce::canonicalize(std::env::temp_dir()).unwrap().as_path()));
        fs::remove_dir_all(resolved).unwrap();
        assert!(open_result.is_err(), "Windows unexpectedly allowed moving a stage with an open child");
        assert!(result.is_ok(), "protected directory rename failed: {result:?}");
    }
}

/// Move an already opened regular file by handle. No existing destination is
/// replaced; this allows a caller to restore the original on an update error.
pub(crate) fn move_open_file(file:&fs::File,parent:&Directory,name:&str)->Result<(),String>{
 if !single_component(name){return Err("Ungültiger Dateiname.".into())}
 file_identity(file)?;
 let name:Vec<u16>=name.encode_utf16().collect();
 let offset=std::mem::offset_of!(FILE_RENAME_INFORMATION,FileName);
 let bytes=(offset+(name.len()+1)*2).max(std::mem::size_of::<FILE_RENAME_INFORMATION>());
 let mut memory=vec![0u64;bytes.div_ceil(8)];let info=memory.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
 unsafe{
  (*info).Anonymous.ReplaceIfExists=false;(*info).RootDirectory=parent.file.as_raw_handle();(*info).FileNameLength=(name.len()*2) as u32;
  std::ptr::copy_nonoverlapping(name.as_ptr(),(*info).FileName.as_mut_ptr(),name.len());
  let mut status:IO_STATUS_BLOCK=std::mem::zeroed();
  let result=NtSetInformationFile(file.as_raw_handle(),&mut status,info.cast(),bytes as u32,FileRenameInformation);
  if result<0{return Err(format!("Programmdatei konnte nicht verschoben werden: {result:#x}"))}
 }
 Ok(())
}
#[cfg(test)]
#[test]
fn update_file_move_does_not_overwrite_and_can_restore(){
 use std::io::Write;
 let root=std::env::temp_dir().join(format!("nms-update-move-{}-{}",std::process::id(),getrandom::u64().unwrap()));fs::create_dir(&root).unwrap();
 let parent=Directory::open_root(&root).unwrap();let active=parent.create_directory("active").unwrap();let backup=parent.create_directory("backup").unwrap();
 let mut old=active.create_file("app.exe").unwrap();old.write_all(b"old").unwrap();drop(old);
 let old=active.open_file("app.exe").unwrap();move_open_file(&old,&backup,"app.exe").unwrap();drop(old);
 let mut replacement=active.create_file("app.exe").unwrap();replacement.write_all(b"new").unwrap();drop(replacement);
 let previous=backup.open_file("app.exe").unwrap();assert!(move_open_file(&previous,&active,"app.exe").is_err());assert_eq!(fs::read(root.join("active/app.exe")).unwrap(),b"new");
 let current=active.open_file("app.exe").unwrap();mark_delete(&current).unwrap();drop(current);move_open_file(&previous,&active,"app.exe").unwrap();drop(previous);
 assert_eq!(fs::read(root.join("active/app.exe")).unwrap(),b"old");let file=active.open_file("app.exe").unwrap();mark_delete(&file).unwrap();drop(file);
 active.mark_delete().unwrap();backup.mark_delete().unwrap();drop(active);drop(backup);drop(parent);fs::remove_dir(root).unwrap();
}
