use super::{background_command,launcher,OperationGuard};
use serde::{Deserialize,Serialize};
use std::{fs,net::Ipv4Addr,path::{Path,PathBuf},process::Stdio};

#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct NetworkSettings {pub local_enabled:bool,pub lan_enabled:bool,pub lan_address:String,pub http_port:u16,pub https_port:u16,pub internal_port:u16}
impl Default for NetworkSettings {fn default()->Self{Self{local_enabled:true,lan_enabled:false,lan_address:String::new(),http_port:11111,https_port:11112,internal_port:11113}}}
fn file(root:&str)->PathBuf {Path::new(root).join("config/api-network.json")}
pub(crate) fn node_path(root:&str)->PathBuf {let bundled=Path::new(root).join("runtime/node.exe");if bundled.is_file()||Path::new(root).join("config/managed-runtime").is_file(){bundled}else{PathBuf::from(r"C:\Program Files\nodejs\node.exe")}}
pub fn read(root:&str)->Result<Option<NetworkSettings>,String>{let p=file(root);if !p.exists(){return Ok(None)};let c=serde_json::from_slice(&fs::read(p).map_err(|e|e.to_string())?).map_err(|_|"Ungültige Netzwerkkonfiguration.".to_owned())?;Ok(Some(c))}
#[tauri::command]
pub fn get_network_settings(server_root:String)->Result<NetworkSettings,String>{Ok(read(&server_root)?.unwrap_or_default())}
fn validate_network_fields(c: &NetworkSettings) -> Result<Ipv4Addr, String> {
 let ip = if !c.lan_enabled && c.lan_address.is_empty() {
  Ipv4Addr::LOCALHOST
 } else {
  let ip:Ipv4Addr=c.lan_address.parse().map_err(|_|"Bitte eine gültige IPv4-Adresse eingeben.".to_owned())?;
  if ip.is_loopback()||ip.is_unspecified()||ip.is_multicast()||ip.is_broadcast(){return Err("Bitte eine konkrete IPv4-Netzwerkadresse dieses PCs eingeben.".into());}
  ip
 };
 if c.internal_port<1024 || c.http_port<1024 || c.https_port<1024 || c.http_port==c.https_port || c.http_port==c.internal_port || c.https_port==c.internal_port{return Err("HTTP, HTTPS und interner Port müssen unterschiedlich sein und mindestens 1024 betragen.".into())}
 Ok(ip)
}

fn validate(c: &NetworkSettings, root: &str) -> Result<(), String> {
 validate_network_fields(c)?;
 if c.lan_enabled || c.local_enabled {
  let cert=Path::new(root).join("security/server-cert.pem");
  let js="const fs=require('fs');const {X509Certificate}=require('crypto');const c=new X509Certificate(fs.readFileSync(process.argv[1]));if(!c.checkIP(process.argv[2]))process.exit(2);";
  let mut addresses=Vec::new();if c.local_enabled{addresses.push("127.0.0.1")}if c.lan_enabled{addresses.push(c.lan_address.as_str())}
  for addr in addresses {let node=node_path(root);let st=background_command(&node.to_string_lossy()).arg("-e").arg(js).arg(&cert).arg(addr).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|_|"Zertifikatprüfung konnte nicht gestartet werden.".to_owned())?;if !st.success(){return Err(format!("Das vorhandene HTTPS-Zertifikat gilt nicht für {addr}. Vor der Umstellung wird ein passendes Zertifikat benötigt."));}}
 }
 Ok(())
}
pub(crate) fn gateway_script() -> String {
 let build = crate::app_updates::build_version();
 let version = if semver::Version::parse(build).is_ok() { build } else { env!("CARGO_PKG_VERSION") };
 let metadata = serde_json::json!({"version":version,"appVersion":version});
 include_str!("../../network/gateway.cjs").replacen(
  "const nmsBuildMetadata = null;",
  &format!("const nmsBuildMetadata = {metadata};"),
  1,
 )
}

#[cfg(test)]
#[test]
fn gateway_contains_release_build_metadata() {
 let source = gateway_script();
 let line = source.lines().find(|line| line.starts_with("const nmsBuildMetadata = ")).unwrap();
 let metadata:serde_json::Value = serde_json::from_str(line.split_once(" = ").unwrap().1.split_once(';').unwrap().0).unwrap();
 let version = metadata["version"].as_str().unwrap();
 assert!(semver::Version::parse(version).is_ok());
 assert_eq!(version, crate::app_updates::build_version());
 assert_eq!(metadata["appVersion"], version);
}

