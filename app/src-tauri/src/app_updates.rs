use serde::Serialize;
use serde_json::Value;
use std::time::{Duration, Instant};
use tauri::ipc::Channel;
use tokio::sync::oneshot;
const RELEASE_PATH: &str = "/nemory-forge/nemory-model-server/releases";
const PACKAGE_NAME: &str = "nemory-model-server_x64-setup.exe";
pub(crate) const ENDPOINT: &str = if cfg!(feature = "local-update-test") {
    "http://127.0.0.1:49381/latest.json"
} else {
    "https://github.com/nemory-forge/nemory-model-server/releases/latest/download/latest.json"
};

pub(crate) fn release_asset_url(version: &semver::Version, name: &str) -> String {
    if cfg!(feature = "local-update-test") {
        return format!("http://127.0.0.1:49381/releases/{version}/{name}");
    }
    format!("https://github.com{RELEASE_PATH}/download/v{version}/{name}")
}

pub(crate) fn package_url(version: &semver::Version) -> String {
    release_asset_url(version, PACKAGE_NAME)
}

fn release_asset_name(url: &reqwest::Url) -> Option<&str> {
    if !update_https(url) || url.host_str() != Some("github.com") || url.query().is_some() {
        return None;
    }
    let path = url.path().strip_prefix(RELEASE_PATH)?;
    if path == "/latest/download/latest.json" {
        return Some("latest.json");
    }
    let (version, asset) = path.strip_prefix("/download/v")?.split_once('/')?;
    semver::Version::parse(version).ok()?;
    matches!(asset, "latest.json" | PACKAGE_NAME | "nemory-model-server_x64-setup.exe.sig").then_some(asset)
}

fn update_https(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

fn update_redirect_allowed(previous: &reqwest::Url, next: &reqwest::Url) -> bool {
    let Some(asset) = release_asset_name(previous) else { return false };
    if !update_https(next) {
        return false;
    }
    match next.host_str() {
        Some("github.com") => release_asset_name(next) == Some(asset),
        Some("release-assets.githubusercontent.com") => !next.path().is_empty(),
        _ => false,
    }
}

pub(crate) fn update_client() -> reqwest::ClientBuilder {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::custom(|redirect| {
        let previous = redirect.previous();
        if previous.len() <= 3
            && previous.last().is_some_and(|url| update_redirect_allowed(url, redirect.url()))
        {
            redirect.follow()
        } else {
            redirect.error("Update-Weiterleitung ist nicht vertrauenswürdig.")
        }
    }))
}
pub(crate) fn build_version()->&'static str { option_env!("NMS_BUILD_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")) }
pub(crate) fn public_key()->Option<&'static str> {
    if cfg!(feature="local-update-test") {
        Some(include_str!("../tests/fixtures/update-test.pub"))
    } else {
        option_env!("NMS_UPDATE_PUBLIC_KEY").filter(|key|!key.trim().is_empty()&&key.trim()!=include_str!("../tests/fixtures/update-test.pub").trim())
    }
}

#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct UpdateStatus { current_version:String, available_version:Option<String>, state:&'static str, install_ready:bool, notes:Option<String>, notes_en:Option<String>, #[serde(skip)] package:Option<(String,String)> }

fn release_notes(manifest: &Value, field: &str) -> Option<String> {
    let text = manifest.get(field)?.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    let mut chars = text.chars();
    let mut excerpt: String = chars.by_ref().take(600).collect();
    if chars.next().is_some() {
        excerpt.truncate(excerpt.trim_end().len());
        excerpt.push('…');
    }
    Some(excerpt)
}

