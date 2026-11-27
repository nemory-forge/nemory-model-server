use std::path::Path;
use winreg::{RegKey, enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY}};

pub const INSTALL_REGISTRY_PARENT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
pub const INSTALL_REGISTRY_NAME: &str = if cfg!(feature = "local-update-test") {
    match option_env!("NMS_TEST_INSTALL_REGISTRY_NAME") {
        Some(name) => name,
        None => "NemoryModelServer.UpdateTest",
    }
} else {
    "NemoryModelServer.SelfInstall"
};

pub fn from_installation(target: &Path) -> Option<&'static str> {
    let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(
        format!("{INSTALL_REGISTRY_PARENT}\\{INSTALL_REGISTRY_NAME}"),
        KEY_READ | KEY_WOW64_64KEY,
    ).ok()?;
    let owner: String = key.get_value("NmsOwner").ok()?;
    let location: String = key.get_value("InstallLocation").ok()?;
    if owner != "Nemory Model Server self-installer v1"
        || dunce::canonicalize(location).ok()? != dunce::canonicalize(target).ok()? {
        return None;
    }
    match key.get_value::<String, _>("NmsLanguage").ok()?.as_str() {
        "de" => Some("de"),
        "en" => Some("en"),
        _ => None,
    }
}

pub fn windows_language() -> &'static str {
    let lang = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    if lang & 0x03ff == 0x07 { "de" } else { "en" }
}

#[cfg(feature = "self-installer")]
pub fn diagnostic(message: &str, language: &str) -> String {
    use std::{collections::HashMap, sync::OnceLock};
    if language == "de" { return message.to_owned(); }
    static TRANSLATIONS: OnceLock<HashMap<String, String>> = OnceLock::new();
    let translated = TRANSLATIONS.get_or_init(|| {
        serde_json::from_str(include_str!("../../src/diagnostics.en.json"))
            .expect("installer diagnostic translations must be valid JSON")
    });
    if let Some(text) = translated.get(message) { return text.clone(); }
    if let Some((context, details)) = message.split_once(": ") {
        if let Some(text) = translated.get(&format!("{context}:")) {
            return format!("{text} {details}");
        }
    }
    format!("Setup could not complete this operation. Technical details: {message}")
}

#[cfg(feature = "local-update-test")]
pub fn test_browser_args() -> Option<String> {
    let port: u16 = std::env::var("NMS_TEST_WEBVIEW_PORT").ok()?.parse().ok()?;
    (port >= 1024).then(|| format!("--remote-debugging-address=127.0.0.1 --remote-debugging-port={port}"))
}