pub(crate) fn install(root:&str)->Result<(),String>{
 let p=Path::new(root);let launcher_path=p.join("launcher.ps1");let source=fs::read_to_string(&launcher_path).map_err(|_|"Starter nicht lesbar.".to_owned())?;
 let marker="# Nemory network gateway delegation";
 if !source.contains(marker){
  let split=source.find('\n').ok_or("Starterformat ist unbekannt.")?+1;
  if !source[..split].contains("param("){return Err("Starterformat ist unbekannt.".into())}
  let backup=p.join("launcher-before-network.ps1");if !backup.exists(){fs::copy(&launcher_path,backup).map_err(|e|e.to_string())?;}
  let delegate="\r\n# Nemory network gateway delegation\r\nif (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'config\\api-network.json')) { & (Join-Path $PSScriptRoot 'launcher-v2.ps1') -Action $Action; exit $LASTEXITCODE }\r\n";
  let patched=format!("{}{}{}",&source[..split],delegate,&source[split..]);fs::write(&launcher_path,patched).map_err(|e|e.to_string())?;
 }
 fs::write(p.join("launcher-v2.ps1"),include_str!("../../network/launcher-v2.ps1")).map_err(|e|e.to_string())?;
 fs::write(p.join("model-tracker.cjs"),include_str!("../../network/model-tracker.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("model-startup.cjs"),include_str!("../../network/model-startup.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("model-memory.cjs"),include_str!("../../network/model-memory.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("runtime-profile.cjs"),include_str!("../../network/runtime-profile.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("runtime-profile-settings.json"),include_str!("../../network/runtime-profile-settings.json")).map_err(|e|e.to_string())?;
 fs::write(p.join("strata-profile-settings.json"),include_str!("../../network/strata-profile-settings.json")).map_err(|e|e.to_string())?;
 fs::write(p.join("profile-metadata.cjs"),include_str!("../../network/profile-metadata.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("check-profile-capabilities.cjs"),include_str!("../../network/check-profile-capabilities.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("profile-context.cjs"),include_str!("../../network/profile-context.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("profile-management.cjs"),include_str!("../../network/profile-management.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("context-settings.json"),include_str!("../../network/context-settings.json")).map_err(|e|e.to_string())?;
 fs::write(p.join("network-gateway.cjs"),gateway_script()).map_err(|e|e.to_string())?;
 fs::write(p.join("responses-tools.cjs"),include_bytes!("../../network/responses-tools.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("gpu-runtime.cjs"),include_str!("../../network/gpu-runtime.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("strata-runtime.cjs"),include_str!("../../network/strata-runtime.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("strata-token-preflight.py"),include_str!("../../network/strata-token-preflight.py")).map_err(|e|e.to_string())?;
 fs::write(p.join("strata-qwen4-memory.py"),include_str!("../../network/strata-qwen4-memory.py")).map_err(|e|e.to_string())?;
 fs::write(p.join("log-retention.cjs"),include_str!("../../network/log-retention.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("prompt-cache.cjs"),include_str!("../../network/prompt-cache.cjs")).map_err(|e|e.to_string())?;
 fs::write(p.join("config/firewall-helper.ps1"),include_str!("../../network/firewall-helper.ps1")).map_err(|e|e.to_string())?;
 sync_discovery(root,false)?;
 Ok(())
}

pub(crate) fn sync_discovery(root:&str,replace_helper:bool)->Result<(),String>{
 let executable=std::env::current_exe().map_err(|e|e.to_string())?;
 let source=executable.with_file_name("runtime-payload").join("runtime/nms-mdns.exe");
 let root=Path::new(root);
 let target=root.join("runtime/nms-mdns.exe");
 if source.is_file() && (!target.exists() || replace_helper) {
  let bytes=fs::read(source).map_err(|e|e.to_string())?;
  if fs::read(&target).ok().as_deref()!=Some(bytes.as_slice()){
   let runtime=target.parent().ok_or("mDNS-Laufzeitordner ist nicht verfügbar.")?;
   fs::create_dir_all(runtime).map_err(|e|e.to_string())?;
   let id=getrandom::u64().map_err(|e|e.to_string())?;
   let staged=runtime.join(format!("nms-mdns-{id:016x}.tmp"));
   let mut file=fs::OpenOptions::new().write(true).create_new(true).open(&staged).map_err(|e|e.to_string())?;
   let result=(||->std::io::Result<()>{
    use std::io::Write;
    let written=file.write_all(&bytes);
    drop(file);
    written?;
    fs::rename(&staged,&target)
   })();
   if let Err(error)=result{let _=fs::remove_file(staged);return Err(format!("mDNS-Laufzeit konnte nicht übernommen werden: {error}"))}
  }
 }
 let gateway = gateway_script();
 for (path,bytes) in [
  ("launcher-v2.ps1",include_bytes!("../../network/launcher-v2.ps1").as_slice()),
  ("model-memory.cjs",include_bytes!("../../network/model-memory.cjs").as_slice()),
  ("runtime-profile.cjs",include_bytes!("../../network/runtime-profile.cjs").as_slice()),
  ("runtime-profile-settings.json",include_bytes!("../../network/runtime-profile-settings.json").as_slice()),
  ("strata-profile-settings.json",include_bytes!("../../network/strata-profile-settings.json").as_slice()),
  ("profile-metadata.cjs",include_bytes!("../../network/profile-metadata.cjs").as_slice()),
  ("check-profile-capabilities.cjs",include_bytes!("../../network/check-profile-capabilities.cjs").as_slice()),
  ("profile-context.cjs",include_bytes!("../../network/profile-context.cjs").as_slice()),
  ("profile-management.cjs",include_bytes!("../../network/profile-management.cjs").as_slice()),
  ("context-settings.json",include_bytes!("../../network/context-settings.json").as_slice()),
  ("model-startup.cjs",include_bytes!("../../network/model-startup.cjs").as_slice()),
  ("network-gateway.cjs",gateway.as_bytes()),
  ("responses-tools.cjs",include_bytes!("../../network/responses-tools.cjs").as_slice()),
  ("gpu-runtime.cjs",include_bytes!("../../network/gpu-runtime.cjs").as_slice()),
  ("strata-runtime.cjs",include_bytes!("../../network/strata-runtime.cjs").as_slice()),
  ("strata-token-preflight.py",include_bytes!("../../network/strata-token-preflight.py").as_slice()),
  ("strata-qwen4-memory.py",include_bytes!("../../network/strata-qwen4-memory.py").as_slice()),
  ("log-retention.cjs",include_bytes!("../../network/log-retention.cjs").as_slice()),
  ("prompt-cache.cjs",include_bytes!("../../network/prompt-cache.cjs").as_slice()),
  ("config/firewall-helper.ps1",include_bytes!("../../network/firewall-helper.ps1").as_slice()),
 ] {
  let path=root.join(path);
  if fs::read(&path).ok().as_deref()!=Some(bytes){fs::write(path,bytes).map_err(|e|e.to_string())?}
 }
 Ok(())
}
pub(crate) fn require_memory_estimator(root: &str) -> Result<(), String> {
    let path = Path::new(root);
    let gpu = crate::gpu_runtime::read(path)?;
    let estimator_missing = [crate::gpu_runtime::Backend::Cuda, crate::gpu_runtime::Backend::Vulkan]
        .into_iter().any(|backend| gpu.uses(backend) && !backend.directory(path).join("llama-fit-params.exe").is_file());
    if read(root)?.is_none() || estimator_missing {
        return Err("Für das RAM-Budget ist eine verwaltete llama.cpp-Laufzeit mit llama-fit-params.exe erforderlich.".into());
    }
    if !path.join("config/model-lifecycle.json").is_file() {
        let lifecycle = crate::model_lifecycle::read(path)?;
        crate::model_lifecycle::write(path, &lifecycle)?;
    }
    Ok(())
}

pub(crate) async fn check_model_memory(root: &str, model: &str) -> Result<(), String> {
    // The managed gateway estimates with the actual backend/device for each request.
    if crate::gpu_runtime::read(Path::new(root))?.managed() { return Ok(()); }
    let text = fs::read_to_string(Path::new(root).join("config/models.ini"))
        .map_err(|_| "Modellprofile konnten nicht gelesen werden.")?;
    if !text.contains("# nms-ram-budget-mib") { return Ok(()); }
    let (root, model) = (root.to_owned(), model.to_owned());
    tauri::async_runtime::spawn_blocking(move || {
        let path = Path::new(&root);
        let result = background_command(&node_path(&root).to_string_lossy())
            .arg(path.join("model-memory.cjs")).arg(path.join("config/models.ini")).arg(model)
            .current_dir(path).stdin(Stdio::null()).output()
            .map_err(|_| "RAM-Prüfung konnte nicht gestartet werden.".to_owned())?;
        if result.status.success() { return Ok(()); }
        let message = String::from_utf8_lossy(&result.stderr);
        let message = message.trim();
        if message.starts_with("RAM-Budget überschritten:") || message.starts_with("Zu wenig freier RAM:")
            || message.starts_with("RAM-Bedarf konnte nicht") || message.starts_with("Für die RAM-Schätzung") {
            return Err(message.to_owned());
        }
        Err("RAM-Prüfung konnte nicht ausgeführt werden.".into())
    }).await.map_err(|_| "RAM-Prüfung konnte nicht ausgeführt werden.".to_owned())?
}

fn rules_present(root:&str,c:&NetworkSettings)->bool {
 let helper=Path::new(root).join("config/firewall-helper.ps1");
 background_command("powershell.exe").args(["-NoLogo","-NoProfile","-NonInteractive","-ExecutionPolicy","Bypass","-File"]).arg(helper).arg("-LanAddress").arg(&c.lan_address).arg("-HttpPort").arg(c.http_port.to_string()).arg("-HttpsPort").arg(c.https_port.to_string()).arg("-Check").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s|s.success()).unwrap_or(false)
}
fn elevate(root:&str,c:&NetworkSettings)->Result<(),String>{
 let helper=Path::new(root).join("config/firewall-helper.ps1");
 let h=helper.to_string_lossy().replace("'","''");
 let script=format!("$ErrorActionPreference='Stop'; try {{$p=Start-Process -FilePath 'powershell.exe' -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList @('-NoLogo','-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File','\"{}\"','-LanAddress','{}','-HttpPort','{}','-HttpsPort','{}'); exit $p.ExitCode}} catch {{exit 1}}",h,c.lan_address,c.http_port,c.https_port);
 let st=background_command("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",&script]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_err(|_|"Windows-Berechtigungsabfrage konnte nicht gestartet werden.".to_owned())?;
 if !st.success(){return Err("Firewall-Freigabe wurde nicht bestätigt oder konnte nicht vollständig eingerichtet werden. Die Servereinstellungen bleiben erhalten; bitte Firewallregeln prüfen.".into())}Ok(())
}
pub(crate) fn apply(root:&str,c:NetworkSettings)->Result<String,String>{
    apply_network(root, c, false)
}

fn apply_network(root: &str, c: NetworkSettings, renew_certificate: bool) -> Result<String, String> {
    let owned = crate::ownership::inspect(root)?;
    if let Some(conflict) = owned.conflict { return Err(conflict); }
    let restart = !renew_certificate || owned.router || owned.gateway;
    let mut renewed = if renew_certificate {
        let ip = validate_network_fields(&c)?;
        // Windows only allows binding an address currently assigned to this PC.
        drop(std::net::TcpListener::bind((ip, 0))
            .map_err(|_| "Die gewählte IPv4-Adresse ist diesem PC nicht zugewiesen.")?);
        Some(crate::certificate::CertificateRenewal::prepare(Path::new(root), ip)?)
    } else {
        validate(&c, root)?;
        None
    };
    let path = file(root);
    let previous = match fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.to_string()),
    };
    let previous_settings = previous.as_ref().and_then(|data| serde_json::from_slice::<NetworkSettings>(data).ok());
    let next = serde_json::to_vec(&c).map_err(|e| e.to_string())?;
    install(root)?;
    let restore_rules = || -> Result<(), String> {
        if let Some(old) = previous_settings.as_ref().filter(|n| n.lan_enabled) {
            if !rules_present(root, old) { elevate(root, old)?; }
        }
        Ok(())
    };
    if c.lan_enabled && !rules_present(root, &c) {
        if let Err(error) = elevate(root, &c) {
            let _ = restore_rules();
            return Err(error);
        }
    }
    if restart {
        if let Err(error) = launcher(root, "stop") {
            let _ = restore_rules();
            return Err(error);
        }
    }
    let change = (|| {
        if let Some(cert) = &mut renewed { cert.install()?; }
        fs::write(&path, next).map_err(|e| e.to_string())?;
        if restart { launcher(root, "start")?; }
        Ok::<(), String>(())
    })();
    if let Err(error) = change {
        let settings_restored = match previous {
            Some(data) => fs::write(&path, data),
            None if path.exists() => fs::remove_file(&path),
            None => Ok(()),
        }.is_ok();
        let cert_restored = renewed.as_mut().is_none_or(|cert| cert.restore().is_ok());
        let firewall_restored = restore_rules().is_ok();
        let restored = settings_restored && cert_restored && firewall_restored
            && (!restart || launcher(root, "start").is_ok());
        return Err(format!("Netzwerkumstellung fehlgeschlagen: {error}. Wiederherstellung: {}",
            if restored { "erfolgreich" } else { "fehlgeschlagen; Serverlogs prüfen" }));
    }
    if renew_certificate {
        return Ok("HTTPS-Zertifikat erneuert. Das neue öffentliche Zertifikat in verbundenen Clients hinterlegen.".into());
    }
    Ok("Netzwerkeinstellungen übernommen. Der Server wurde neu gestartet.".into())
}
#[tauri::command]
pub async fn ensure_firewall_rules(server_root:String)->Result<String,String>{
 let _guard=OperationGuard::acquire()?;
 tauri::async_runtime::spawn_blocking(move||{
  let c=read(&server_root)?.ok_or("Bitte zuerst den Netzwerkzugriff speichern.")?;
  if !c.lan_enabled{return Err("Bitte zuerst den Zugriff im privaten Netzwerk einschalten und übernehmen.".into())}
  validate(&c,&server_root)?;
  sync_discovery(&server_root,false)?;
  if rules_present(&server_root,&c){return Ok("Die Firewallregeln für das private Netzwerk sind bereits eingerichtet.".into())}
  elevate(&server_root,&c)?;
  if !rules_present(&server_root,&c){return Err("Die Firewallregeln konnten nach der Windows-Freigabe nicht bestätigt werden.".into())}
  Ok("Firewallregeln für das private Netzwerk wurden eingerichtet.".into())
 }).await.map_err(|_|"Die Firewallregeln konnten nicht geprüft werden.".to_string())?
}
#[tauri::command]
pub async fn set_network_settings(server_root:String,settings:NetworkSettings)->Result<String,String>{
 let _guard=OperationGuard::acquire()?;
 tauri::async_runtime::spawn_blocking(move||apply(&server_root,settings)).await.map_err(|e|e.to_string())?
}

#[tauri::command]
pub async fn renew_network_certificate(server_root: String, settings: NetworkSettings) -> Result<String, String> {
    let _guard = OperationGuard::acquire()?;
    tauri::async_runtime::spawn_blocking(move || apply_network(&server_root, settings, true))
        .await.map_err(|_| "Zertifikat konnte nicht erneuert werden.".to_string())?
}

#[cfg(test)]
mod tests {
 use super::*;
 #[test]
 fn embedded_launcher_does_not_require_a_specific_model(){
  let script=include_str!("../../network/launcher-v2.ps1");
  assert!(!script.contains("Qwen3.8-27B-UD-IQ3_S.gguf"));
  assert!(script.contains("Test-Path -LiteralPath $preset -PathType Leaf"));
  assert!(script.contains("$root=$PSScriptRoot"));
  assert!(script.contains("Join-Path $root 'runtime\\node.exe'"));
  let firewall=include_str!("../../network/firewall-helper.ps1");
  assert!(firewall.contains("Split-Path -Parent $PSScriptRoot"));
  assert!(firewall.contains("Join-Path $root 'runtime\\node.exe'"));
 }
 #[test]
 fn node_runtime_prefers_installation_over_development_fallback(){
  let root=std::env::temp_dir().join(format!("nms-node-location-{}",std::process::id()));
  std::fs::create_dir_all(root.join("runtime")).unwrap();
  let r=root.to_str().unwrap();assert_eq!(node_path(r),std::path::PathBuf::from(r"C:\Program Files\nodejs\node.exe"));
  std::fs::write(root.join("runtime/node.exe"),b"fixture").unwrap();
  assert_eq!(node_path(r),root.join("runtime/node.exe"));std::fs::remove_file(root.join("runtime/node.exe")).unwrap();
  std::fs::create_dir(root.join("config")).unwrap();std::fs::write(root.join("config/managed-runtime"),b"fixture").unwrap();assert_eq!(node_path(r),root.join("runtime/node.exe"));std::fs::remove_dir_all(root).unwrap();
 }
 #[test]
 fn invalid_ports_and_addresses_are_rejected_before_any_changes(){
  let mut c=NetworkSettings::default();c.http_port=c.https_port;assert!(validate(&c,r"D:\NMS-Fixture\Server").is_err());
  c=NetworkSettings::default();c.lan_address="0.0.0.0".into();assert!(validate(&c,r"D:\NMS-Fixture\Server").is_err());
  c=NetworkSettings::default();c.lan_enabled=true;assert!(validate_network_fields(&c).is_err());
  c.lan_enabled=false;assert_eq!(validate_network_fields(&c).unwrap(),Ipv4Addr::LOCALHOST);
  c.lan_enabled=true;c.lan_address="192.0.2.11".into();assert!(validate(&c,r"D:\NMS-Fixture\Server").unwrap_err().contains("Zertifikat"));
 }
}
