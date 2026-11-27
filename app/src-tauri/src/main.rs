// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(feature = "self-installer"))]
fn main() {
    #[cfg(feature="local-update-test")]
    if let Some(version)=std::env::args().nth(1).and_then(|arg|arg.strip_prefix("--nms-local-test-update=").map(str::to_owned)){
        let result=app_lib::test_app_update(version);
        if let Err(error)=&result{eprintln!("{error}");}
        std::process::exit(if result.is_ok(){0}else{1});
    }
    let mut args=std::env::args_os();
    if args.any(|a|a=="--nms-setup-wizard"){
        if let Some(source)=std::env::args_os().find_map(|a|a.to_str().and_then(|s|s.strip_prefix("--nms-installer-source=")).map(std::path::PathBuf::from)){app_lib::installer_wizard::run(source,None);return}
        std::process::exit(1);
    }
    let uninstall=std::env::args_os().any(|a|a=="--nms-uninstall-wizard");
    if uninstall{let source=std::env::args_os().find_map(|a|a.to_str().and_then(|s|s.strip_prefix("--nms-uninstaller-source=")).map(std::path::PathBuf::from));let installed=std::env::args_os().find_map(|a|a.to_str().and_then(|s|s.strip_prefix("--nms-installed-dir=")).map(std::path::PathBuf::from));if let (Some(source),Some(installed))=(source,installed){app_lib::installer_wizard::run(source,Some(installed));return}std::process::exit(1);}
    if let Some(_guard)=app_lib::acquire_single_instance(){app_lib::run()}
}

// This is a distinct setup binary, never the regular app executable. Windows
// requires elevation before starting it, via self-installer.manifest.
#[cfg(feature = "self-installer")]
fn main() {
    app_lib::self_installer_entry();
}
