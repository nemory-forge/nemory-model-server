use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    process::Stdio,
};

pub(crate) const MAX_GPUS: usize = 5;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode { Single, Separate, Shared }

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    slot: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Settings {
    workers: Vec<Worker>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<Mode>,
    #[serde(default, rename = "sharedWorkers", skip_serializing_if = "Vec::is_empty")]
    shared_workers: Vec<Worker>,
    #[serde(default, rename = "nextSlot", skip_serializing_if = "Option::is_none")]
    next_slot: Option<u32>,
}

impl Settings {
    pub(crate) fn managed(&self) -> bool { !self.workers.is_empty() }
    pub(crate) fn mode(&self) -> Mode {
        self.mode.unwrap_or(if self.workers.len() > 1 { Mode::Separate } else { Mode::Single })
    }
    fn configured(&self) -> impl Iterator<Item=(u32, &Worker)> {
        self.workers.iter().enumerate().map(|(i,w)|(w.slot.unwrap_or(i as u32+1),w))
    }
    pub(crate) fn active_slots(&self) -> Vec<u32> {
        let count = if self.mode() == Mode::Separate { self.workers.len() } else { 1 };
        self.configured().take(count).map(|(slot,_)| slot).collect()
    }
    pub(crate) fn shared_slots(&self) -> Vec<u32> {
        if self.mode()==Mode::Shared { self.configured().map(|(slot,_)|slot).collect() } else {Vec::new()}
    }
    pub(crate) fn uses(&self, backend: Backend) -> bool {
        if self.workers.is_empty() { backend == Backend::Cuda }
        else {
            let active = if self.mode()==Mode::Shared { &self.shared_workers } else { &self.workers };
            active.iter().take(if self.mode()==Mode::Single {1} else {active.len()}).any(|w| w.backend == backend)
        }
    }
    fn validate(&self) -> Result<(), String> {
        if self.workers.len() > MAX_GPUS {
            return Err("Wähle höchstens fünf GPU-Geräte.".into());
        }
        if self.mode() != Mode::Single && self.workers.len()<2 { return Err("Wähle mindestens zwei GPU-Geräte für diesen Modus.".into()); }
        let mut devices = HashSet::new();
        let mut slots = HashSet::new();
        for (slot, worker) in self.configured() {
            if slot == 0 || !slots.insert(slot) || device_number(worker.backend, &worker.device).is_none() || !devices.insert(&worker.device) {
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
    if settings.mode()==Mode::Shared && (settings.shared_workers.len()!=settings.workers.len() ||
        settings.shared_workers.iter().any(|w| w.backend!=settings.shared_workers[0].backend) ||
        settings.shared_workers.iter().map(|w| &w.device).collect::<HashSet<_>>().len()!=settings.workers.len()) {
        return Err("Für den gemeinsamen Modus fehlt eine passende Laufzeit für alle GPU-Geräte.".into());
    }
    Ok(settings)
}

pub(crate) fn read(root: &Path) -> Result<Settings, String> {
    match fs::read(settings_path(root)) {
        Ok(data) => parse_settings(&data),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Settings::default()),
        Err(_) => Err("GPU-Konfiguration konnte nicht gelesen werden.".into()),
    }
}

pub(crate) fn preset_device(root: &Path, slot: u32) -> Result<(PathBuf, String), String> {
    let settings = read(root)?;
    if settings.workers.is_empty() {
        return Ok((Backend::Cuda.directory(root), "CUDA0".into()));
    }
    if settings.mode()==Mode::Shared {
        let backend=settings.shared_workers.first().ok_or("Gemeinsame GPU-Laufzeit fehlt.")?.backend;
        return Ok((backend.directory(root),settings.shared_workers.iter().map(|worker|worker.device.as_str()).collect::<Vec<_>>().join(",")));
    }
    let worker = if settings.mode()==Mode::Single || slot==0 { settings.workers.first() }
        else { settings.configured().find(|(number,_)|*number==slot).map(|(_,worker)|worker) }
        .ok_or("Der gewählte GPU-Platz ist nicht eingerichtet.")?;
    Ok((worker.backend.directory(root), worker.device.clone()))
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

impl Device {
    fn identity(&self) -> String {
        let name=self.name.split(" (").next().unwrap_or(&self.name);
        name.chars().filter(|ch|ch.is_ascii_alphanumeric()).flat_map(char::to_lowercase).collect()
    }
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
        if backend == Backend::Vulkan {
            let name = name.to_ascii_lowercase();
            if ["llvmpipe","lavapipe","swiftshader","software","basic render"].iter().any(|word|name.contains(word)) { continue; }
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
    #[serde(rename = "sharedAvailable")]
    shared_available: bool,
}

fn backend_alias<'a>(source: &'a Device, backend: Backend, devices: &'a [Device]) -> Option<&'a Device> {
    if source.backend == backend { return Some(source); }
    let identity = source.identity();
    if identity.is_empty() || devices.iter().filter(|d| d.backend == source.backend && d.identity() == identity).count() != 1 {
        return None;
    }
    let mut matches = devices.iter().filter(|d| d.backend == backend && d.identity() == identity);
    let alias = matches.next()?;
    matches.next().is_none().then_some(alias)
}

fn resolve_shared(settings: &Settings, devices: &[Device]) -> Option<Vec<Worker>> {
    if settings.workers.len()<2 { return None; }
    let first=settings.workers.first()?.backend;
    for backend in [first,if first==Backend::Cuda {Backend::Vulkan} else {Backend::Cuda}] {
        let aliases: Option<Vec<_>>=settings.configured().map(|(slot, configured)|{
            let source=devices.iter().find(|d|d.backend==configured.backend&&d.id==configured.device)?;
            let resolved=backend_alias(source,backend,devices)?;
            Some(Worker{backend,device:resolved.id.clone(),slot:Some(slot)})
        }).collect();
        if let Some(aliases)=aliases.filter(|set|set.iter().map(|w|&w.device).collect::<HashSet<_>>().len()==set.len()) {
            return Some(aliases);
        }
    }
    None
}

fn prepare_settings(root: &Path, mut settings: Settings, existing: &GpuConfiguration) -> Result<Settings,String> {
    let selected: Vec<_>=settings.workers.iter().map(|w|{
        existing.devices.iter().find(|d|d.id==w.device&&d.backend==w.backend)
            .ok_or("Mindestens ein ausgewähltes GPU-Gerät ist nicht verfügbar.")
    }).collect::<Result<_,_>>()?;
    for (index, device) in selected.iter().enumerate() {
        if selected[..index].iter().any(|other| other.backend!=device.backend && other.identity()==device.identity()) {
            return Err("Dieselbe Grafikkarte kann nur einmal ausgewählt werden.".into());
        }
    }
    let current=&existing.settings;
    let mut next=current.next_slot.unwrap_or_else(|| {
        let used=fs::read_to_string(root.join("config/models.ini")).unwrap_or_default();
        used.lines().filter_map(|line|{
            let (key,value)=line.trim().split_once('=')?;
            if key.trim().eq_ignore_ascii_case("# nms-gpu-slot") { value.trim().parse::<u32>().ok() } else {None}
        }).chain(current.configured().map(|(slot,_)|slot)).max().unwrap_or(0).saturating_add(1)
    });
    for (worker, device) in settings.workers.iter_mut().zip(selected) {
        let previous=current.configured().find(|(_,old)|old.backend==worker.backend&&old.device==worker.device)
            .or_else(|| {
                let backend=if device.backend==Backend::Cuda {Backend::Vulkan} else {Backend::Cuda};
                let alias=backend_alias(device,backend,&existing.devices)?;
                current.configured().find(|(_,old)|old.backend==alias.backend&&old.device==alias.id)
            });
        worker.slot=Some(if let Some((id,_))=previous {id} else {
            let id=next;
            next=next.checked_add(1).ok_or("Keine freie GPU-Zuordnung.")?;
            id
        });
    }
    settings.next_slot=Some(next);
    settings.shared_workers=resolve_shared(&settings,&existing.devices).unwrap_or_default();
    if settings.mode()==Mode::Shared && settings.shared_workers.is_empty() {
        return Err("Für den gemeinsamen Modus fehlt eine passende Laufzeit für alle GPU-Geräte.".into());
    }
    settings.validate()?;
    Ok(settings)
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
    let shared_available=resolve_shared(&settings,&devices).is_some();
    Ok(GpuConfiguration { settings, devices, errors, shared_available })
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

pub(crate) struct DrainGuard {
    client: reqwest::Client,
    endpoint: String,
    token: String,
}

impl Drop for DrainGuard {
    fn drop(&mut self) {
        let request=self.client.delete(&self.endpoint).bearer_auth(&self.token);
        tauri::async_runtime::spawn(async move { let _=request.send().await; });
    }
}

pub(crate) async fn drain_gateway(root: &str, managed: bool) -> Result<DrainGuard,String> {
    let settings=crate::network_control::read(root)?.ok_or("Serverkonfiguration fehlt.")?;
    let path=Path::new(root);
    let unavailable="Die lokale Anfragesperre ist für den laufenden Server nicht verfügbar. Bitte den Server neu starten.";
    let (port,token)=if managed {
        let token=fs::read_to_string(path.join("security/local-profile-control.token")).map_err(|_|unavailable)?;
        (settings.internal_port,token)
    } else {
        #[derive(Deserialize)]
        struct LocalControl { port: u16, pid: u32, token: String }
        let file=fs::read(path.join("security/legacy-gateway-control.json")).map_err(|_|unavailable)?;
        let control:LocalControl=serde_json::from_slice(&file).map_err(|_|unavailable)?;
        let pid=fs::read_to_string(path.join("config/https-proxy.pid")).map_err(|_|unavailable)?;
        if pid.trim().parse::<u32>().ok()!=Some(control.pid) || control.port<1024 { return Err(unavailable.into()); }
        (control.port,control.token)
    };
    let token=token.trim().to_owned();
    if token.len()!=64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {return Err(unavailable.into());}
    let endpoint=format!("http://127.0.0.1:{port}/nms/local/gpu-drain");
    let client=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(65)).build().map_err(|_|unavailable)?;
    let response=client.post(&endpoint).bearer_auth(&token).send().await
        .map_err(|_|"Der Modellserver konnte die Anfragesperre nicht aktivieren.")?;
    if !response.status().is_success() {
        return Err("Der Modellserver bearbeitet noch Anfragen. Bitte erneut versuchen.".into());
    }
    Ok(DrainGuard{client,endpoint,token})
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
    let planned_root=server_root.clone();
    let (settings,existing)=tauri::async_runtime::spawn_blocking(move || {
        let root=Path::new(&planned_root);
        let existing=inspect(root)?;
        let settings=prepare_settings(root,settings,&existing)?;
        Ok::<_,String>((settings,existing))
    }).await.map_err(|_|"GPU-Geräte konnten nicht abgefragt werden.".to_owned())??;
    if running && !existing.settings.managed() { crate::profiles::ensure_idle(&server_root).await?; }
    let drain=if running && existing.settings.managed() {Some(drain_gateway(&server_root,true).await?)}else{None};
    tauri::async_runtime::spawn_blocking(move || {
        let root = Path::new(&server_root);
        let file = settings_path(root);
        let previous = match fs::read(&file) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(_) => return Err("GPU-Konfiguration konnte nicht gesichert werden.".into()),
        };
        let bytes = serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?;
        if running { crate::launcher(&server_root, "stop")?; }
        drop(drain);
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
        let shared_available=!settings.shared_workers.is_empty();
        Ok(GpuConfiguration { settings, shared_available, ..existing })
    }).await.map_err(|_| "GPU-Konfiguration konnte nicht übernommen werden.".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_selection_supports_two_distinct_devices_and_keeps_legacy_default() {
        let both = parse_settings(br#"{"workers":[{"backend":"cuda","device":"CUDA0"},{"backend":"vulkan","device":"Vulkan1"}]}"#).unwrap();
        assert!(both.uses(Backend::Cuda) && both.uses(Backend::Vulkan));
        assert_eq!(parse_settings(br#"{"workers":[{"backend":"cuda","device":"CUDA0"},{"backend":"cuda","device":"CUDA1"}]}"#).unwrap().mode(),Mode::Separate);
        assert_eq!(parse_settings(br#"{"workers":[{"backend":"vulkan","device":"Vulkan0"},{"backend":"vulkan","device":"Vulkan1"}]}"#).unwrap().mode(),Mode::Separate);
        assert!(parse_settings(br#"{"workers":[{"backend":"cuda","device":"CUDA0"},{"backend":"cuda","device":"CUDA0"}]}"#).is_err());
        assert!(parse_settings(br#"{"workers":[{"backend":"cuda","device":"Vulkan0"}]}"#).is_err());
        assert!(Settings::default().uses(Backend::Cuda));
        assert!(!Settings::default().uses(Backend::Vulkan));
    }

    #[test]
    fn vulkan_selection_exposes_hardware_from_both_vendors() {
        let output = "  Vulkan0: NVIDIA RTX (16384 MiB)\n  Vulkan1: AMD Radeon(TM) Graphics (512 MiB)\n";
        let vulkan = parse_devices(Backend::Vulkan, output);
        assert_eq!(vulkan.len(), 2);
        assert_eq!(vulkan[1].id, "Vulkan1");
    }

    #[test]
    fn limits_selection_to_five_distinct_slots() {
        let workers = (0..6).map(|index| Worker {
            backend: Backend::Cuda,
            device: format!("CUDA{index}"),
            slot: Some(index * 2 + 1),
        }).collect::<Vec<_>>();
        let mut settings = Settings { workers, ..Settings::default() };
        assert!(settings.validate().is_err());
        settings.workers.pop();
        assert!(settings.validate().is_ok());
        assert_eq!(settings.active_slots(), [1, 3, 5, 7, 9]);
    }

    #[test]
    fn preserves_the_slot_across_an_unambiguous_cuda_vulkan_alias() {
        let settings=parse_settings(br#"{"workers":[{"backend":"cuda","device":"CUDA0","slot":3},{"backend":"vulkan","device":"Vulkan1","slot":7}],"nextSlot":8}"#).unwrap();
        let requested=parse_settings(br#"{"workers":[{"backend":"vulkan","device":"Vulkan0"},{"backend":"vulkan","device":"Vulkan1"}]}"#).unwrap();
        let mut devices=parse_devices(Backend::Cuda,"CUDA0: NVIDIA RTX (16384 MiB)");
        devices.extend(parse_devices(Backend::Vulkan,"Vulkan0: NVIDIA RTX (16384 MiB)\nVulkan1: Radeon (512 MiB)"));
        let mut existing=GpuConfiguration{settings,devices,errors:vec![],shared_available:true};
        let updated=prepare_settings(Path::new("unused"),requested.clone(),&existing).unwrap();
        assert_eq!(updated.active_slots(),[3,7]);
        assert_eq!(updated.next_slot,Some(8));

        existing.devices.extend(parse_devices(Backend::Vulkan,"Vulkan2: NVIDIA RTX (16384 MiB)"));
        let ambiguous=prepare_settings(Path::new("unused"),requested,&existing).unwrap();
        assert_eq!(ambiguous.active_slots(),[8,7]);
    }

    #[test]
    #[ignore = "switches modes on a dedicated, already running Windows test instance"]
    fn switches_live_gpu_modes_on_isolated_server() {
        let root = std::env::var("NMS_GPU_TEST_ROOT").unwrap();
        let network = crate::network_control::read(&root).unwrap().unwrap();
        assert!(!network.lan_enabled);
        assert!(network.internal_port >= 18000);
        tauri::async_runtime::block_on(async {
            let client = reqwest::Client::builder().no_proxy().timeout(std::time::Duration::from_secs(8)).build().unwrap();
            let endpoint = format!("http://127.0.0.1:{}/v1/server", network.internal_port);
            assert!(client.get(&endpoint).send().await.unwrap().status().is_success());
            for (mode, label, cards, workers) in [(Mode::Single, "single", 1, 1),
                (Mode::Separate, "separate", 2, 2), (Mode::Shared, "shared", 2, 1)] {
                let mut settings = read(Path::new(&root)).unwrap();
                settings.mode = Some(mode);
                set_gpu_configuration(root.clone(), settings).await.unwrap();
                let result = client.get(&endpoint).send().await.unwrap().error_for_status().unwrap()
                    .json::<serde_json::Value>().await.unwrap();
                assert_eq!(result["gpuMode"], label);
                let gpus = result["gpus"].as_array().unwrap();
                assert_eq!(gpus.len(), cards);
                assert_eq!(gpus.iter().filter_map(|gpu| gpu["workerSlot"].as_u64()).collect::<HashSet<_>>().len(), workers);
                println!("{label}: {cards} GPU(s), {workers} worker(s)");
            }
        });
    }
}
