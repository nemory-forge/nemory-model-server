//! Checks and installs official Windows x64 CUDA and Vulkan runtime packages.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::ipc::Channel;

const RELEASES: &str = "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=50";
const CUDA_ARCHIVE: &str = "cudart-llama-bin-win-cuda-12.4-x64.zip";
const CUDA_FILES: [&str; 3] = ["cudart64_12.dll", "cublas64_12.dll", "cublasLt64_12.dll"];
const CUDA_RECORD: &str = ".nms-cuda-update.json";
const BACKUP: &str = ".nms-runtime-backup";
const BUILTIN_CUDA_DIGEST: &str = "8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6";
const BUILTIN_CUDA_HASHES: [&str; 3] = [
    "d28e42265da7462162a54da6b7a99ea4fa2caf8139d862bb500db875d0b32dfc",
    "e40202fe4223c1cd2d2dce7beec59e1ed61c7801bd827309183be9b50e358f4c",
    "2a896460bef60ed57ef32b0875812f355a6984e671d638bb632f5e8c1d7a831f",
];
const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Clone, Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Debug)]
pub(crate) struct Asset {
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

#[derive(Debug)]
struct Release {
    build: u64,
    prerelease: bool,
    llama: Asset,
    cuda: Asset,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeComponent {
    Llama,
    Cuda,
    Vulkan,
    Strata,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RuntimeProgress {
    Checking,
    Downloading {
        component: RuntimeComponent,
        downloaded_bytes: u64,
        total_bytes: u64,
    },
    Preparing,
    Installing,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    runtime_missing: bool,
    current_build: Option<u64>,
    latest_build: u64,
    update_available: Option<bool>,
    cuda_update_available: bool,
    cuda_digest: String,
    is_prerelease: bool,
    vulkan: Option<VulkanStatus>,
}

#[derive(Deserialize, Serialize)]
struct CudaRecord {
    archive: String,
    hashes: [String; 3],
}

#[derive(Debug)]
struct VulkanRelease {
    build: u64,
    prerelease: bool,
    archive: Asset,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VulkanStatus {
    runtime_missing: bool,
    current_build: Option<u64>,
    latest_build: u64,
    update_available: bool,
    digest: String,
    is_prerelease: bool,
}

fn release_asset(release: &GitHubRelease, name: &str) -> Option<Asset> {
    let asset = release.assets.iter().find(|asset| asset.name == name)?;
    let digest = asset.digest.as_deref()?.strip_prefix("sha256:")?;
    (digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())
        && (1..=MAX_ARCHIVE_BYTES).contains(&asset.size)).then(|| Asset {
            name: name.to_owned(),
            size: asset.size,
            sha256: digest.to_ascii_lowercase(),
        })
}

fn select_vulkan(releases: &[GitHubRelease]) -> Result<VulkanRelease, String> {
    releases.iter().filter(|release| !release.draft).filter_map(|release| {
        let build = release.tag_name.strip_prefix('b')?.parse::<u64>().ok()?;
        if release.tag_name != format!("b{build}") { return None; }
        let archive = release_asset(release, &format!("llama-b{build}-bin-win-vulkan-x64.zip"))?;
        Some(VulkanRelease { build, prerelease: release.prerelease, archive })
    }).max_by_key(|release| release.build)
        .ok_or_else(|| "Für AMD/Vulkan wurde kein offizielles Windows-Paket mit Prüfsumme gefunden.".into())
}

fn vulkan_status(bin: &Path, release: &VulkanRelease) -> Result<VulkanStatus, String> {
    let runtime_missing = !bin.join("llama-server.exe").is_file() || !bin.join("ggml-vulkan.dll").is_file();
    let current_build = if runtime_missing { None } else { version(bin)? };
    Ok(VulkanStatus {
        runtime_missing,
        current_build,
        latest_build: release.build,
        update_available: runtime_missing || current_build.is_some_and(|build| build < release.build),
        digest: release.archive.sha256.clone(),
        is_prerelease: release.prerelease,
    })
}

fn build_number(text: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let after_build = line.split_once("build ")?.1;
        after_build.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
    })
}

fn select_release(releases: Vec<GitHubRelease>) -> Result<Release, String> {
    releases
        .into_iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            let build = release.tag_name.strip_prefix('b')?.parse::<u64>().ok()?;
            if release.tag_name != format!("b{build}") {
                return None;
            }
            let find = |name: &str| release_asset(&release, name);
            Some(Release {
                build,
                prerelease: release.prerelease,
                llama: find(&format!("llama-b{build}-bin-win-cuda-12.4-x64.zip"))?,
                cuda: find(CUDA_ARCHIVE)?,
            })
        })
        .max_by_key(|release| release.build)
        .ok_or_else(|| "Für Windows x64 wurde kein vollständiges CUDA-12.4-Paket mit Prüfsummen gefunden.".into())
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("Nemory-Model-Server/runtime-updates")
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(35))
        .timeout(Duration::from_secs(1800))
        .redirect(reqwest::redirect::Policy::custom(|redirect| {
            let url = redirect.url();
            if redirect.previous().len() < 5 && url.scheme() == "https" && url.port_or_known_default() == Some(443)
                && matches!(url.host_str(), Some("github.com" | "api.github.com" | "release-assets.githubusercontent.com" | "objects.githubusercontent.com"))
            {
                redirect.follow()
            } else {
                redirect.error("Weiterleitung außerhalb der offiziellen GitHub-Quelle")
            }
        }))
        .build()
        .map_err(|_| "Updateverbindung konnte nicht vorbereitet werden.".into())
}