fn interpret(value:&Value,current:&str)->Result<UpdateStatus,String>{
 let current_version=semver::Version::parse(current).map_err(|_|"Installierte Version ist ungültig.")?;
 let raw=value.get("version").and_then(Value::as_str).ok_or("Versionsangabe im Update-Manifest fehlt.")?;
 let version=semver::Version::parse(raw.strip_prefix('v').unwrap_or(raw)).map_err(|_|"Versionsangabe im Update-Manifest ist ungültig.")?;
 if let Some(date)=value.get("pub_date"){let date=date.as_str().ok_or("Veröffentlichungsdatum ist ungültig.")?;time::OffsetDateTime::parse(date,&time::format_description::well_known::Rfc3339).map_err(|_|"Veröffentlichungsdatum ist ungültig.")?;}
 let p=value.get("platforms").and_then(|p|p.get("windows-x86_64")).ok_or("Das Update für Windows x64 fehlt.")?;
 let signature=p.get("signature").and_then(Value::as_str).filter(|s|!s.trim().is_empty()&&s.len()<16384).ok_or("Die Update-Signatur fehlt oder ist ungültig.")?;

 let url = p.get("url").and_then(Value::as_str).ok_or("Die Adresse des Updatepakets ist ungültig.")?;
 if url != package_url(&version) { return Err("Die Adresse des Updatepakets ist nicht vertrauenswürdig.".into()); }
 let available=version.cmp_precedence(&current_version).is_gt();
 let (notes, notes_en) = if available || version == current_version {
     (release_notes(value, "notes"), release_notes(value, "notes_en"))
 } else {
     (None, None)
 };
 Ok(UpdateStatus{current_version:current.into(),available_version:Some(version.to_string()),state:if available{"available"}else{"current"},install_ready:public_key().is_some(),notes,notes_en,package:Some((url.to_string(),signature.to_owned()))})
}
async fn fetch(endpoint:&str,current:&str)->Result<UpdateStatus,String>{
 let client=update_client().user_agent("Nemory-Model-Server/update-check").timeout(Duration::from_secs(15)).build().map_err(|_|"Updateprüfung konnte nicht vorbereitet werden.")?;
 let mut response=client.get(endpoint).send().await.map_err(|_|"Updatequelle ist nicht erreichbar. Bitte Internetverbindung prüfen.")?;
 if response.status()==reqwest::StatusCode::NOT_FOUND{return Ok(UpdateStatus{current_version:current.into(),available_version:None,state:"unpublished",install_ready:false,notes:None,notes_en:None,package:None})}
 if !response.status().is_success(){return Err(format!("Updatequelle antwortet mit HTTP {}.",response.status().as_u16()))}
 if response.content_length().is_some_and(|v|v>65536){return Err("Update-Manifest ist zu groß.".into())}
 let mut bytes=Vec::new();while let Some(chunk)=response.chunk().await.map_err(|_|"Update-Manifest konnte nicht gelesen werden.")?{if bytes.len()+chunk.len()>65536{return Err("Update-Manifest ist zu groß.".into())}bytes.extend_from_slice(&chunk);}
 let value=serde_json::from_slice(&bytes).map_err(|_|"Update-Manifest ist ungültig.")?;interpret(&value,current)
}
#[tauri::command]
pub async fn check_app_update(app:tauri::AppHandle)->Result<UpdateStatus,String>{{let _=app;let mut status=fetch(ENDPOINT,build_version()).await?;status.install_ready &= registered_helper().is_ok();Ok(status)}}
#[cfg(test)] mod tests{
 use super::*;use serde_json::json;
 fn manifest(version:&str)->Value{json!({"version":version,"pub_date":"2026-11-19T10:00:00Z","platforms":{"windows-x86_64":{"url":package_url(&semver::Version::parse(version).unwrap_or_else(|_| semver::Version::new(1,0,0))),"signature":"test-signature"}}})}
 #[test]
 fn github_update_redirects_stay_with_release_assets() {
     let url = |raw: &str| reqwest::Url::parse(raw).unwrap();
     let feed = url("https://github.com/nemory-forge/nemory-model-server/releases/latest/download/latest.json");
     let tagged = url("https://github.com/nemory-forge/nemory-model-server/releases/download/v1.0.21/latest.json");
     let cdn = url("https://release-assets.githubusercontent.com/github-production-release-asset/asset?token=short-lived");
     assert!(update_redirect_allowed(&feed, &tagged));
     assert!(update_redirect_allowed(&tagged, &cdn));
     for other in [
         "https://github.com/other/nemory-model-server/releases/download/v1.0.21/latest.json",
         "https://github.com/nemory-forge/nemory-model-server/releases/download/v1.0.21/nemory-model-server_x64-setup.exe",
         "https://raw.githubusercontent.com/nemory-forge/nemory-model-server/main/latest.json",
         "http://release-assets.githubusercontent.com/asset",
         "https://release-assets.githubusercontent.com:8443/asset",
     ] {
         assert!(!update_redirect_allowed(&tagged, &url(other)));
     }
     assert!(!update_redirect_allowed(&cdn, &tagged));
     let mut mismatched = manifest("1.0.21");
     mismatched["platforms"]["windows-x86_64"]["url"] = json!(package_url(&semver::Version::new(1,0,22)));
     assert!(interpret(&mismatched, "1.0.20").is_err());
 }
 #[test]
 fn reads_short_optional_notes_for_newer_versions() {
     let mut latest = manifest("0.1.13");
     assert_eq!(interpret(&latest, "0.1.12").unwrap().notes, None);
     for invalid in [json!("   "), json!(["Not a string"])] {
         latest["notes"] = invalid;
         assert_eq!(interpret(&latest, "0.1.12").unwrap().notes, None);
     }
     latest["notes"] = json!("  - Fortschritt sichtbar\n- Neustart bestätigt  ");
     assert_eq!(interpret(&latest, "0.1.12").unwrap().notes.as_deref(), Some("- Fortschritt sichtbar\n- Neustart bestätigt"));
     assert!(interpret(&latest, "0.1.13").unwrap().notes.is_some());
     assert_eq!(interpret(&latest, "0.1.14").unwrap().notes, None);
     latest["notes"] = json!("Ä".repeat(601));
     let notes = interpret(&latest, "0.1.12").unwrap().notes.unwrap();
     assert_eq!(notes, format!("{}…", "Ä".repeat(600)));
 }
 #[test]
 fn reads_english_release_notes_independently() {
     let mut latest = manifest("0.1.17");
     latest["notes"] = json!("Neue Version");
     latest["notes_en"] = json!("  - New version\n- Manual updated  ");
     for current in ["0.1.16", "0.1.17"] {
         let status = interpret(&latest, current).unwrap();
         assert_eq!(status.notes.as_deref(), Some("Neue Version"));
         assert_eq!(status.notes_en.as_deref(), Some("- New version\n- Manual updated"));
     }
     assert_eq!(interpret(&latest, "0.1.18").unwrap().notes_en, None);
     latest["notes_en"] = json!(["Invalid"]);
     let status = interpret(&latest, "0.1.16").unwrap();
     assert_eq!(status.notes.as_deref(), Some("Neue Version"));
     assert_eq!(status.notes_en, None);
 }
 #[test]fn compares_semver_and_validates_manifest(){assert_eq!(interpret(&manifest("0.1.1"),"0.1.0").unwrap().state,"available");assert_eq!(interpret(&manifest("0.1.0"),"0.1.0").unwrap().state,"current");assert_eq!(interpret(&manifest("0.1.0-alpha.1"),"0.1.0").unwrap().state,"current");assert!(interpret(&manifest("invalid"),"0.1.0").is_err());let mut v=manifest("1.0.0");v["platforms"]["windows-x86_64"]["url"]=json!("https://example.com/a.exe");assert!(interpret(&v,"0.1.0").is_err());v=manifest("1.0.0");v["platforms"]["windows-x86_64"]["signature"]=json!("");assert!(interpret(&v,"0.1.0").is_err());}
 #[tokio::test]async fn reports_404_as_unpublished(){use std::{net::TcpListener,io::{Read,Write}};let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();let t=std::thread::spawn(move||{let(mut s,_)=listener.accept().unwrap();let mut buf=[0;1024];let _=s.read(&mut buf);s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();});let status=fetch(&format!("http://{addr}/latest.json"),"0.1.0").await.unwrap();assert_eq!(status.state,"unpublished");t.join().unwrap();}
}

