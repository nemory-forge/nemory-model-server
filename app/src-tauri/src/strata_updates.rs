//! Installs only artifacts authorized by Strata's signed Windows release feed.
use crate::runtime_updates::{Asset, RuntimeComponent, RuntimeProgress, save_download};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{fs, path::{Path, PathBuf}, time::Duration};

const RELEASE: &str = "https://github.com/Niko1221/Strata/releases/latest/download/";
const KEY_ID: &str = "5d1bc23abbeffd0d";
const PUBLIC_KEY: &str = "KjnXZB0T1r3dmBNot8h+c4rTicRtllg1LH9fUlTw4ZY=";
const RECORD: &str = "nms-strata-active.json";
const WINDOWS: &str = "windows-x86_64";
const MIN_SEQUENCE: u64 = 149;

#[derive(Clone, Deserialize)]
struct Package {
    platform: String,
    format: String,
    sha256: String,
    size: u64,
    url: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    backend: String,
    #[serde(default)]
    variant: String,
    #[serde(default)]
    shape: String,
    #[serde(default)]
    archs: Vec<String>,
    #[serde(default)]
    min_driver: serde_json::Value,
    manifest_sha256: Option<String>,
}

#[derive(Deserialize)]
struct Component {
    #[serde(default)]
    version: String,
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Feed {
    schema_version: u32,
    sequence: u64,
    channel: String,
    expires_at: Option<String>,
    control: Component,
    engine: Component,
    shape_engines: Component,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Installed {
    sequence: u64,
    generation: String,
    pub(crate) control_version: String,
    engine_version: String,
    qwen4_version: String,
    engine_entry: String,
    qwen4_entry: String,
    #[serde(default)]
    glimmer_version: Option<String>,
    #[serde(default)]
    glimmer_entry: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StrataUpdate {
    sequence: u64,
    control_version: String,
    engine_version: String,
    qwen4_version: String,
    glimmer_version: Option<String>,
    update_available: bool,
    installed: bool,
    repair_required: bool,
}

fn server(input: &str) -> Result<PathBuf, String> {
    let path = Path::new(input);
    if !path.is_absolute() || !path.join("launcher.ps1").is_file() {
        return Err("Der Serverordner ist ungültig.".into());
    }
    dunce::canonicalize(path).map_err(|_| "Der Serverordner ist nicht lesbar.".into())
}

pub(crate) fn installed(strata: &Path) -> Option<Installed> {
    let bytes = fs::read(strata.join(RECORD)).ok()?;
    let record: Installed = serde_json::from_slice(&bytes).ok()?;
    record.generation.starts_with("version-")
        .then_some(record.generation.as_bytes())
        .filter(|name| name.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-'))?;
    Some(record)
}

pub(crate) fn control_dir(strata: &Path) -> PathBuf {
    installed(strata).map_or_else(|| strata.join("control"), |record|
        strata.join("managed").join(record.generation).join("control"))
}

pub(crate) fn component_dir(strata: &Path) -> PathBuf {
    installed(strata).map_or_else(|| strata.join("components"), |record|
        strata.join("managed").join(record.generation).join("components"))
}

impl Installed {
    pub(crate) fn qwen4_at_least(&self, minimum_patch: u64) -> bool {
        semver::Version::parse(self.qwen4_version.trim_start_matches('v'))
            .is_ok_and(|version| version >= semver::Version::new(0, 1, minimum_patch))
    }

    pub(crate) fn ready(&self, strata: &Path) -> bool {
        let control = strata.join("managed").join(&self.generation).join("control");
        let version = fs::read_to_string(control.join("VERSION")).ok();
        if !version.is_some_and(|version| version.trim().trim_start_matches('v') == self.control_version.trim_start_matches('v'))
            || !["python/python.exe", "serve/server.py", "strata.py", "setup.py"].iter().all(|path| control.join(path).is_file()) {
            return false;
        }
        let components = control.with_file_name("components");
        component_ready(&components.join("engine/managed"), "strata-engine", &self.engine_entry, &self.engine_version)
            && component_ready(&components.join("shapes/q4_lite/engine/managed"), "strata-q4-lite", &self.qwen4_entry, &self.qwen4_version)
            && match (&self.glimmer_entry, &self.glimmer_version) {
                (Some(entry), Some(version)) => component_ready(
                    &components.join("shapes/glimmer/engine/managed"), "strata-glimmer", entry, version),
                (None, None) => true,
                _ => false,
            }
    }

    pub(crate) fn glimmer_ready(&self, strata: &Path) -> bool {
        let folder = strata.join("managed").join(&self.generation).join("components/shapes/glimmer/engine/managed");
        self.glimmer_entry.as_deref().zip(self.glimmer_version.as_deref())
            .is_some_and(|(entry, version)| component_ready(&folder, "strata-glimmer", entry, version))
    }
}

fn component_ready(folder: &Path, id: &str, entry: &str, version: &str) -> bool {
    let manifest = fs::read(folder.join("engine-component.json")).ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    manifest.is_some_and(|manifest| {
        manifest["id"] == id && manifest["entrypoint"] == entry && manifest["version"] == version
            && manifest["platform"] == WINDOWS && manifest["backend"] == "cuda"
            && manifest["files"].as_array().is_some_and(|files| {
                listed_engine_entry(entry, files) && files.iter().all(|file| file["path"].as_str().is_some_and(|path| {
                    crate::hub::safe_path(path).is_ok() && fs::metadata(folder.join(path))
                        .is_ok_and(|metadata| metadata.is_file() && Some(metadata.len()) == file["bytes"].as_u64())
                }))
            })
    })
}

fn verify_signature(bytes: &[u8], signature: &[u8], key: &[u8]) -> Result<(), String> {
    let envelope: serde_json::Value = serde_json::from_slice(signature).map_err(|_| "Strata-Signaturdatei ist ungültig.")?;
    let value = envelope["value"].as_str().filter(|_| envelope["alg"] == "ed25519" && envelope["key_id"] == KEY_ID)
        .and_then(|value| STANDARD.decode(value).ok()).ok_or("Strata-Signaturschlüssel ist unbekannt.")?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(bytes, &value).map_err(|_| "Die Signatur der Strata-Release-Quelle ist ungültig.".into())
}

fn validate_feed(bytes: &[u8], signature: &[u8], last_sequence: u64, now: time::OffsetDateTime) -> Result<Feed, String> {
    let key = STANDARD.decode(PUBLIC_KEY).expect("fixed Strata public key");
    verify_signature(bytes, signature, &key)?;
    let feed: Feed = serde_json::from_slice(bytes).map_err(|_| "Strata-Release-Quelle hat ein unbekanntes Format.")?;
    if feed.schema_version != 1 || feed.channel != "stable" || feed.sequence < last_sequence.max(MIN_SEQUENCE) {
        return Err("Strata-Release-Quelle ist veraltet oder hat ein unbekanntes Format.".into());
    }
    if let Some(expires) = &feed.expires_at {
        let expires = time::OffsetDateTime::parse(expires, &time::format_description::well_known::Rfc3339)
            .map_err(|_| "Strata-Release-Quelle hat ein ungültiges Ablaufdatum.")?;
        if expires <= now { return Err("Strata-Release-Quelle ist abgelaufen.".into()); }
    }
    Ok(feed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};

    #[test]
    fn strata_signature_binds_the_original_release_bytes() {
        let key = Ed25519KeyPair::from_seed_unchecked(&[7;32]).unwrap();
        let payload = br#"{"sequence": 149}"#;
        let signature = serde_json::to_vec(&serde_json::json!({"alg":"ed25519","key_id":KEY_ID,"value":STANDARD.encode(key.sign(payload).as_ref())})).unwrap();
        assert!(verify_signature(payload, &signature, key.public_key().as_ref()).is_ok());
        assert!(verify_signature(br#"{"sequence": 150}"#, &signature, key.public_key().as_ref()).is_err());
        assert!(verify_signature(payload, &signature, &[0;32]).is_err());
    }

    #[test]
    fn strata_packages_are_restricted_to_the_official_release_and_safe_archive_paths() {
        assert!(release_url("strata-feed.json").is_ok());
        assert!(release_url("https://github.com/Niko1221/Strata/releases/download/v0.2.29/archive.zip").is_ok());
        assert!(release_url("https://github.com/other/Strata/releases/download/v1/archive.zip").is_err());
        assert!(safe_member("../elsewhere.exe").is_err());
        assert!(safe_member("C:/elsewhere.exe").is_err());
        assert!(safe_member("engine/strata.exe").is_ok());
    }

    #[test]
    fn strata_glimmer_is_optional_and_selected_for_compatible_cuda_drivers() {
        let package = |shape:&str, variant:&str, minimum:&str| serde_json::json!({
            "platform":WINDOWS, "format":"tar.gz", "size":1, "url":"engine.tar.gz",
            "backend":"cuda", "archs":["sm_89"], "shape":shape, "version":"0.1.99",
            "variant":variant, "min_driver":{"nvidia":minimum}, "sha256":"a".repeat(64),
            "manifest_sha256":"b".repeat(64)
        });
        let feed: Feed = serde_json::from_value(serde_json::json!({
            "schema_version":1, "channel":"stable", "sequence":173,
            "control":{"version":"0.1.99","packages":[{"platform":WINDOWS,"format":"zip","size":1,
                "url":"control.zip","sha256":"c".repeat(64)}]},
            "engine":{"packages":[package("","cuda12","525.00")]},
            "shape_engines":{"packages":[package("q4_lite","cuda12","525.00"),
                package("glimmer","cuda12","575.51"),package("glimmer","cuda13","580.65")]}
        })).unwrap();
        let driver = |version| numeric_version(version).unwrap();
        assert!(packages(&feed,"sm_89",&driver("574.00")).unwrap().glimmer.is_none());
        assert_eq!(packages(&feed,"sm_89",&driver("575.69")).unwrap().glimmer.unwrap().variant,"cuda12");
        assert_eq!(packages(&feed,"sm_89",&driver("621.47")).unwrap().glimmer.unwrap().variant,"cuda13");
        let legacy: Installed = serde_json::from_value(serde_json::json!({"sequence":173,
            "generation":"version-173-0000000000000001","controlVersion":"0.1.99",
            "engineVersion":"0.1.99","qwen4Version":"0.1.99","engineEntry":"strata.exe","qwen4Entry":"strata.exe"
        })).unwrap();
        assert!(legacy.glimmer_version.is_none());
    }

    #[test]
    fn strata_installation_requires_both_engines_and_their_manifest_files() {
        let directory = std::env::temp_dir().join(format!("nms-strata-repair-{:016x}",getrandom::u64().unwrap()));
        fs::create_dir(&directory).unwrap();
        let _cleanup = Staging(directory.clone(),false);
        let record = Installed {
            sequence:149,generation:"version-149-0000000000000001".into(),control_version:"0.1.75.2".into(),
            engine_version:"0.1.84".into(),qwen4_version:"0.1.84".into(),
            engine_entry:"strata.exe".into(),qwen4_entry:"strata.exe".into(),
            glimmer_version:None,glimmer_entry:None,
        };
        fs::write(directory.join(RECORD),serde_json::to_vec(&record).unwrap()).unwrap();
        let root = directory.join("managed").join(&record.generation);
        let control = root.join("control");
        for path in ["python/python.exe","serve/server.py","strata.py","setup.py","VERSION"] {
            let file = control.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file,b"0.1.75.2\n").unwrap();
        }
        for (path, id, entry, version) in [("engine/managed","strata-engine",&record.engine_entry,&record.engine_version),
            ("shapes/q4_lite/engine/managed","strata-q4-lite",&record.qwen4_entry,&record.qwen4_version)] {
            let folder = root.join("components").join(path);
            fs::create_dir_all(&folder).unwrap();
            let manifest = serde_json::json!({"id":id,"backend":"cuda","version":version,"platform":WINDOWS,"entrypoint":entry,
                "files":[{"path":entry,"bytes":4},{"path":"support.dll","bytes":5}]});
            fs::write(folder.join("engine-component.json"),serde_json::to_vec(&manifest).unwrap()).unwrap();
            fs::write(folder.join(entry),b"test").unwrap();
            fs::write(folder.join("support.dll"),b"image").unwrap();
        }
        assert!(record.ready(&directory));
        fs::write(root.join("components/shapes/q4_lite/engine/managed/support.dll"), b"x").unwrap();
        assert!(!record.ready(&directory));
        assert_eq!(installed(&directory).unwrap().sequence,149);
    }

    #[test]
    fn strata_qwen4_update_verifies_the_declared_engine_entry() {
        use sha2::{Digest, Sha256};
        let checksum = |bytes: &[u8]| Sha256::digest(bytes).iter()
            .map(|byte| format!("{byte:02x}")).collect::<String>();

        let directory = std::env::temp_dir().join(format!("nms-strata-entry-{:016x}", getrandom::u64().unwrap()));
        fs::create_dir(&directory).unwrap();
        let _cleanup = Staging(directory.clone(), false);
        let engine = b"engine";
        fs::write(directory.join("strata.exe"), engine).unwrap();
        let manifest = serde_json::json!({
            "id": "strata-q4-lite", "backend": "cuda", "version": "0.1.84", "platform": WINDOWS,
            "entrypoint": "strata.exe",
            "files": [{"path": "strata.exe", "bytes": engine.len(), "sha256": checksum(engine)}]
        });
        let package = |manifest: &serde_json::Value| {
            let bytes = serde_json::to_vec(manifest).unwrap();
            fs::write(directory.join("engine-component.json"), &bytes).unwrap();
            serde_json::from_value::<Package>(serde_json::json!({
                "platform": WINDOWS, "format": "tar.gz", "sha256": "", "size": 0, "url": "",
                "backend": "cuda", "version": "0.1.84", "shape": "q4_lite",
                "manifest_sha256": checksum(&bytes)
            })).unwrap()
        };
        assert_eq!(engine_entry(&directory, &package(&manifest)).unwrap(), "strata.exe");

        fs::write(directory.join("strata.exe"), b"broken").unwrap();
        assert!(engine_entry(&directory, &package(&manifest)).is_err());

        let mut missing_entry = manifest;
        missing_entry["entrypoint"] = serde_json::json!("unlisted.exe");
        assert!(engine_entry(&directory, &package(&missing_entry)).unwrap_err()
            .contains("nicht in der geprüften Dateiliste"));
    }

    #[test]
    #[ignore="requires a saved copy of the signed upstream Strata release and Control archive"]
    fn strata_official_feed_authenticates_the_cached_windows_control_archive() {
        let folder = PathBuf::from(std::env::var_os("NMS_STRATA_FEED_FIXTURE").unwrap());
        let bytes = fs::read(folder.join("strata-feed.json")).unwrap();
        let signature = fs::read(folder.join("strata-feed.json.sig")).unwrap();
        // Check a historical snapshot at the time it was collected.
        let now = time::Date::from_calendar_date(2026,time::Month::December,12).unwrap().midnight().assume_utc();
        let feed = validate_feed(&bytes,&signature,0,now).unwrap();
        let control = packages(&feed,"sm_89",&numeric_version("600.00").unwrap()).unwrap().control;
        let archive = folder.join(&control.url);
        assert_eq!(fs::metadata(&archive).unwrap().len(),control.size);
        crate::hub::verify_checksum(&archive,&control.sha256).unwrap();
    }

    #[test]
    #[ignore = "downloads the signed runtime into an isolated fixture without starting the server or an engine"]
    fn strata_installs_glimmer_from_the_signed_feed_without_starting() {
        let root = PathBuf::from(std::env::var_os("NMS_STRATA_INSTALL_TEST_ROOT").unwrap());
        assert_eq!(fs::read_to_string(root.join("launcher.ps1")).unwrap().trim(),"exit 1",
            "use an isolated installer fixture");
        let root = root.to_str().unwrap();
        let expected = std::env::var("NMS_STRATA_INSTALL_TEST_SEQUENCE").unwrap().parse::<u64>().unwrap();
        tauri::async_runtime::block_on(async {
            let offer = check_strata_update(root.to_owned()).await.unwrap();
            assert_eq!(offer.sequence,expected);
            assert!(offer.glimmer_version.is_some(), "CUDA driver or GPU does not match the signed Glimmer package");
            let result = install(root,offer.sequence, |_| {}).await.unwrap();
            assert!(!result.update_available);
            let directory = Path::new(root).join("strata");
            let installed = installed(&directory).unwrap();
            assert!(installed.ready(&directory));
            assert!(installed.glimmer_ready(&directory));
        });
    }
}

fn release_url(value: &str) -> Result<reqwest::Url, String> {
    let url = if value.starts_with("https://") {
        reqwest::Url::parse(value)
    } else {
        crate::hub::safe_path(value)?;
        reqwest::Url::parse(&format!("{RELEASE}{value}"))
    }.map_err(|_| "Ungültige Adresse des Strata-Pakets.")?;
    if url.host_str() != Some("github.com") || !url.path().starts_with("/Niko1221/Strata/releases/")
        || url.port().is_some() || !url.username().is_empty() || url.password().is_some()
        || url.query().is_some() || url.fragment().is_some() {
        return Err("Das Strata-Paket liegt außerhalb der offiziellen Release-Quelle.".into());
    }
    Ok(url)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().user_agent("Nemory-Model-Server")
        .https_only(true).connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(45))
        .redirect(reqwest::redirect::Policy::custom(|request| {
            if request.previous().len() < 5
                && matches!(request.url().host_str(), Some("github.com" | "release-assets.githubusercontent.com" | "objects.githubusercontent.com")) {
                request.follow()
            } else {
                request.error("unexpected Strata release redirect")
            }
        })).build().map_err(|_| "Netzwerk konnte nicht initialisiert werden.".into())
}

async fn release_file(client: &reqwest::Client, name: &str, limit: usize) -> Result<Vec<u8>, String> {
    let mut response = client.get(release_url(name)?).send().await
        .map_err(|_| "Die Strata-Release-Quelle ist nicht erreichbar.")?;
    if !response.status().is_success() {
        return Err(format!("Strata-Release-Quelle meldet HTTP {}.", response.status().as_u16()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "Strata-Release-Quelle konnte nicht gelesen werden.")? {
        if chunk.len() > limit.saturating_sub(bytes.len()) {
            return Err("Strata-Release-Datei überschreitet die erwartete Größe.".into());
        }
        bytes.extend(chunk);
    }
    Ok(bytes)
}

async fn feed(client: &reqwest::Client, installed: Option<&Installed>) -> Result<Feed, String> {
    let bytes = release_file(client, "strata-feed.json", 2 * 1024 * 1024).await?;
    let signature = release_file(client, "strata-feed.json.sig", 4096).await?;
    validate_feed(&bytes, &signature, installed.map_or(0, |row| row.sequence), time::OffsetDateTime::now_utc())
}

fn numeric_version(value: &str) -> Option<Vec<u32>> {
    let mut parsed: Vec<u32> = value.split('.').map(str::parse).collect::<Result<_, _>>().ok()?;
    if !(2..=4).contains(&parsed.len()) { return None; }
    parsed.resize(4, 0);
    Some(parsed)
}

fn gpu() -> Result<(String, Vec<u32>), String> {
    let smi = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows-Verzeichnis fehlt.")?)
        .join("System32/nvidia-smi.exe");
    let output = crate::background_command(&smi.to_string_lossy())
        .args(["--query-gpu=index,compute_cap,driver_version", "--format=csv,noheader,nounits"])
        .output().map_err(|_| "Strata benötigt eine NVIDIA-GPU mit CUDA.")?;
    let rows = String::from_utf8_lossy(&output.stdout);
    let columns: Vec<_> = rows.trim().split(',').map(str::trim).collect();
    if !output.status.success() || rows.lines().count() != 1 || columns.len() != 3 || columns[0] != "0" {
        return Err("Strata benötigt in dieser Version genau eine erkennbare NVIDIA-GPU.".into());
    }
    let (major, minor) = columns[1].split_once('.').filter(|(a, b)| a.parse::<u8>().is_ok() && b.parse::<u8>().is_ok())
        .ok_or("CUDA-Architektur konnte nicht ermittelt werden.")?;
    let driver = numeric_version(columns[2]).ok_or("NVIDIA-Treiberversion konnte nicht ermittelt werden.")?;
    Ok((format!("sm_{major}{minor}"), driver))
}

fn digest_ok(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

struct Packages<'a> {
    control: &'a Package,
    base: &'a Package,
    qwen4: &'a Package,
    glimmer: Option<&'a Package>,
}

fn packages<'a>(feed: &'a Feed, arch: &str, driver: &[u32]) -> Result<Packages<'a>, String> {
    let control = feed.control.packages.iter().find(|row| row.platform == WINDOWS && row.format == "zip")
        .ok_or("Kein Strata-Control-Paket für Windows x64 verfügbar.")?;
    let select = |component: &'a Component, shape: &str| component.packages.iter().filter(|row| {
        row.platform == WINDOWS && row.format == "tar.gz" && row.backend == "cuda" && row.shape == shape
            && row.archs.iter().any(|entry| entry == arch)
            && row.min_driver["nvidia"].as_str().and_then(numeric_version).is_some_and(|minimum| minimum.as_slice() <= driver)
            && row.manifest_sha256.as_deref().is_some_and(digest_ok)
    }).filter_map(|row| Some((numeric_version(&row.version)?, row.variant.as_str(), row)))
        .max_by(|a,b| (&a.0,a.1).cmp(&(&b.0,b.1))).map(|(_,_,row)| row);
    let base = select(&feed.engine, "").ok_or("Keine passende Strata-CUDA-Engine für diesen Treiber und diese GPU.")?;
    let qwen4 = select(&feed.shape_engines, "q4_lite").ok_or("Keine passende Qwen4-Engine für diesen Treiber und diese GPU.")?;
    let glimmer = select(&feed.shape_engines, "glimmer");
    Ok(Packages { control, base, qwen4, glimmer })
}

fn offer(feed: &Feed, selected: &Packages<'_>, current: Option<&Installed>, strata: &Path) -> StrataUpdate {
    let repair_required = current.is_some_and(|current| !current.ready(strata));
    let glimmer_version = selected.glimmer.map(|package| package.version.clone());
    let update_available = repair_required || current.is_none_or(|current| {
        current.control_version != feed.control.version || current.engine_version != selected.base.version
            || current.qwen4_version != selected.qwen4.version
            || glimmer_version.as_ref().is_some_and(|version| current.glimmer_version.as_ref() != Some(version))
    });
    StrataUpdate { sequence: feed.sequence, control_version: feed.control.version.clone(),
        engine_version: selected.base.version.clone(), qwen4_version: selected.qwen4.version.clone(), glimmer_version,
        installed: current.is_some(),
        repair_required,
        update_available }
}

#[tauri::command]
pub async fn check_strata_update(server_root: String) -> Result<StrataUpdate, String> {
    let root = server(&server_root)?;
    let directory = root.join("strata");
    let current = installed(&directory);
    let (arch, driver) = tauri::async_runtime::spawn_blocking(gpu).await.map_err(|_| "CUDA-Prüfung fehlgeschlagen.")??;
    let feed = feed(&client()?, current.as_ref()).await?;
    Ok(offer(&feed, &packages(&feed, &arch, &driver)?, current.as_ref(), &directory))
}

struct Staging(PathBuf, bool);
impl Drop for Staging {
    fn drop(&mut self) {
        if !self.1 { let _ = fs::remove_dir_all(&self.0); }
    }
}

fn safe_member(name: &str) -> Result<&str, String> {
    let name = name.strip_prefix("./").unwrap_or(name).trim_end_matches('/');
    if !name.is_empty() { crate::hub::safe_path(name)?; }
    Ok(name)
}

fn extract(archive: &Path, folder: &Path) -> Result<(), String> {
    let tar = PathBuf::from(std::env::var_os("SystemRoot").ok_or("Windows-Verzeichnis fehlt.")?).join("System32/tar.exe");
    let run = |args: &[&str]| crate::background_command(&tar.to_string_lossy())
        .args(args).arg(archive).output().map_err(|_| "Das Strata-Archiv konnte nicht gelesen werden.".to_owned());
    let names = run(&["-tf"])?;
    let types = run(&["-tvf"])?;
    if !names.status.success() || !types.status.success() { return Err("Ungültiges Strata-Archiv.".into()); }
    let names = std::str::from_utf8(&names.stdout).map_err(|_| "Dateinamen im Strata-Archiv sind nicht lesbar.")?;
    let types = std::str::from_utf8(&types.stdout).map_err(|_| "Dateiliste im Strata-Archiv ist nicht lesbar.")?;
    let mut unique = std::collections::HashSet::new();
    if names.lines().count() != types.lines().count() || types.lines().any(|line| !line.starts_with(['-', 'd'])) {
        return Err("Das Strata-Archiv enthält unzulässige Dateitypen oder Verknüpfungen.".into());
    }
    for member in names.lines() {
        let entry = safe_member(member)?;
        if !entry.is_empty() && !unique.insert(entry.to_ascii_lowercase()) {
            return Err("Doppelte Dateinamen im Strata-Archiv.".into());
        }
    }
    fs::create_dir(folder).map_err(|_| "Strata-Zielordner konnte nicht angelegt werden.")?;
    let result = crate::background_command(&tar.to_string_lossy()).arg("-xf").arg(archive).arg("-C").arg(folder).output()
        .map_err(|_| "Strata-Archiv konnte nicht entpackt werden.")?;
    if !result.status.success() { return Err("Strata-Archiv konnte nicht vollständig entpackt werden.".into()); }
    Ok(())
}

fn listed_engine_entry(entry: &str, files: &[serde_json::Value]) -> bool {
    entry.ends_with(".exe") && files.iter().any(|file| {
        file["path"] == entry && file["bytes"].as_u64().is_some_and(|size| size > 0)
    })
}

fn engine_entry(folder: &Path, pkg: &Package) -> Result<String, String> {
    let manifest = folder.join("engine-component.json");
    crate::hub::verify_checksum(&manifest, pkg.manifest_sha256.as_deref().ok_or("Engine-Prüfsumme fehlt.")?)?;
    let data: serde_json::Value = serde_json::from_slice(&fs::read(manifest).map_err(|_| "Engine-Manifest fehlt.")?)
        .map_err(|_| "Strata-Engine-Manifest ungültig.")?;
    let component = match pkg.shape.as_str() {
        "" => "strata-engine",
        "q4_lite" => "strata-q4-lite",
        "glimmer" => "strata-glimmer",
        _ => return Err("Diese Strata-Engine wird nicht verwaltet.".into()),
    };
    if data["backend"] != "cuda" || data["version"] != pkg.version || data["platform"] != WINDOWS || data["id"] != component {
        return Err("Strata-Engine entspricht nicht der angebotenen Windows-CUDA-Version.".into());
    }
    let entry = data["entrypoint"].as_str().ok_or("Strata-Engine-Programm fehlt.")?;
    let files = data["files"].as_array().ok_or("Strata-Engine-Dateiliste fehlt.")?;
    if !listed_engine_entry(entry, files) {
        return Err("Strata-Engine-Programm ist nicht in der geprüften Dateiliste.".into());
    }
    for file in files {
        let path = file["path"].as_str().ok_or("Ungültige Strata-Engine-Datei.")?;
        let hash = file["sha256"].as_str().filter(|value| digest_ok(value)).ok_or("Engine-Dateiprüfsumme fehlt.")?;
        crate::hub::safe_path(path)?;
        let file_path = folder.join(path);
        if !fs::metadata(&file_path).is_ok_and(|meta|meta.is_file() && Some(meta.len()) == file["bytes"].as_u64()) {
            return Err("Strata-Engine-Dateigröße stimmt nicht mit dem Manifest überein.".into());
        }
        crate::hub::verify_checksum(&file_path, hash)?;
    }
    Ok(entry.to_owned())
}

#[tauri::command]
pub async fn install_strata_update(server_root: String, expected_sequence: u64, on_progress: tauri::ipc::Channel<RuntimeProgress>) -> Result<StrataUpdate, String> {
    install(&server_root, expected_sequence, |event| { let _ = on_progress.send(event); }).await
}

pub(crate) async fn install(server_root: &str, expected_sequence: u64, report: impl Fn(RuntimeProgress)) -> Result<StrataUpdate, String> {
    let _operation = crate::OperationGuard::acquire()?;
    report(RuntimeProgress::Checking);
    let directory = server(server_root)?.join("strata");
    let current = installed(&directory);
    let client = client()?;
    let (arch, driver) = tauri::async_runtime::spawn_blocking(gpu).await.map_err(|_| "CUDA-Prüfung fehlgeschlagen.")??;
    let feed = feed(&client, current.as_ref()).await?;
    let selected = packages(&feed, &arch, &driver)?;
    let mut result = offer(&feed, &selected, current.as_ref(), &directory);
    if expected_sequence != result.sequence { return Err("Das Strata-Angebot hat sich geändert. Bitte erneut auf Updates prüfen.".into()); }
    if !result.update_available { return Ok(result); }
    let generation = format!("version-{}-{:016x}", result.sequence, getrandom::u64().map_err(|_| "Strata-Arbeitsordner konnte nicht angelegt werden.")?);
    let root = directory.join("managed");
    fs::create_dir_all(&root).map_err(|_| "Strata-Arbeitsordner konnte nicht angelegt werden.")?;
    let mut staging = Staging(root.join(&generation), false);
    fs::create_dir(&staging.0).map_err(|_| "Strata-Arbeitsordner konnte nicht angelegt werden.")?;
    let mut entries = std::collections::HashMap::new();
    let required = [
        ("control", "control", selected.control),
        ("engine", "components/engine/managed", selected.base),
        ("qwen4", "components/shapes/q4_lite/engine/managed", selected.qwen4),
    ];
    let packages = required.into_iter().chain(selected.glimmer.map(|pkg| ("glimmer", "components/shapes/glimmer/engine/managed", pkg)));
    let total_bytes = packages.clone().map(|(_, _, pkg)| pkg.size).sum();
    let mut previous_bytes = 0;
    for (name, relative, pkg) in packages {
        if !(1..=4*1024*1024*1024).contains(&pkg.size) || !digest_ok(&pkg.sha256) {
            return Err("Ungültige Angaben zum Strata-Paket.".into());
        }
        let archive = staging.0.join(format!("{name}.{}", pkg.format));
        let response = client.get(release_url(&pkg.url)?).send().await.map_err(|_| "Strata-Download fehlgeschlagen.")?;
        if !response.status().is_success() { return Err(format!("Strata-Download meldet HTTP {}.", response.status().as_u16())); }
        let asset = Asset { name: name.into(), size: pkg.size, sha256: pkg.sha256.clone() };
        report(RuntimeProgress::Downloading { component: RuntimeComponent::Strata, downloaded_bytes: previous_bytes, total_bytes });
        save_download(response, &asset, &archive, |bytes| report(RuntimeProgress::Downloading {
            component: RuntimeComponent::Strata, downloaded_bytes: previous_bytes + bytes, total_bytes,
        })).await?;
        previous_bytes += pkg.size;
        report(RuntimeProgress::Preparing);
        let folder = staging.0.join(relative);
        fs::create_dir_all(folder.parent().unwrap()).map_err(|_| "Strata-Komponentenordner konnte nicht angelegt werden.")?;
        let package = pkg.clone();
        let entry = tauri::async_runtime::spawn_blocking(move || {
            extract(&archive, &folder)?;
            fs::remove_file(archive).map_err(|_| "Temporäres Strata-Archiv konnte nicht entfernt werden.")?;
            if name == "control" {
                if !folder.join("python/python.exe").is_file() || !folder.join("serve/server.py").is_file()
                    || !folder.join("strata.py").is_file() {
                    return Err("Strata-Control-Paket ist unvollständig.".into());
                }
                return Ok(String::new());
            }
            engine_entry(&folder, &package)
        }).await.map_err(|_| "Strata-Paketprüfung fehlgeschlagen.")??;
        entries.insert(name, entry);
    }
    let record = Installed { sequence: result.sequence, generation,
        control_version: result.control_version.clone(), engine_version: result.engine_version.clone(),
        qwen4_version: result.qwen4_version.clone(), engine_entry: entries.remove("engine").ok_or("Strata-Engine-Programm fehlt.")?,
        qwen4_entry: entries.remove("qwen4").ok_or("Strata-Qwen4-Engine-Programm fehlt.")?,
        glimmer_version: result.glimmer_version.clone(), glimmer_entry: entries.remove("glimmer") };
    if !record.ready(&directory) { return Err("Die neue Strata-Installation ist unvollständig.".into()); }
    let pointer = directory.join(RECORD);
    report(RuntimeProgress::Installing);
    let data = serde_json::to_vec(&record).map_err(|_| "Strata-Installationsstand konnte nicht gespeichert werden.")?;
    match fs::read(&pointer) {
        Ok(old) => crate::bulk_planner::commit_config(&pointer, &old, &data)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let pending = staging.0.join("install.json");
            fs::write(&pending, data).map_err(|_| "Strata-Installationsstand konnte nicht gespeichert werden.")?;
            fs::hard_link(pending, pointer).map_err(|_| "Strata-Installation konnte nicht aktiviert werden.")?;
        }
        Err(_) => return Err("Strata-Installationsstand ist nicht lesbar.".into()),
    }
    staging.1 = true;
    result.update_available = false;
    result.installed = true;
    result.repair_required = false;
    Ok(result)
}