#[derive(Default)]
struct ReleaseCache {
    releases: Option<(Instant, Vec<GitHubRelease>)>,
    retry_at: Option<Instant>,
}

static RELEASE_CACHE: tokio::sync::Mutex<ReleaseCache> =
    tokio::sync::Mutex::const_new(ReleaseCache { releases: None, retry_at: None });
const RATE_LIMIT_MESSAGE: &str =
    "GitHub hat das Anfragelimit für Laufzeit-Updates erreicht. Bitte später erneut prüfen.";

fn release_retry_delay(status: reqwest::StatusCode, headers: &reqwest::header::HeaderMap, now: u64) -> Option<Duration> {
    let header = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let remaining_exhausted = header("x-ratelimit-remaining") == Some("0");
    let retry_after = header("retry-after").and_then(|value| value.parse::<u64>().ok());
    if status != reqwest::StatusCode::TOO_MANY_REQUESTS
        && !(status == reqwest::StatusCode::FORBIDDEN && (remaining_exhausted || retry_after.is_some()))
    {
        return None;
    }
    let reset = header("x-ratelimit-reset").and_then(|value| value.parse::<u64>().ok())
        .filter(|_| remaining_exhausted).map(|time| time.saturating_sub(now));
    Some(Duration::from_secs(retry_after.into_iter().chain(reset).max().unwrap_or(60).clamp(1, 3600)))
}

async fn releases(client: &reqwest::Client) -> Result<Vec<GitHubRelease>, String> {
    let mut cache = RELEASE_CACHE.lock().await;
    let now = Instant::now();
    if let Some((expires, releases)) = &cache.releases {
        if *expires > now {
            return Ok(releases.clone());
        }
    }
    if cache.retry_at.is_some_and(|retry_at| retry_at > now) {
        return Err(RATE_LIMIT_MESSAGE.into());
    }
    let response = client
        .get(RELEASES)
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .map_err(|_| "Die offizielle Updatequelle ist nicht erreichbar.")?;
    let status = response.status();
    if !status.is_success() {
        let unix_now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        if let Some(delay) = release_retry_delay(status, response.headers(), unix_now) {
            cache.retry_at = Some(Instant::now() + delay);
            return Err(RATE_LIMIT_MESSAGE.into());
        }
        return Err(format!("Die offizielle Updatequelle antwortet mit HTTP {}.", status.as_u16()));
    }
    let releases: Vec<GitHubRelease> = response.json().await.map_err(|_| "Die Antwort der Updatequelle ist ungültig.")?;
    cache.releases = Some((Instant::now() + Duration::from_secs(120), releases.clone()));
    cache.retry_at = None;
    Ok(releases)
}

async fn latest(client: &reqwest::Client) -> Result<Release, String> {
    select_release(releases(client).await?)
}

fn server_root(input: &str) -> Result<PathBuf, String> {
    let path = Path::new(input);
    if !path.is_absolute() || !path.join("launcher.ps1").is_file() {
        return Err("Der Serverordner ist ungültig.".into());
    }
    let path = dunce::canonicalize(path).map_err(|_| "Der Serverordner ist nicht erreichbar.")?;
    let meta = fs::symlink_metadata(path.join("bin")).map_err(|_| "Der Laufzeitordner fehlt.")?;
    if !meta.is_dir() || is_reparse(&meta) {
        return Err("Der Laufzeitordner muss ein reguläres Verzeichnis sein.".into());
    }
    Ok(path)
}

fn is_reparse(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}

fn version(bin: &Path) -> Result<Option<u64>, String> {
    let executable = bin.join("llama-server.exe");
    let meta = fs::symlink_metadata(&executable).map_err(|_| "llama.cpp wurde im Serverordner nicht gefunden.")?;
    if !meta.is_file() || is_reparse(&meta) {
        return Err("Die llama.cpp-Datei ist ungültig.".into());
    }
    let output = crate::background_command(&executable.to_string_lossy())
        .current_dir(bin)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "llama.cpp konnte für die Versionsprüfung nicht gestartet werden.")?;
    if !output.status.success() {
        return Err("Die llama.cpp-Version konnte nicht gelesen werden.".into());
    }
    let printable = format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    Ok(build_number(&printable))
}

fn sha256_hex(sha: Sha256) -> String {
    sha.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn file_hash(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut sha = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        sha.update(&buffer[..count]);
    }
    Ok(sha256_hex(sha))
}

fn cuda_hashes(bin: &Path) -> Option<[String; 3]> {
    let hashes = CUDA_FILES.map(|name| {
        let path = bin.join(name);
        let meta = fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() || is_reparse(&meta) {
            return None;
        }
        file_hash(&path).ok()
    });
    let [a, b, c] = hashes;
    Some([a?, b?, c?])
}

fn installed_cuda(bin: &Path) -> Option<String> {
    let hashes = cuda_hashes(bin)?;
    if hashes.iter().map(String::as_str).eq(BUILTIN_CUDA_HASHES) {
        return Some(BUILTIN_CUDA_DIGEST.to_owned());
    }
    let record: CudaRecord = serde_json::from_slice(&fs::read(bin.join(CUDA_RECORD)).ok()?).ok()?;
    (record.hashes == hashes).then_some(record.archive)
}