/// Verify Tauri's base64-wrapped Minisign signature without loading the
/// (potentially multi-gigabyte) installer into memory. The key is selected by
/// the trusted application, never supplied by the update manifest.
pub(crate) fn verify_tauri_signature(mut file:impl std::io::Read, public_key:&str, signature:&str, expected_version:&str)->Result<(),String>{
 use base64::Engine;
 let decode=|text:&str|->Result<String,String>{let decoded=base64::engine::general_purpose::STANDARD.decode(text.trim()).map_err(|_|"Update-Signatur ist ungültig.")?;String::from_utf8(decoded).map_err(|_|"Update-Signatur ist ungültig.".into())};
 if public_key.len()>4096||signature.len()>16384{return Err("Update-Signatur ist ungültig.".into())}
 let key=minisign_verify::PublicKey::decode(&decode(public_key)?).map_err(|_|"Update-Prüfschlüssel ist ungültig.")?;
 let sig=minisign_verify::Signature::decode(&decode(signature)?).map_err(|_|"Update-Signatur ist ungültig.")?;
 let mut verifier=key.verify_stream(&sig).map_err(|_|"Update-Signatur kann nicht geprüft werden.")?;
 let mut buf=[0u8;65536];loop{let n=file.read(&mut buf).map_err(|_|"Updatepaket ist nicht lesbar.")?;if n==0{break}verifier.update(&buf[..n]);}
 verifier.finalize().map_err(|_|"Update-Signatur ist ungültig oder das Paket wurde verändert.")?;
 // Trusted comments are authenticated by the global Minisign signature.
 let versions:Vec<_>=sig.trusted_comment().split_whitespace().filter_map(|part|part.strip_prefix("version:")).collect();
 if versions.len()!=1||versions[0]!=expected_version.trim_start_matches('v'){return Err("Die signierte Version stimmt nicht mit dem Update-Manifest überein.".into())}
 Ok(())
}
#[cfg(test)]mod signature_tests{
 use super::verify_tauri_signature;
 const KEY:&str=include_str!("../tests/fixtures/update-test.pub");
 const SIG:&str=include_str!("../tests/fixtures/update-test.sig");
 const FILE:&[u8]=include_bytes!("../tests/fixtures/update-test.bin");
 #[test]fn signed_update_fixture_succeeds_and_tampering_is_rejected(){
  assert!(verify_tauri_signature(FILE,KEY,SIG,"0.1.1").is_ok());
  assert!(verify_tauri_signature(&b"altered"[..],KEY,SIG,"0.1.1").is_err());
  assert!(verify_tauri_signature(FILE,KEY,SIG,"0.1.2").is_err());
  assert!(verify_tauri_signature(FILE,KEY,"invalid","0.1.1").is_err());
  use base64::Engine;
  let mut raw=base64::engine::general_purpose::STANDARD.decode(SIG.trim()).unwrap();
  let comment=b"version:0.1.1";let pos=raw.windows(comment.len()).position(|w|w==comment).unwrap();raw[pos+comment.len()-1]=b'2';
  let forged=base64::engine::general_purpose::STANDARD.encode(raw);
  assert!(verify_tauri_signature(FILE,KEY,&forged,"0.1.2").is_err());
 }
}

