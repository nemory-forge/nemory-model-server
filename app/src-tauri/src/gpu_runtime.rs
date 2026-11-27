use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::Stdio,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Backend {
    Cuda,
    Vulkan,
}

impl Backend {
    fn device_prefix(self) -> &'static str {
        match self { Self::Cuda => "CUDA", Self::Vulkan => "Vulkan" }
    }
    pub(crate) fn directory(self, root: &Path) -> PathBuf {
        root.join(match self { Self::Cuda => "bin", Self::Vulkan => "bin-vulkan" })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Worker {
    backend: Backend,
    device: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Settings {
    workers: Vec<Worker>,
}

impl Settings {
    pub(crate) fn managed(&self) -> bool { !self.workers.is_empty() }
    pub(crate) fn dual(&self) -> bool { self.workers.len() == 2 }
    pub(crate) fn uses(&self, backend: Backend) -> bool {
        if self.workers.is_empty() { backend == Backend::Cuda }
        else { self.workers.iter().any(|w| w.backend == backend) }
    }
    fn validate(&self) -> Result<(), String> {
        if self.workers.len() > 2 {
            return Err("Wähle höchstens zwei GPU-Geräte.".into());
        }
        let mut devices = HashSet::new();
        for worker in &self.workers {
            if device_number(worker.backend, &worker.device).is_none() || !devices.insert(&worker.device) {
                return Err("Ungültige oder doppelte GPU-Auswahl.".into());
            }
        }
        Ok(())
    }
}

fn device_number(backend: Backend, id: &str) -> Option<u16> {
    let index = id.strip_prefix(backend.device_prefix())?;
    if index.is_empty() || index.len() > 3 || !index.bytes().all(|b| b.is_ascii_digit()) { return None; }
    index.parse().ok()
}

fn settings_path(root: &Path) -> PathBuf { root.join("config/gpu-runtime.json") }

fn parse_settings(data: &[u8]) -> Result<Settings, String> {
    let settings: Settings = serde_json::from_slice(data)
        .map_err(|_| "Ungültige GPU-Konfiguration.".to_owned())?;
    settings.validate()?;
    Ok(settings)
}

pub(crate) fn read(root: &Path) -> Result<Settings, String> {
    match fs::read(settings_path(root)) {
        Ok(data) => parse_settings(&data),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Settings::default()),
        Err(_) => Err("GPU-Konfiguration konnte nicht gelesen werden.".into()),
    }
}

pub(crate) fn runtime_missing(root: &Path) -> Result<bool, String> {
    let config = read(root)?;
    Ok([Backend::Cuda, Backend::Vulkan].into_iter().any(|backend| {
        config.uses(backend) && !backend.directory(root).join("llama-server.exe").is_file()
    }))
}

#[derive(Debug, Serialize)]
pub(crate) struct Device {
    backend: Backend,
    id: String,
    name: String,
}

pub(crate) fn device_id_is_valid(id: &str) -> bool {
    device_number(Backend::Cuda, id).is_some() || device_number(Backend::Vulkan, id).is_some()
}

fn parse_devices(backend: Backend, text: &str) -> Vec<Device> {
    let mut devices = Vec::<Device>::new();
    for line in text.lines() {
        let Some((id, description)) = line.trim().split_once(':') else { continue };
        let name = description.trim();
        if device_number(backend, id).is_none() || name.is_empty() { continue; }
        // Vulkan also enumerates NVIDIA and software adapters. Keep the Radeon
        // choices separate so the same card cannot occupy both backend slots.
        if backend == Backend::Vulkan {
            let name = name.to_ascii_lowercase();
            if !name.contains("amd") && !name.contains("radeon") { continue; }
        }
        if !devices.iter().any(|d| d.id == id) {
            devices.push(Device { backend, id: id.to_owned(), name: name.to_owned() });
        }
    }
    devices
}

fn detect(root: &Path, backend: Backend) -> Result<Vec<Device>, String> {
    let dir = backend.directory(root);
    let exe = dir.join("llama-server.exe");
    if !exe.is_file() { return Ok(Vec::new()); }
    let output = crate::background_command(&exe.to_string_lossy()).current_dir(&dir)
        .arg("--list-devices").stdin(Stdio::null()).output()
        .map_err(|_| "GPU-Geräte konnten nicht abgefragt werden.".to_owned())?;
    if !output.status.success() {
        return Err("Die Laufzeit konnte ihre GPU-Geräte nicht abfragen.".into());
    }
    let text = format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    Ok(parse_devices(backend, &text))
}

#[derive(Serialize)]
pub(crate) struct GpuConfiguration {
    settings: Settings,
    devices: Vec<Device>,
    errors: Vec<String>,
}

fn inspect(root: &Path) -> Result<GpuConfiguration, String> {
    let settings = read(root)?;
    let mut devices = Vec::new();
    let mut errors = Vec::new();
    for backend in [Backend::Cuda, Backend::Vulkan] {
        match detect(root, backend) {
            Ok(found) => devices.extend(found),
            Err(error) => errors.push(format!("{}: {error}", backend.device_prefix())),
        }
    }
    Ok(GpuConfiguration { settings, devices, errors })
}

#[tauri::command]
pub(crate) async fn get_gpu_configuration(server_root: String) -> Result<GpuConfiguration, String> {
    tauri::async_runtime::spawn_blocking(move || inspect(Path::new(&server_root)))
        .await.map_err(|_| "GPU-Konfiguration konnte nicht geladen werden.".to_owned())?
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let token = getrandom::u64().map_err(|_| "GPU-Einstellungen konnten nicht vorbereitet werden.")?;
    let staged = path.with_file_name(format!(".nms-gpu-{token:016x}.tmp"));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&staged)
        .map_err(|_| "GPU-Einstellungen konnten nicht vorbereitet werden.")?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&staged, path));
    if let Err(error) = result {
        let _ = fs::remove_file(staged);
        return Err(format!("GPU-Einstellungen konnten nicht gespeichert werden. {error}"));
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn set_gpu_configuration(server_root: String, settings: Settings) -> Result<GpuConfiguration, String> {
    let _guard = crate::OperationGuard::acquire()?;
    settings.validate()?;
    let root = Path::new(&server_root);
    if !root.join("launcher.ps1").is_file() || crate::network_control::read(&server_root)?.is_none() {
        return Err("Die GPU-Auswahl erfordert eine gültige Servereinrichtung mit Netzwerk-Gateway.".into());
    }
    if read(root)? == settings {
        return get_gpu_configuration(server_root).await;
    }
    let owned = crate::ownership::check(server_root.clone()).await?;
    if let Some(conflict) = owned.conflict { return Err(conflict); }
    let running = owned.router || owned.gateway;
    if running { crate::profiles::ensure_idle(&server_root).await?; }
    tauri::async_runtime::spawn_blocking(move || {
        let root = Path::new(&server_root);
        let existing = inspect(root)?;
        if !settings.workers.iter().all(|w| existing.devices.iter().any(|d| d.id == w.device && d.backend == w.backend)) {
            return Err("Mindestens ein ausgewähltes GPU-Gerät ist nicht verfügbar.".into());
        }
        let file = settings_path(root);
        let previous = match fs::read(&file) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(_) => return Err("GPU-Konfiguration konnte nicht gesichert werden.".into()),
        };
        let bytes = serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?;
        if running { crate::launcher(&server_root, "stop")?; }
        let apply = atomic_write(&file, &bytes).and_then(|_| {
            if running { crate::launcher(&server_root, "start") } else { Ok(()) }
        });
        if let Err(error) = apply {
            let rollback = match previous {
                Some(previous) => atomic_write(&file, &previous),
                None if file.exists() => fs::remove_file(&file).map_err(|e| e.to_string()),
                None => Ok(()),
            };
            let restart = rollback.and_then(|_| if running { crate::launcher(&server_root, "start") } else { Ok(()) });
            return match restart {
                Ok(()) => Err(error),
                Err(failure) => Err(format!("{error} Die vorherige GPU-Konfiguration konnte nicht wieder gestartet werden. {failure}")),
            };
        }
        Ok(GpuConfiguration { settings, ..existing })
    }).await.map_err(|_| "GPU-Konfiguration konnte nicht übernommen werden.".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_selection_supports_two_distinct_devices_and_keeps_legacy_default() {
        let both = parse_settings(br#"{"workers":[{"backend":"cuda","device":"CUDA0"},{"backend":"vulkan","device":"Vulkan1"}]}"#).unwrap();
        assert!(both.uses(Backend::Cuda) && both.uses(Backend::Vulkan));
        assert!(parse_settings(br#"{"workers":[{"backend":"cuda","device":"CUDA0"},{"backend":"cuda","device":"CUDA1"}]}"#).unwrap().dual());
        assert!(parse_settings(br#"{"workers":[{"backend":"vulkan","device":"Vulkan0"},{"backend":"vulkan","device":"Vulkan1"}]}"#).unwrap().dual());
        assert!(parse_settings(br#"{"workers":[{"backend":"cuda","device":"CUDA0"},{"backend":"cuda","device":"CUDA0"}]}"#).is_err());
        assert!(parse_settings(br#"{"workers":[{"backend":"cuda","device":"Vulkan0"}]}"#).is_err());
        assert!(Settings::default().uses(Backend::Cuda));
        assert!(!Settings::default().uses(Backend::Vulkan));
    }

    #[test]
    fn vulkan_selection_exposes_only_radeon_devices() {
        let output = "  Vulkan0: NVIDIA RTX (16384 MiB)\n  Vulkan1: AMD Radeon(TM) Graphics (512 MiB)\n";
        let vulkan = parse_devices(Backend::Vulkan, output);
        assert_eq!(vulkan.len(), 1);
        assert_eq!(vulkan[0].id, "Vulkan1");
    }
}
