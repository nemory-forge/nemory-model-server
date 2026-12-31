fn main() {
    println!("cargo:rerun-if-env-changed=NMS_REGISTRY_PUBLIC_KEY");
    if std::env::var_os("CARGO_FEATURE_SELF_INSTALLER").is_some() {
        let manifest = include_str!("self-installer.manifest");
        let windows = tauri_build::WindowsAttributes::new().app_manifest(manifest);
        tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows)).expect("Installer manifest");
    } else {
        tauri_build::build();
    }
}