fn status(bin: &Path, release: &Release) -> Result<RuntimeStatus, String> {
    let runtime_missing = match fs::symlink_metadata(bin.join("llama-server.exe")) {
        Ok(_) => false,
        Err(error) if error.kind() == io::ErrorKind::NotFound => true,
        Err(_) => return Err("Die installierte Laufzeit konnte nicht geprüft werden.".into()),
    };
    let current_build = if runtime_missing { None } else { version(bin)? };
    Ok(RuntimeStatus {
        runtime_missing,
        current_build,
        latest_build: release.build,
        update_available: if runtime_missing { Some(true) } else { current_build.map(|current| release.build > current) },
        cuda_update_available: installed_cuda(bin).as_deref() != Some(&release.cuda.sha256),
        cuda_digest: release.cuda.sha256.clone(),
        is_prerelease: release.prerelease,
        vulkan: None,
    })
}

#[tauri::command]
pub async fn check_runtime_update(server_root: String) -> Result<RuntimeStatus, String> {
    let root = self::server_root(&server_root)?;
    let offers = releases(&client()?).await?;
    let vulkan = select_vulkan(&offers).ok();
    let release = select_release(offers)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut current = status(&root.join("bin"), &release)?;
        current.vulkan = vulkan.and_then(|release| vulkan_status(&root.join("bin-vulkan"), &release).ok());
        Ok(current)
    }).await.map_err(|_| "Die installierte Laufzeit konnte nicht geprüft werden.")?
}

struct Workspace(PathBuf);
impl Workspace {
    fn create(root: &Path) -> Result<Self, String> {
        let token = getrandom::u64().map_err(|_| "Der Updateordner konnte nicht angelegt werden.")?;
        let path = root.join(format!(".nms-runtime-update-{token:016x}"));
        fs::create_dir(&path).map_err(|error| format!("Der Updateordner konnte nicht angelegt werden. {error}"))?;
        Ok(Self(path))
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn download(
    client: &reqwest::Client, build: u64, asset: &Asset, target: &Path, report_bytes: impl Fn(u64),
) -> Result<(), String> {
    let url = format!("https://github.com/ggml-org/llama.cpp/releases/download/b{build}/{}", asset.name);
    report_bytes(0);
    let response = client.get(url).send().await.map_err(|_| "Das Laufzeitpaket konnte nicht heruntergeladen werden.")?;
    if !response.status().is_success() {
        return Err(format!("Der Paketdownload antwortet mit HTTP {}.", response.status().as_u16()));
    }
    save_download(response, asset, target, report_bytes).await
}

pub(crate) async fn save_download(
    mut response: reqwest::Response, asset: &Asset, target: &Path, report_bytes: impl Fn(u64),
) -> Result<(), String> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(target).map_err(|e| e.to_string())?;
    let mut sha = Sha256::new();
    let mut received = 0;
    let mut last_report = Instant::now();
    while let Some(chunk) = response.chunk().await.map_err(|_| "Der Paketdownload wurde unterbrochen.")? {
        received += chunk.len() as u64;
        if received > asset.size {
            return Err("Der Download ist größer als offiziell angegeben.".into());
        }
        sha.update(&chunk);
        file.write_all(&chunk).map_err(|error| format!("Das Paket konnte nicht gespeichert werden. {error}"))?;
        if received < asset.size && last_report.elapsed() >= Duration::from_millis(100) {
            report_bytes(received);
            last_report = Instant::now();
        }
    }
    if received != asset.size || sha256_hex(sha) != asset.sha256 {
        return Err("Die SHA-256-Prüfsumme oder Größe des Laufzeitpakets stimmt nicht.".into());
    }
    file.sync_all().map_err(|error| format!("Das Paket konnte nicht gespeichert werden. {error}"))?;
    report_bytes(received);
    Ok(())
}

fn managed_llama_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ((name.starts_with("llama") || name.starts_with("ggml")) && (name.ends_with(".dll") || name.ends_with(".exe")))
        || matches!(name.as_str(), "libomp.dll" | "mtmd.dll" | "license-llvm-openmp")
}

fn prepare_bin(bin: &Path, target: &Path, replace_llama: bool, replace_cuda: bool) -> Result<(), String> {
    fs::create_dir(target).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(bin).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let meta = fs::symlink_metadata(entry.path()).map_err(|e| e.to_string())?;
        if !meta.is_file() || is_reparse(&meta) {
            return Err("Der Laufzeitordner enthält Unterordner oder Verknüpfungen. Bitte zuerst deren Ablage prüfen.".into());
        }
        let name = entry.file_name();
        let lowercase = name.to_string_lossy().to_ascii_lowercase();
        let cuda_file = lowercase == CUDA_RECORD || CUDA_FILES.iter().any(|name| name.eq_ignore_ascii_case(&lowercase));
        if (replace_cuda && cuda_file) || (replace_llama && managed_llama_file(&lowercase)) {
            continue;
        }
        fs::copy(entry.path(), target.join(name)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// The archive has already been checked against GitHub's SHA-256. Only flat
// runtime files from its known package family are accepted in the staged bin.
const EXTRACT: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead($env:NMS_RUNTIME_ZIP)
try {
    $total = 0L
    $names = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($entry in $archive.Entries) {
        $name = $entry.FullName
        if ($env:NMS_RUNTIME_PART -eq 'cuda') {
            $allowed = $name -in @('cudart64_12.dll','cublas64_12.dll','cublasLt64_12.dll')
        } else {
            $allowed = $name -match '^(?:(?:llama|ggml)[a-z0-9_.-]*\.(?:exe|dll)|libomp\.dll|mtmd\.dll|LICENSE-LLVM-OpenMP)$'
        }
        $total += $entry.Length
        if (!$allowed -or !$names.Add($name) -or $entry.Length -le 0 -or $total -gt 4GB) {
            throw 'Unerwartete Datei im Laufzeitpaket.'
        }
        $path = [IO.Path]::Combine($env:NMS_RUNTIME_STAGE,$name)
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry,$path,$false)
    }
} finally {
    $archive.Dispose()
}
"#;

fn extract(zip: &Path, target: &Path, component: RuntimeComponent) -> Result<(), String> {
    let command = crate::self_install_elevation::canonical_windows_system_dir()?
        .join("WindowsPowerShell/v1.0/powershell.exe");
    let output = crate::background_command(&command.to_string_lossy())
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", EXTRACT])
        .env("NMS_RUNTIME_ZIP", zip)
        .env("NMS_RUNTIME_STAGE", target)
        .env("NMS_RUNTIME_PART", if component == RuntimeComponent::Cuda { "cuda" } else { "llama" })
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "Das Laufzeitpaket konnte nicht geöffnet werden.")?;
    if !output.status.success() {
        return Err("Das Laufzeitpaket enthält unerwartete Dateien oder konnte nicht entpackt werden.".into());
    }
    Ok(())
}

