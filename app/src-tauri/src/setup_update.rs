use crate::{app_updates, self_install_machine::{self, UNINSTALL_NAME}, self_install_registry};
use semver::Version;
use std::{io::Read, path::{Path, PathBuf}, time::Duration};
use winreg::{enums::{KEY_READ, KEY_WRITE}, RegKey};

const SIGNATURE_LIMIT: usize = 16_384;
const PACKAGE_NAME: &str = "nemory-model-server_x64-setup.exe";
const RELEASES: &str = if cfg!(feature = "local-update-test") {
    "http://127.0.0.1:49381/releases"
} else {
    "https://nemory.bityou.de/nms/releases"
};
const MISSING_SIGNATURE: &str = "Für diese Setup-Version ist keine Update-Signatur verfügbar.";

#[derive(Clone, PartialEq)]
pub(crate) struct RegisteredSetup {
    pub target: PathBuf,
    pub version: Version,
}

pub(crate) fn find(parent: &RegKey) -> Result<Option<RegisteredSetup>, String> {
    let key = match parent.open_subkey_with_flags(UNINSTALL_NAME, KEY_READ) {
        Ok(key) => key,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Der Windows-Installationseintrag ist nicht lesbar.".into()),
    };
    let target = PathBuf::from(key.get_value::<String, _>("InstallLocation")
        .map_err(|_| "Der registrierte Installationsordner fehlt.")?);
    if !target.is_absolute() { return Err("Der registrierte Installationsordner ist ungültig.".into()); }
    self_install_registry::check_ownership_read_only(parent, UNINSTALL_NAME, &target)?;
    let version = Version::parse(&key.get_value::<String, _>("DisplayVersion").map_err(|_| "Installierte Version fehlt.")?)
        .map_err(|_| "Installierte Version ist ungültig.")?;
    Ok(Some(RegisteredSetup { target, version }))
}

pub(crate) fn version() -> Result<Version, String> {
    Version::parse(app_updates::build_version()).map_err(|_| "Die Setup-Version ist ungültig.".into())
}

fn signature_text(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text.len() < SIGNATURE_LIMIT && text.bytes().all(|byte|
        byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'+' | b'='))).then(|| text.to_owned())
}

async fn bounded_response(mut response: reqwest::Response, limit: usize) -> Option<Vec<u8>> {
    if !response.status().is_success() || response.content_length().is_some_and(|size| size > limit as u64) {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > limit { return None; }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}

fn manifest_signature(body: &[u8], version: &Version, package_url: &str) -> Option<String> {
    let manifest: serde_json::Value = serde_json::from_slice(body).ok()?;
    let manifest_version = manifest.get("version")?.as_str()?.trim_start_matches('v');
    if Version::parse(manifest_version).ok().as_ref() != Some(version) { return None; }
    let windows = manifest.pointer("/platforms/windows-x86_64")?;
    if windows.get("url")?.as_str()? != package_url { return None; }
    signature_text(windows.get("signature")?.as_str()?)
}

async fn server_signature(client: &reqwest::Client, releases: &str, feed: &str, version: &Version) -> Option<String> {
    let package_url = format!("{releases}/{version}/{PACKAGE_NAME}");
    if let Ok(response) = client.get(format!("{package_url}.sig")).send().await {
        if let Some(signature) = bounded_response(response, SIGNATURE_LIMIT).await
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| signature_text(&text)) {
            return Some(signature);
        }
    }
    let response = client.get(feed).send().await.ok()?;
    manifest_signature(&bounded_response(response, 65_536).await?, version, &package_url)
}

fn local_signature(source: &Path) -> Option<String> {
    let extension = source.extension()?.to_str()?;
    let mut text = String::new();
    std::fs::File::open(source.with_extension(format!("{extension}.sig"))).ok()?
        .take(SIGNATURE_LIMIT as u64).read_to_string(&mut text).ok()?;
    if text.len() >= SIGNATURE_LIMIT { return None; }
    signature_text(&text)
}

pub(crate) async fn signature(source: &Path, version: &Version) -> Result<String, String> {
    let client = reqwest::Client::builder().user_agent("Nemory-Model-Server/setup-update")
        .timeout(Duration::from_secs(12)).redirect(reqwest::redirect::Policy::none()).build()
        .map_err(|_| "Updateprüfung konnte nicht vorbereitet werden.")?;
    server_signature(&client, RELEASES, app_updates::ENDPOINT, version).await
        .or_else(|| local_signature(source)).ok_or_else(|| MISSING_SIGNATURE.into())
}

pub(crate) fn perform(
    source: &Path, installed: &RegisteredSetup, version: &Version, signature: &str,
    report: impl FnMut(crate::self_install_progress::SetupProgress),
) -> Result<(), String> {
    let Some(_request_guard) = crate::uninstall_instance_guard(&installed.target.join(".nms-setup-request"))? else {
        return Err("Ein Setup-Update läuft bereits.".into());
    };
    let parent = self_install_machine::uninstall_parent()?;
    if find(&parent)?.as_ref() != Some(installed) {
        return Err("Die installierte Version hat sich geändert. Bitte öffne das Setup erneut.".into());
    }
    self_install_machine::verify_installation(&installed.target)?;
    crate::self_installer_wizard::ensure_installed_app_stopped(&installed.target)?;
    let key = parent.open_subkey_with_flags(UNINSTALL_NAME, KEY_READ | KEY_WRITE)
        .map_err(|_| "Windows-Installationseintrag fehlt.")?;
    // The setup is already elevated. The registered uninstaller independently
    // verifies the package with its installed update key before replacing files.
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|_| "Temporäre Datei konnte nicht vorbereitet werden.")?;
    let id: String = random.iter().map(|value| format!("{value:02x}")).collect();
    crate::update_worker::start_update(source, signature, &version.to_string(), std::process::id(),
        &id, &key, &installed.target, self_install_machine::stage_setup_update_helper, report)?;
    crate::update_worker::wait_for_setup_result(&key, &id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latest_manifest_must_match_version_and_package() {
        let version = Version::new(1, 0, 20);
        let url = "https://nemory.bityou.de/nms/releases/1.0.20/nemory-model-server_x64-setup.exe";
        let manifest = |number: &str, address: &str| serde_json::json!({
            "version": number,
            "platforms":{"windows-x86_64":{"url":address,"signature":"YWJjZA=="}}
        }).to_string();
        assert_eq!(manifest_signature(manifest("1.0.20",url).as_bytes(),&version,url).as_deref(),Some("YWJjZA=="));
        assert!(manifest_signature(manifest("1.0.21",url).as_bytes(),&version,url).is_none());
        assert!(manifest_signature(manifest("1.0.20","https://example.com/other.exe").as_bytes(),&version,url).is_none());
        assert!(signature_text(&"A".repeat(SIGNATURE_LIMIT)).is_none());
        assert!(signature_text("<html>404</html>").is_none());
    }
}