#[cfg(test)]
#[test]
#[ignore = "reads a 1.6 GiB locally signed test installer; no installation or network"]
fn verify_full_local_test_installer_and_reject_altered_signature(){
 use std::path::Path;use base64::Engine;
 let root=Path::new(r"E:\Development\Tools\NemoryModelServer\nms-signed-update-test");
 let key=include_str!("../tests/fixtures/update-test.pub");
 let sig=std::fs::read_to_string(root.join("nemory-model-server_x64-setup.exe.sig")).unwrap();
 let exe=root.join("nemory-model-server_x64-setup.exe");
 assert!(verify_tauri_signature(std::fs::File::open(&exe).unwrap(),key,&sig,"0.1.0").is_ok());
 let mut decoded=base64::engine::general_purpose::STANDARD.decode(sig.trim()).unwrap();
 let comment=b"version:0.1.0";let at=decoded.windows(comment.len()).position(|v|v==comment).unwrap();
 decoded[at+comment.len()-1]=b'1';
 let invalid=base64::engine::general_purpose::STANDARD.encode(decoded);
 assert!(verify_tauri_signature(std::fs::File::open(&exe).unwrap(),key,&invalid,"0.1.1").is_err());
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "phase", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AppUpdateProgress {
    Checking,
    Downloading { downloaded_bytes: u64, total_bytes: Option<u64> },
    Verifying,
    AwaitingRestart,
    Installing,
}

/// Stream a candidate into an already securely created file, then verify the
/// complete bytes against the trusted key and signed version before returning.
/// The elevated helper independently verifies its own protected copy.
pub(crate) async fn download_verified_into(
 client:&reqwest::Client,url:&str,mut output:std::fs::File,
 public_key:&str,signature:&str,version:&str,report:impl Fn(AppUpdateProgress),
)->Result<std::fs::File,String>{
 use std::io::{Write,Seek,SeekFrom};
 const LIMIT:u64=8*1024*1024*1024;
 let mut response=client.get(url).send().await.map_err(|_|"Updatepaket konnte nicht heruntergeladen werden. Bitte Verbindung prüfen.")?;
 if !response.status().is_success(){return Err(format!("Download des Updatepakets meldet HTTP {}.",response.status().as_u16()))}
 let size=response.content_length();
 if size.is_some_and(|n|n>LIMIT){return Err("Das Updatepaket ist zu groß.".into())}
 let mut total=0u64;
 report(AppUpdateProgress::Downloading { downloaded_bytes: 0, total_bytes: size });
 let mut last_report=Instant::now();
 while let Some(chunk)=response.chunk().await.map_err(|_|"Download des Updatepakets wurde unterbrochen.")?{
  total=total.checked_add(chunk.len() as u64).ok_or("Das Updatepaket ist zu groß.")?;
  if total>LIMIT{return Err("Das Updatepaket ist zu groß.".into())}
  output.write_all(&chunk).map_err(|_|"Updatepaket konnte nicht gespeichert werden.")?;
  if last_report.elapsed()>=Duration::from_millis(100)&&size!=Some(total){
   report(AppUpdateProgress::Downloading { downloaded_bytes: total, total_bytes: size });
   last_report=Instant::now();
  }
 }
 output.flush().map_err(|_|"Updatepaket konnte nicht gespeichert werden.")?;
 report(AppUpdateProgress::Downloading { downloaded_bytes: total, total_bytes: Some(total) });
 report(AppUpdateProgress::Verifying);
 output.seek(SeekFrom::Start(0)).map_err(|_|"Updatepaket konnte nicht gelesen werden.")?;
 verify_tauri_signature(&mut output,public_key,signature,version)?;
 output.seek(SeekFrom::Start(0)).map_err(|_|"Updatepaket konnte nicht gelesen werden.")?;
 Ok(output)
}
#[cfg(test)]
mod download_tests{
 use super::*;use std::io::{Read,Write};use std::net::TcpListener;
 #[tokio::test]
 async fn accepts_verified_download_and_rejects_invalid_signature(){
  let key=include_str!("../tests/fixtures/update-test.pub");let sig=include_str!("../tests/fixtures/update-test.sig");let bytes=include_bytes!("../tests/fixtures/update-test.bin");
  for (valid,alter) in [(true,false),(false,false),(false,true)]{
   let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
   let server=std::thread::spawn(move||{let(mut socket,_)=listener.accept().unwrap();let mut request=[0;1024];let _=socket.read(&mut request);let mut data=bytes.to_vec();if alter{data[0]^=1}write!(socket,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",data.len()).unwrap();socket.write_all(&data).unwrap()});
   let path=std::env::temp_dir().join(format!("nms-download-{}-{}",std::process::id(),getrandom::u64().unwrap()));
   let out=std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).unwrap();
   let client=reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
   let progress=std::cell::RefCell::new(Vec::new());
   let result=download_verified_into(&client,&format!("http://{addr}/test"),out,key,if valid||alter{sig}else{"invalid"},"0.1.1",|event|progress.borrow_mut().push(event)).await;
   let progress=progress.into_inner();
   let total=bytes.len() as u64;
   assert_eq!(progress.first(),Some(&AppUpdateProgress::Downloading { downloaded_bytes: 0, total_bytes: Some(total) }));
   assert_eq!(progress[progress.len()-2..],[AppUpdateProgress::Downloading { downloaded_bytes: total, total_bytes: Some(total) },AppUpdateProgress::Verifying]);
   assert_eq!(result.is_ok(),valid);drop(result);server.join().unwrap();std::fs::remove_file(path).unwrap();
  }
 }
}

fn update_registry_path() -> String {
    use crate::localization::{INSTALL_REGISTRY_NAME, INSTALL_REGISTRY_PARENT};
    format!("{INSTALL_REGISTRY_PARENT}\\{INSTALL_REGISTRY_NAME}")
}

fn registry()->Result<winreg::RegKey,String>{
    use winreg::enums::{HKEY_LOCAL_MACHINE,KEY_READ,KEY_WOW64_64KEY};
    winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(update_registry_path(),KEY_READ|KEY_WOW64_64KEY)
        .map_err(|_|"In-App-Updates benötigen eine installierte Version.".into())
}

fn registered_helper()->Result<(std::path::PathBuf,[u8;32]),String>{
    #[derive(serde::Deserialize)]
    struct Entry { relative:std::path::PathBuf, sha256:[u8;32] }
    let registry=registry()?;
    if registry.get_value::<String,_>("NmsOwner").ok().as_deref()!=Some("Nemory Model Server self-installer v1"){return Err("Unbekannter Windows-Installationseintrag.".into())}
    let location:String=registry.get_value("InstallLocation").map_err(|_|"Der registrierte Installationsordner fehlt.")?;
    let target=std::path::PathBuf::from(location);
    let exe=std::env::current_exe().map_err(|_|"Die laufende App konnte nicht zugeordnet werden.")?;
    if dunce::canonicalize(&exe).ok()!=Some(target.join("app.exe")) {
        return Err("Diese App gehört nicht zur registrierten Installation.".into());
    }
    let list:String=registry.get_value("NmsFiles").map_err(|_|"Die registrierte Programmliste fehlt.")?;
    let files:Vec<Entry>=serde_json::from_str(&list).map_err(|_|"Die registrierte Programmliste ist ungültig.")?;
    let worker=files.into_iter().find(|entry|entry.relative==std::path::Path::new("uninstall.exe")).ok_or("Der registrierte Updatehelfer fehlt.")?;
    Ok((target.join("uninstall.exe"),worker.sha256))
}

struct DownloadPath(std::path::PathBuf);
impl Drop for DownloadPath { fn drop(&mut self){let _=std::fs::remove_file(&self.0);} }

struct PreparedUpdate {
    version: String,
    signature: String,
    id: String,
    file: std::fs::File,
    path: DownloadPath,
}

async fn prepare_update(version:String,report:impl Fn(AppUpdateProgress))->Result<PreparedUpdate,String>{
    report(AppUpdateProgress::Checking);
    let key=public_key().ok_or("Für diesen Build ist kein Update-Prüfschlüssel hinterlegt.")?;
    registered_helper()?;
    if crate::tray::active_download(){return Err("Bitte laufende Modell-Downloads abschließen oder pausieren.".into())}
    let candidate=fetch(ENDPOINT,build_version()).await?;
    if candidate.state!="available"||candidate.available_version.as_deref()!=Some(&version){
        return Err("Das ausgewählte Update ist nicht mehr verfügbar. Bitte erneut nach Updates suchen.".into());
    }
    let (url,signature)=candidate.package.ok_or("Das Updatepaket fehlt im Manifest.")?;
    let mut random=[0u8;16];
    getrandom::fill(&mut random).map_err(|_|"Temporäre Datei konnte nicht vorbereitet werden.")?;
    let id:String=random.iter().map(|b|format!("{b:02x}")).collect();
    let path=std::env::temp_dir().join(format!("nms-update-{id}.bin"));
    let output=std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path)
        .map_err(|_|"Temporäre Update-Datei konnte nicht angelegt werden.")?;
    let path=DownloadPath(path);
    let client=update_client().connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(60))
        .timeout(Duration::from_secs(1800)).build().map_err(|_|"Download konnte nicht vorbereitet werden.")?;
    let file=download_verified_into(&client,&url,output,key,&signature,&version,report).await?;
    Ok(PreparedUpdate { version, signature, id, path, file })
}

async fn launch_update(prepared:PreparedUpdate,language:Option<String>)->Result<(),String>{
    if crate::tray::active_download(){return Err("Bitte laufende Modell-Downloads abschließen oder pausieren.".into())}
    let (worker,hash)=registered_helper()?;
    tauri::async_runtime::spawn_blocking(move||{
        use std::ffi::OsStr;
        let PreparedUpdate { version, signature, id, path, file } = prepared;
        // The elevated helper opens the source with read-only sharing.
        drop(file);
        let pid=std::process::id().to_string();
        let args=[OsStr::new("--nms-update"),path.0.as_os_str(),OsStr::new(&signature),OsStr::new(&version),OsStr::new(&pid),OsStr::new(&id)];
        let result=crate::self_install_elevation::launch_registered(&worker,&args,&hash)?;
        if result!=0{return Err("Der Updatehelfer hat die Installation abgelehnt.".into())}
        if let Some(language)=language { let _=schedule_app_reopen(&id,&language); }
        Ok(())
    }).await.map_err(|_|"Windows-Updatehelfer konnte nicht gestartet werden.".to_string())?
}

#[derive(Default)]
pub struct RestartApproval(std::sync::Mutex<Option<oneshot::Sender<bool>>>);

#[tauri::command]
pub fn confirm_app_update_restart(approval:tauri::State<'_,RestartApproval>,confirmed:bool)->Result<(),String>{
    let sender=approval.0.lock().map_err(|_|"Die Neustartbestätigung ist nicht verfügbar.")?
        .take().ok_or("Es steht kein App-Neustart aus.")?;
    sender.send(confirmed).map_err(|_|"Es steht kein App-Neustart aus.".into())
}

#[tauri::command]
pub async fn install_app_update(
    app:tauri::AppHandle,approval:tauri::State<'_,RestartApproval>,version:String,language:String,
    on_progress:Channel<AppUpdateProgress>,
)->Result<(),String>{
    static BUSY:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
    if BUSY.swap(true,std::sync::atomic::Ordering::AcqRel){return Err("Ein Update wird bereits vorbereitet.".into())}
    let result=async {
        let report=|event|{let _=on_progress.send(event);};
        let prepared=prepare_update(version,&report).await?;
        let (sender,reply)=oneshot::channel();
        *approval.0.lock().map_err(|_|"Die Neustartbestätigung ist nicht verfügbar.")?=Some(sender);
        report(AppUpdateProgress::AwaitingRestart);
        let answer=tokio::time::timeout(Duration::from_secs(1800),reply).await;
        approval.0.lock().map_err(|_|"Die Neustartbestätigung ist nicht verfügbar.")?.take();
        match answer {
            Ok(Ok(false))=>Ok(false),
            Ok(Ok(true))=>{
                report(AppUpdateProgress::Installing);
                launch_update(prepared,Some(language)).await?;
                Ok(true)
            }
            _=>Err("Die Neustartbestätigung für das Update ist abgelaufen.".into()),
        }
    }.await;
    if matches!(result,Ok(true)){app.exit(0)}else{BUSY.store(false,std::sync::atomic::Ordering::Release)}
    result.map(|_|())
}

#[cfg(feature="local-update-test")]
pub(crate) fn test_install(version:String)->Result<(),String>{
    tauri::async_runtime::block_on(async {
        let prepared=prepare_update(version,|_|{}).await?;
        launch_update(prepared,None).await
    })
}

fn schedule_app_reopen(id:&str,language:&str)->Result<(),String>{
    use std::{os::windows::ffi::OsStringExt,process::Stdio};
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buffer=vec![0u16;32768];
    let count=unsafe{GetSystemDirectoryW(buffer.as_mut_ptr(),buffer.len() as u32)} as usize;
    if count==0||count>=buffer.len(){return Err("Windows-Systemordner ist nicht verfügbar.".into())}
    let system_dir=std::path::PathBuf::from(std::ffi::OsString::from_wide(&buffer[..count]));
    let shell=system_dir.join("WindowsPowerShell/v1.0/powershell.exe");
    let exe=std::env::current_exe().map_err(|_|"Der App-Pfad ist nicht verfügbar.")?;
    let script=include_str!("app_update_status.ps1");
    crate::background_command(&shell.to_string_lossy()).args(["-NoLogo","-NoProfile","-NonInteractive","-STA","-Command",script])
        // The watcher must not hold the installation directory open while the worker replaces files.
        .current_dir(system_dir)
        .env("NMS_REOPEN_REG",update_registry_path()).env("NMS_REOPEN_ID",id).env("NMS_REOPEN_EXE",exe)
        .env("NMS_REOPEN_LANGUAGE",language)
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        .map(|_|()).map_err(|_|"Die App kann nach dem Update nicht automatisch geöffnet werden.".into())
}