fn park_current(bin: &Path, backup: &Path, next: &Path) -> Result<(), String> {
    fs::rename(bin, backup).map_err(|error| format!("Die bisherige Laufzeit konnte nicht gesichert werden. {error}"))?;
    if let Err(error) = fs::rename(next, bin) {
        fs::rename(backup, bin).map_err(|restore| format!("Die bisherige Laufzeit liegt unter {}. Wiederherstellung fehlgeschlagen. {restore}", backup.display()))?;
        return Err(format!("Die neue Laufzeit konnte nicht übernommen werden. {error}"));
    }
    Ok(())
}

async fn apply_backend(root: &Path, stage: &Path, failed: &Path, backend: crate::gpu_runtime::Backend) -> Result<(), String> {
    use crate::gpu_runtime::Backend;
    let root_text = root.to_str().ok_or("Der Serverpfad kann nicht verarbeitet werden.")?;
    let owned = crate::ownership::check(root_text.to_owned()).await?;
    if let Some(conflict) = owned.conflict {
        return Err(conflict);
    }
    let settings = crate::gpu_runtime::read(root)?;
    let running = (owned.router || owned.gateway) && settings.uses(backend);
    let bin = backend.directory(root);
    let backup = root.join(match backend { Backend::Cuda => BACKUP, Backend::Vulkan => ".nms-vulkan-backup" });
    if backup.symlink_metadata().is_ok() {
        return Err("Im Serverordner liegt noch eine Laufzeitsicherung. Bitte die letzte Aktualisierung prüfen.".into());
    }
    match fs::symlink_metadata(&bin) {
        Ok(meta) if !meta.is_dir() || is_reparse(&meta) => return Err("Der Laufzeitordner muss ein reguläres Verzeichnis sein.".into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !running => {
            return fs::rename(stage, bin).map_err(|e| format!("Die neue Laufzeit konnte nicht übernommen werden. {e}"));
        }
        Err(error) => return Err(error.to_string()),
        Ok(_) => {}
    }
    let drain = if running && crate::network_control::read(root_text)?.is_some() {
        Some(crate::gpu_runtime::drain_gateway(root_text, settings.managed()).await?)
    } else {
        None
    };
    if running && !settings.managed() && owned.router {
        crate::profiles::ensure_idle(root_text).await?;
    }
    let root_text=root_text.to_owned();
    let stage=stage.to_owned();
    let failed=failed.to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        let result=swap_backend(&root_text,&bin,&backup,&stage,&failed,running);
        drop(drain);
        result
    }).await.map_err(|_|"Die Laufzeit konnte nicht übernommen werden.".to_owned())?
}

fn swap_backend(root_text: &str, bin: &Path, backup: &Path, stage: &Path, failed: &Path, running: bool) -> Result<(), String> {
    if running {
        crate::launcher(root_text, "stop")?;
    }
    if let Err(error) = park_current(bin, backup, stage) {
        if running && bin.is_dir() {
            let _ = crate::launcher(root_text, "start");
        }
        return Err(error);
    }
    if running && let Err(error) = crate::launcher(root_text, "start") {
        let _ = crate::launcher(root_text, "stop");
        fs::rename(bin, failed).and_then(|()| fs::rename(backup, bin)).map_err(|restore| {
            format!("Serverstart nach dem Update fehlgeschlagen. Die Sicherung liegt unter {}. {restore}", backup.display())
        })?;
        crate::launcher(root_text, "start").map_err(|restart| format!("Alte Laufzeit wiederhergestellt. Modellserver konnte nicht gestartet werden. {restart}"))?;
        return Err(format!("Die bisherige Laufzeit wurde wiederhergestellt. Serverstart mit dem Update fehlgeschlagen. {error}"));
    }
    fs::remove_dir_all(backup).map_err(|error| format!("Das Update ist installiert. Die Laufzeitsicherung konnte nicht entfernt werden. {error}"))
}

#[tauri::command]
pub async fn install_runtime_update(
    server_root: String,
    component: RuntimeComponent,
    expected_build: u64,
    expected_cuda_digest: String,
    on_progress: Channel<RuntimeProgress>,
) -> Result<RuntimeStatus, String> {
    install(&server_root, component, expected_build, &expected_cuda_digest, move |progress| {
        let _ = on_progress.send(progress);
    }).await
}

async fn install(
    server_root: &str,
    component: RuntimeComponent,
    expected_build: u64,
    expected_cuda_digest: &str,
    report: impl Fn(RuntimeProgress) + Send + Sync + 'static,
) -> Result<RuntimeStatus, String> {
    let _operation = crate::OperationGuard::acquire()?;
    match component {
        RuntimeComponent::Vulkan => return Err("Verwende die Vulkan-Installation für AMD.".into()),
        RuntimeComponent::Strata => return Err("Verwende die Strata-Installation unter Laufzeiten & Updates.".into()),
        _ => {}
    }
    report(RuntimeProgress::Checking);
    let root = self::server_root(server_root)?;
    if root.join(BACKUP).symlink_metadata().is_ok() {
        return Err("Im Serverordner liegt noch eine Laufzeitsicherung. Bitte die letzte Aktualisierung prüfen.".into());
    }
    let client = client()?;
    let release = latest(&client).await?;
    if release.build != expected_build || release.cuda.sha256 != expected_cuda_digest {
        return Err("Das angebotene Update hat sich geändert. Bitte erneut auf Updates prüfen.".into());
    }

    let (root, release, current) = tauri::async_runtime::spawn_blocking(move || {
        let current = status(&root.join("bin"), &release)?;
        Ok::<_, String>((root, release, current))
    }).await.map_err(|_| "Die installierte Laufzeit konnte nicht geprüft werden.")??;

    let update_llama = component == RuntimeComponent::Llama;
    if current.runtime_missing && !update_llama {
        return Err("Bitte zuerst die Modellserver-Laufzeit installieren.".into());
    }
    let update_cuda = current.cuda_update_available;
    if (update_llama && current.update_available != Some(true)) || (!update_llama && !update_cuda) {
        return Ok(current);
    }

    let work = Workspace::create(&root)?;
    let next = work.0.join("bin");
    let llama_zip = work.0.join("llama.zip");
    let cuda_zip = work.0.join("cuda.zip");
    let downloads = [
        (update_llama, RuntimeComponent::Llama, &release.llama, &llama_zip),
        (update_cuda, RuntimeComponent::Cuda, &release.cuda, &cuda_zip),
    ];
    let total_bytes = downloads.iter().filter(|(selected, ..)| *selected)
        .map(|(_, _, asset, _)| asset.size).sum();
    let mut completed_bytes = 0;
    for (_, component, asset, path) in downloads.into_iter().filter(|(selected, ..)| *selected) {
        download(&client, release.build, asset, path, |received| {
            report(RuntimeProgress::Downloading {
                component,
                downloaded_bytes: completed_bytes + received,
                total_bytes,
            });
        }).await?;
        completed_bytes += asset.size;
    }
    report(RuntimeProgress::Preparing);
    let bin = root.join("bin");
    let stage = next.clone();
    let staged = tauri::async_runtime::spawn_blocking(move || {
        let next=stage;
        prepare_bin(&bin, &next, update_llama, update_cuda)?;
        if update_llama {
            extract(&llama_zip, &next, RuntimeComponent::Llama)?;
        }
        if update_cuda {
            extract(&cuda_zip, &next, RuntimeComponent::Cuda)?;
            let record = CudaRecord {
                hashes: cuda_hashes(&next).ok_or("Die CUDA-Dateien sind unvollständig.")?,
                archive: release.cuda.sha256.clone(),
            };
            fs::write(next.join(CUDA_RECORD), serde_json::to_vec(&record).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        }
        let staged = status(&next, &release)?;
        let expected = if update_llama { Some(release.build) } else { current.current_build };
        if staged.current_build != expected || expected.is_none() || staged.cuda_update_available || !next.join("ggml-cuda.dll").is_file() {
            return Err("Die vorbereitete Laufzeit hat die Kompatibilitätsprüfung nicht bestanden.".into());
        }
        Ok::<_,String>(staged)
    }).await.map_err(|_| "Das Laufzeitupdate konnte nicht abgeschlossen werden.")??;
    report(RuntimeProgress::Installing);
    apply_backend(&root, &next, &work.0.join("failed"), crate::gpu_runtime::Backend::Cuda).await?;
    Ok(staged)
}

#[tauri::command]
pub(crate) async fn install_vulkan_runtime(
    server_root: String,
    expected_build: u64,
    expected_digest: String,
    on_progress: Channel<RuntimeProgress>,
) -> Result<VulkanStatus, String> {
    use crate::gpu_runtime::Backend;

    let _operation = crate::OperationGuard::acquire()?;
    let report = move |progress| { let _ = on_progress.send(progress); };
    report(RuntimeProgress::Checking);
    let root = self::server_root(&server_root)?;
    let client = client()?;
    let release = select_vulkan(&releases(&client).await?)?;
    if release.build != expected_build || release.archive.sha256 != expected_digest {
        return Err("Das angebotene Update hat sich geändert. Bitte erneut auf Updates prüfen.".into());
    }
    if !vulkan_status(&root.join("bin-vulkan"), &release)?.update_available {
        return vulkan_status(&root.join("bin-vulkan"), &release);
    }
    let work = Workspace::create(&root)?;
    let archive = work.0.join("vulkan.zip");
    download(&client, release.build, &release.archive, &archive, |downloaded_bytes| {
        report(RuntimeProgress::Downloading { component: RuntimeComponent::Vulkan,
            downloaded_bytes, total_bytes: release.archive.size });
    }).await?;
    report(RuntimeProgress::Preparing);
    let next = work.0.join("vulkan");
    let stage = next.clone();
    let staged = tauri::async_runtime::spawn_blocking(move || {
        let next=stage;
        fs::create_dir(&next).map_err(|e| e.to_string())?;
        extract(&archive, &next, RuntimeComponent::Vulkan)?;
        let staged = vulkan_status(&next, &release)?;
        if staged.runtime_missing || staged.current_build != Some(release.build) {
            return Err("Die vorbereitete Vulkan-Laufzeit hat die Kompatibilitätsprüfung nicht bestanden.".into());
        }
        Ok::<_,String>(staged)
    }).await.map_err(|_| "Das Vulkan-Update konnte nicht abgeschlossen werden.")??;
    report(RuntimeProgress::Installing);
    apply_backend(&root, &next, &work.0.join("failed"), Backend::Vulkan).await?;
    Ok(staged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, verified: bool) -> serde_json::Value {
        json!({
            "tag_name": tag,
            "draft": false,
            "assets": [
                { "name": format!("llama-{tag}-bin-win-cuda-12.4-x64.zip"), "size": 100, "digest": verified.then(|| format!("sha256:{}", "a".repeat(64))) },
                { "name": CUDA_ARCHIVE, "size": 100, "digest": format!("sha256:{BUILTIN_CUDA_DIGEST}") }
            ]
        })
    }

    #[test]
    fn distinguishes_github_rate_limiting_from_a_plain_forbidden_response() {
        use reqwest::{StatusCode, header::HeaderMap};
        let mut headers = HeaderMap::new();
        assert_eq!(release_retry_delay(StatusCode::FORBIDDEN, &headers, 100), None);
        headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
        headers.insert("x-ratelimit-reset", "145".parse().unwrap());
        assert_eq!(release_retry_delay(StatusCode::FORBIDDEN, &headers, 100), Some(Duration::from_secs(45)));
        headers.insert("retry-after", "75".parse().unwrap());
        assert_eq!(release_retry_delay(StatusCode::TOO_MANY_REQUESTS, &headers, 100), Some(Duration::from_secs(75)));
    }

    #[test]
    fn picks_the_newest_complete_checksummed_release() {
        let input = json!([release("b9999", false), release("b12000", true), release("b12001", true), release("v1.0.0", true)]);
        let selected = select_release(serde_json::from_value(input).unwrap()).unwrap();
        assert_eq!(selected.build, 12001);
        assert_eq!(selected.cuda.sha256, BUILTIN_CUDA_DIGEST);
        assert_eq!(build_number("version: 1.0.0-dev (build 12496, commit 2e53)"), Some(12496));
    }

    #[test]
    #[ignore = "downloads and verifies the official Vulkan runtime in its own temporary server directory"]
    fn installs_official_vulkan_runtime_without_installing_cuda() {
        let work = Workspace::create(&std::env::temp_dir()).unwrap();
        let root = work.0.to_str().unwrap().to_owned();
        fs::create_dir(work.0.join("bin")).unwrap();
        fs::create_dir(work.0.join("config")).unwrap();
        fs::write(work.0.join("launcher.ps1"), "throw 'Do not start a server in this test.'").unwrap();
        let reserved: Vec<_> = (0..3).map(|_|std::net::TcpListener::bind("127.0.0.1:0").unwrap()).collect();
        let ports: Vec<_> = reserved.iter().map(|s|s.local_addr().unwrap().port()).collect();
        drop(reserved);
        fs::write(work.0.join("config/api-network.json"), json!({
            "localEnabled": false, "lanEnabled": false, "lanAddress": "192.168.1.1",
            "httpPort": ports[0], "httpsPort": ports[1], "internalPort": ports[2],
        }).to_string()).unwrap();
        tauri::async_runtime::block_on(async {
            let offer = select_vulkan(&releases(&client().unwrap()).await.unwrap()).unwrap();
            let installed = install_vulkan_runtime(root, offer.build, offer.archive.sha256, Channel::new(|_| Ok(()))).await.unwrap();
            assert_eq!(installed.latest_build, installed.current_build.unwrap());
            assert!(work.0.join("bin-vulkan/ggml-vulkan.dll").is_file());
            assert!(!work.0.join("bin/llama-server.exe").exists());
        });
    }

    #[test]
    fn offers_first_install_in_an_empty_runtime_directory() {
        let work = Workspace::create(&std::env::temp_dir()).unwrap();
        let input = json!([release("b12541", true)]);
        let release = select_release(serde_json::from_value(input).unwrap()).unwrap();
        let initial = status(&work.0, &release).unwrap();
        assert!(initial.runtime_missing);
        assert_eq!(initial.current_build, None);
        assert_eq!(initial.update_available, Some(true));
        assert!(initial.cuda_update_available);
    }

    #[test]
    #[ignore = "downloads both official packages into an isolated empty runtime directory"]
    fn installs_official_runtime_for_the_first_time() {
        let work = Workspace::create(&std::env::temp_dir()).unwrap();
        let root = work.0.to_str().unwrap();
        fs::create_dir(work.0.join("bin")).unwrap();
        fs::create_dir(work.0.join("config")).unwrap();
        fs::write(work.0.join("launcher.ps1"), "throw 'Do not start a server in this test.'").unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let network = crate::network_control::NetworkSettings {
            local_enabled: false, lan_enabled: false, internal_port: port,
            ..Default::default()
        };
        fs::write(work.0.join("config/api-network.json"), serde_json::to_vec(&network).unwrap()).unwrap();
        let profiles = work.0.join("config/models.ini");
        fs::write(&profiles, "version = 1\n").unwrap();
        tauri::async_runtime::block_on(async {
            let before = check_runtime_update(root.into()).await.unwrap();
            assert!(before.runtime_missing);
            let after = install(root, RuntimeComponent::Llama, before.latest_build, &before.cuda_digest, |_| {}).await.unwrap();
            assert!(!after.runtime_missing);
            assert_eq!(after.current_build, Some(before.latest_build));
            assert!(!after.cuda_update_available);
            assert!(work.0.join("bin/ggml-cuda.dll").is_file());
            assert_eq!(fs::read_to_string(profiles).unwrap(), "version = 1\n");
            println!("Installed official llama.cpp b{} and CUDA into an initially empty bin folder.", before.latest_build);
        });
    }

    #[test]
    fn failed_swap_restores_original_bin() {
        let work = Workspace::create(&std::env::temp_dir()).unwrap();
        let bin = work.0.join("bin");
        let backup = work.0.join("backup");
        fs::create_dir(&bin).unwrap();
        fs::write(bin.join("llama-server.exe"), b"original").unwrap();
        assert!(park_current(&bin, &backup, &work.0.join("missing")).is_err());
        assert_eq!(fs::read(bin.join("llama-server.exe")).unwrap(), b"original");
        assert!(!backup.exists());
    }

    #[tokio::test]
    async fn reports_bytes_saved_for_a_streamed_package() {
        use std::{net::TcpListener, sync::Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/asset", listener.local_addr().unwrap());
        let sender = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            assert!(stream.read(&mut request).unwrap() > 0);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n0123").unwrap();
            std::thread::sleep(Duration::from_millis(160));
            stream.write_all(b"45").unwrap();
            std::thread::sleep(Duration::from_millis(160));
            stream.write_all(b"6789").unwrap();
        });
        let work = Workspace::create(&std::env::temp_dir()).unwrap();
        let path = work.0.join("asset.zip");
        let asset = Asset {
            name: "asset.zip".into(),
            size: 10,
            sha256: sha256_hex(Sha256::new_with_prefix(b"0123456789")),
        };
        let reports = Mutex::new(Vec::new());
        let response = reqwest::Client::new().get(url).send().await.unwrap();
        save_download(response, &asset, &path, |bytes| reports.lock().unwrap().push(bytes)).await.unwrap();
        sender.join().unwrap();

        assert_eq!(fs::read(path).unwrap(), b"0123456789");
        let reports = reports.into_inner().unwrap();
        assert_eq!(reports.last(), Some(&10));
        assert!(reports.len() >= 2 && reports.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    #[ignore = "uses the dedicated Windows audit fixture and swaps its copied CUDA and Vulkan runtimes"]
    fn live_audit_fixes_preserve_streams_profiles_and_gpu_slots() {
        let root=PathBuf::from(std::env::var("NMS_AUDIT_FIXTURE_ROOT").unwrap());
        assert_eq!(root.file_name().unwrap(),"audit-fixes-acceptance");
        let root_text=root.to_str().unwrap();
        let net=crate::network_control::read(root_text).unwrap().unwrap();
        assert!(!net.lan_enabled);
        assert_eq!((net.http_port,net.https_port,net.internal_port),(18301,18302,18303));
        let models=root.join("test-models");
        let gateway_pid=||fs::read_to_string(root.join("config/https-proxy.pid")).unwrap().trim().to_owned();

        tauri::async_runtime::block_on(async {
            let client=reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(60)).build().unwrap();
            let base=format!("http://127.0.0.1:{}",net.http_port);
            let post_load=||client.post(format!("{base}/v1/profiles/stream-audit/load")).json(&serde_json::json!({}));
            let open_stream=||client.post(format!("{base}/v1/chat/completions")).json(&serde_json::json!({
                "model":"stream-audit","messages":[{"role":"user","content":"List animals, one per line."}],
                "stream":true,"max_tokens":160,"ignore_eos":true,
            }));
            let add=|file:&str|crate::profiles::add_local_model(root_text.to_owned(),models.to_str().unwrap().to_owned(),
                models.join(file).to_str().unwrap().to_owned(),None,None);
            let catalogue_url=format!("{base}/v1/models");
            let no_token=None;
            let catalogue=||crate::get_json(&client,&catalogue_url,&no_token);

            assert!(!crate::ownership::check(root_text.to_owned()).await.unwrap().router);
            add("offline-audit.gguf").await.unwrap();
            assert!(!crate::ownership::check(root_text.to_owned()).await.unwrap().router);
            crate::launcher(root_text,"start").unwrap();
            assert!(catalogue().await.unwrap()["data"].as_array().unwrap().iter().any(|item|item["id"]=="offline-audit"));
            println!("Offline profile appeared on the first start.");

            let original_pid=gateway_pid();
            assert!(post_load().send().await.unwrap().status().is_success());
            let mut active=open_stream().send().await.unwrap().error_for_status().unwrap();
            let first=active.chunk().await.unwrap().unwrap();
            add("online-audit.gguf").await.unwrap();
            assert_eq!(gateway_pid(),original_pid);
            let entries=catalogue().await.unwrap();
            let rows=entries["data"].as_array().unwrap();
            assert!(rows.iter().any(|item|item["id"]=="online-audit" && item["status"]["value"]=="unloaded"));
            assert!(rows.iter().any(|item|item["id"]=="stream-audit" && item["status"]["value"]=="loaded"));
            assert!(first.windows(6).any(|bytes|bytes==b"[DONE]") || active.text().await.unwrap().contains("[DONE]"));
            println!("Live profile appeared without restarting or unloading the active stream.");

            for (backend,stage_name) in [(crate::gpu_runtime::Backend::Cuda,"staged-cuda"),(crate::gpu_runtime::Backend::Vulkan,"staged-vulkan")] {
                let prev_pid=gateway_pid();
                assert!(post_load().send().await.unwrap().status().is_success());
                let mut stream=open_stream().send().await.unwrap().error_for_status().unwrap();
                let first=stream.chunk().await.unwrap().unwrap();
                assert!(!first.windows(6).any(|bytes|bytes==b"[DONE]"));
                let target=root.clone();
                let update=tauri::async_runtime::spawn(async move {
                    apply_backend(&target,&target.join(stage_name),&target.join("failed-runtime"),backend).await
                });
                let mut blocked=false;
                for _ in 0..45 {
                    if let Ok(response)=post_load().send().await {
                        if response.status()==503 && response.json::<serde_json::Value>().await.unwrap()["error"]["code"]=="gpu_mode_switching" {
                            blocked=true;
                            assert_eq!(gateway_pid(),prev_pid);
                            break;
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                assert!(blocked,"maintenance should block new loads before restart");
                assert!(stream.text().await.unwrap().contains("[DONE]"));
                update.await.unwrap().unwrap();
                assert_ne!(gateway_pid(),prev_pid);
                assert!(catalogue().await.is_ok());
                println!("{backend:?} replacement waited for DONE, blocked new requests, then restarted on the same ports.");

                if backend==crate::gpu_runtime::Backend::Cuda {
                    let requested=serde_json::from_value(serde_json::json!({
                        "mode":"separate","workers":[{"backend":"vulkan","device":"Vulkan0"},{"backend":"vulkan","device":"Vulkan1"}]
                    })).unwrap();
                    crate::gpu_runtime::set_gpu_configuration(root_text.to_owned(),requested).await.unwrap();
                    let entries=catalogue().await.unwrap();
                    let assigned=entries["data"].as_array().unwrap().iter().find(|item|item["id"]=="stream-audit").unwrap();
                    assert_eq!(assigned["nmsGpuSlot"],1);
                    assert_eq!(assigned["nmsConfiguredGpuSlot"],1);
                    let info=crate::get_json(&client,&format!("{base}/v1/server"),&None).await.unwrap();
                    assert!(info["gpus"].as_array().unwrap().iter().any(|gpu|gpu["slot"]==1 && gpu["device"]=="Vulkan0"));
                    println!("The manually selected Vulkan alias preserved GPU slot 1 and its profile.");
                }
            }
        });
    }

    #[test]
    #[ignore = "downloads an official package and updates only the isolated root provided by the test runner"]
    fn isolated_official_runtime_update() {
        use std::sync::{Arc, Mutex};

        let root = std::env::var("NMS_ISOLATED_RUNTIME_ROOT").unwrap();
        assert!(root.contains("runtime-update-validation"), "refusing a non-test root");
        let test_cuda = Path::new(&root).join("bin/cudart64_12.dll");
        // A modified copy must be reported as available and replaced by the
        // official CUDA archive independently of the llama.cpp build.
        OpenOptions::new().append(true).open(test_cuda).unwrap().write_all(b"test marker").unwrap();
        tauri::async_runtime::block_on(async {
            let before = check_runtime_update(root.clone()).await.unwrap();
            assert_eq!(before.current_build, Some(12496));
            assert_eq!(before.update_available, Some(true));
            assert!(before.cuda_update_available);
            let cuda = install(&root, RuntimeComponent::Cuda, before.latest_build, &before.cuda_digest, |_| {}).await.unwrap();
            assert_eq!(cuda.current_build, before.current_build);
            assert!(!cuda.cuda_update_available);
            println!("CUDA independently reinstalled from GitHub. Build b12496 preserved.");
            let progress = Arc::new(Mutex::new(Vec::new()));
            let events = progress.clone();
            let after = install(&root, RuntimeComponent::Llama, before.latest_build, &before.cuda_digest, move |event| {
                events.lock().unwrap().push(event);
            }).await.unwrap();
            assert_eq!(after.current_build, Some(before.latest_build));
            assert_eq!(after.update_available, Some(false));
            assert!(!after.cuda_update_available);
            let events = progress.lock().unwrap();
            assert_eq!(events.first(), Some(&RuntimeProgress::Checking));
            assert_eq!(events[events.len() - 2..], [RuntimeProgress::Preparing, RuntimeProgress::Installing]);
            let bytes: Vec<_> = events.iter().filter_map(|event| match event {
                RuntimeProgress::Downloading { component: RuntimeComponent::Llama, downloaded_bytes, total_bytes } => {
                    Some((*downloaded_bytes, *total_bytes))
                }
                _ => None,
            }).collect();
            let total = bytes[0].1;
            assert_eq!(bytes.first(), Some(&(0, total)));
            assert_eq!(bytes.last(), Some(&(total, total)));
            assert!(bytes.windows(2).all(|pair| pair[0].0 < pair[1].0 && pair[0].1 == pair[1].1));
            println!("Reported {} download progress events through {} bytes.", bytes.len(), total);
            println!("Official llama.cpp b{} installed. CUDA remained current.", after.latest_build);
        });
    }
}
