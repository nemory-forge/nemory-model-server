use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{fs,io::{Read,Write},path::{Path,PathBuf},sync::{Arc,Mutex,OnceLock,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};

pub(crate) fn client(token:Option<&str>)->Result<reqwest::Client,String>{
 let mut headers=reqwest::header::HeaderMap::new();if let Some(token)=token.map(str::trim).filter(|x|!x.is_empty()) {
  let mut value=reqwest::header::HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_|"Ungültiges Hugging-Face-Token.")?;value.set_sensitive(true);headers.insert(reqwest::header::AUTHORIZATION,value);
 }
 reqwest::Client::builder().redirect(reqwest::redirect::Policy::custom(|attempt|{if attempt.url().scheme()!="https"{attempt.error("HTTPS erforderlich")}else if attempt.previous().len()>=10{attempt.error("Zu viele Weiterleitungen")}else{attempt.follow()}})).default_headers(headers).connect_timeout(Duration::from_secs(20)).read_timeout(Duration::from_secs(60)).build().map_err(|_|"Netzwerk konnte nicht initialisiert werden.".into())
}
pub(crate) fn repository(repo:&str)->Result<(),String>{let parts:Vec<_>=repo.split('/').collect();if parts.len()!=2||parts.iter().any(|p|p.is_empty()||p.len()>96||!p.chars().all(|c|c.is_ascii_alphanumeric()||"-_.".contains(c))||*p=="."||*p==".."){return Err("Ungültige Repository-ID.".into())}Ok(())}
pub(crate) fn url(repo:&str,kind:&str,revision:Option<&str>,filename:Option<&str>)->Result<reqwest::Url,String>{
 repository(repo)?;let mut u=reqwest::Url::parse("https://huggingface.co/").map_err(|_|"Ungültige URL.")?;
 {let mut seg=u.path_segments_mut().map_err(|_|"Ungültige URL.")?;if kind=="metadata"||kind=="tree"{seg.extend(["api","models"]);}for p in repo.split('/'){seg.push(p);}if kind=="metadata" {if let Some(rev)=revision {seg.push("revision");seg.push(rev);}}if kind=="tree"{seg.push("tree");seg.push(revision.ok_or("Revision fehlt.")?);}if kind=="download"{seg.push("resolve");seg.push(revision.ok_or("Revision fehlt.")?);for p in filename.ok_or("Dateiname fehlt.")?.split('/'){seg.push(p);}}}
 Ok(u)
}
pub(crate) async fn response_json(c:&reqwest::Client,u:reqwest::Url)->Result<Value,String>{let r=c.get(u).header("User-Agent","Nemory-Model-Server/0.1").send().await.map_err(|_|"Hugging Face ist nicht erreichbar.".to_owned())?;if !r.status().is_success(){return Err(hub_status_error("Hugging Face meldet",r.status()))}r.json().await.map_err(|_|"Ungültige Antwort von Hugging Face.".into())}
fn hub_status_error(message: &str, status: reqwest::StatusCode) -> String {
    let response = format!("{message} HTTP {}.",status.as_u16());
    if matches!(status,reqwest::StatusCode::UNAUTHORIZED|reqwest::StatusCode::FORBIDDEN) {
        return format!("{response} Bitte Repository-Freigabe und Hugging-Face-Token prüfen.");
    }
    response
}
pub(crate) async fn tree_files(c:&reqwest::Client,repo:&str,revision:&str)->Result<(Vec<Value>,bool),String>{
 let mut next=Some(url(repo,"tree",Some(revision),None)?);if let Some(u)=next.as_mut(){u.query_pairs_mut().append_pair("recursive","true").append_pair("expand","true").append_pair("limit","100");}
 let mut all=Vec::new();let mut pages=0;
 while let Some(u)=next {
  if pages>=50{return Ok((all,true))}pages+=1;
  let r=c.get(u).header("User-Agent","Nemory-Model-Server/0.1").send().await.map_err(|_|"Hugging Face ist nicht erreichbar.")?;
  if !r.status().is_success(){return Err(hub_status_error("Dateiliste nicht verfügbar:",r.status()))}
  let link=r.headers().get(reqwest::header::LINK).and_then(|v|v.to_str().ok()).map(str::to_owned);
  let page:Vec<Value>=r.json().await.map_err(|_|"Ungültige Dateiliste.")?;all.extend(page);
  next=link.and_then(|s|s.split(',').find(|part|part.contains("rel=\"next\"")).and_then(|p|p.split('<').nth(1)).and_then(|p|p.split('>').next()).and_then(|s|reqwest::Url::parse(s).ok()).filter(|u|u.scheme()=="https"&&u.host_str()==Some("huggingface.co")));
 }
 Ok((all,false))
}
pub(crate) fn model_pipeline(metadata: &Value) -> Option<&str> {
    metadata["pipeline_tag"].as_str().filter(|tag| !tag.trim().is_empty())
        .or_else(|| metadata.pointer("/cardData/pipeline_tag")?.as_str().filter(|tag| !tag.trim().is_empty()))
}

pub(crate) fn model_tags(metadata: &Value) -> Vec<String> {
    let mut tags: Vec<String> = [&metadata["tags"], &metadata["cardData"]["tags"]]
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    tags.sort_unstable();
    tags.dedup();
    tags
}

pub(crate) fn declared_base_model(metadata: &Value) -> Option<&str> {
    let id = metadata.get("id")?.as_str()?;
    let card = metadata.pointer("/cardData/base_model");
    let card_base = match card {
        Some(Value::String(base)) => Some(base.as_str()),
        Some(Value::Array(bases)) if bases.len() == 1 => bases[0].as_str(),
        Some(Value::Array(bases)) if bases.len() > 1 => return None,
        _ => None,
    };
    let tag_bases = metadata.get("tags").and_then(Value::as_array).into_iter().flatten()
        .filter_map(Value::as_str)
        .filter_map(|tag| tag.strip_prefix("base_model:"))
        .map(|tag| tag.rsplit(':').next().unwrap_or(tag));
    let mut bases = card_base.into_iter().chain(tag_bases);
    let base = bases.next()?;
    if base.eq_ignore_ascii_case(id) || repository(base).is_err() || !bases.all(|other| other.eq_ignore_ascii_case(base)) {
        return None;
    }
    Some(base)
}

#[test]
fn base_badges_follow_only_one_declared_source() {
    let record = |tags: &[&str]| json!({"id":"a/variant", "tags":tags});
    assert_eq!(declared_base_model(&record(&["base_model:quantized:Qwen/source", "base_model:Qwen/source"])), Some("Qwen/source"));
    assert_eq!(declared_base_model(&json!({"id":"a/variant", "cardData":{"base_model":"Qwen/source"}})), Some("Qwen/source"));
    assert_eq!(declared_base_model(&json!({"id":"a/variant", "cardData":{"base_model":["Qwen/source"]}})), Some("Qwen/source"));
    assert_eq!(declared_base_model(&record(&["base_model:quantized:a/variant"])), None);
    assert_eq!(declared_base_model(&record(&["base_model:merge:a/one", "base_model:merge:b/two"])), None);
    assert_eq!(declared_base_model(&json!({"id":"a/variant", "cardData":{"base_model":"Qwen/source"},"tags":["base_model:a/other"]})), None);
}

#[tauri::command]
pub async fn hub_details(repo:String,hf_token:Option<String>)->Result<Value,String>{
 let c=client(hf_token.as_deref())?;let meta=response_json(&c,url(&repo,"metadata",None,None)?).await?;
 let revision=meta["sha"].as_str().ok_or("Repository-Revision fehlt.")?;
 if revision.len()!=40||!revision.chars().all(|x|x.is_ascii_hexdigit()){return Err("Ungültige Repository-Revision.".into())}
 let public = client(None)?;
 let (entries,readme,base_model,template)=tokio::join!(tree_files(&c,&repo,revision),read_card_text(&c,&repo,revision),read_base_model(&public,declared_base_model(&meta)),read_model_template(&c,&repo,revision,&meta));let (entries,truncated)=entries?;
 let canonical_repo=meta["id"].as_str().unwrap_or(&repo);
 let (registry_sequence,registered)=crate::package_registry::catalog(&repo,canonical_repo);
 let list:Vec<_>=entries.iter().filter_map(|entry|{
     let path=entry["path"].as_str().filter(|_|entry["type"]=="file")?;
     let role=crate::package_registry::catalog_role(&registered,canonical_repo,revision,path)
         .or_else(||crate::package_registry::catalog_role(&registered,&repo,revision,path));
     if role.is_none() && !downloadable_file(path) {return None;}
     Some(json!({"path":path,"size":entry["size"],"sha256":entry.pointer("/lfs/oid"),
         "role":role.unwrap_or_else(||crate::model_package_recipe::file_role(path))}))
 }).collect();
 Ok(json!({"id":meta["id"],"revision":revision,"gated":meta["gated"],"pipeline":model_pipeline(&meta),"card":meta["cardData"],"tags":model_tags(&meta),"gguf":{"architecture":meta.pointer("/gguf/architecture"),"total":meta.pointer("/gguf/total"),"context_length":meta.pointer("/gguf/context_length")},"readme":readme,"hubTemplate":template,"baseModel":base_model,"downloads":meta["downloads"],"files":list,"limitReached":truncated,
     "registeredVariants":registered,"registrySequence":registry_sequence}))
}

async fn read_card_text(client: &reqwest::Client, repo: &str, revision: &str) -> Option<String> {
    read_repo_text(client,repo,revision,"README.md",262_144,true).await
}

async fn read_repo_text(client: &reqwest::Client, repo: &str, revision: &str, filename: &str, limit: usize, truncate: bool) -> Option<String> {
    let url = url(repo, "download", Some(revision), Some(filename)).ok()?;
    let mut response = client.get(url).timeout(Duration::from_secs(8)).send().await.ok()?.error_for_status().ok()?;
    if !truncate && response.content_length().is_some_and(|length|length>limit as u64) {return None}
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        let remaining = limit.saturating_sub(bytes.len());
        if !truncate && chunk.len()>remaining {return None}
        bytes.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        if truncate && remaining<=chunk.len() {break}
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

pub(crate) fn gguf_template_hints(metadata: &Value) -> Value {
    metadata.pointer("/gguf/chat_template").and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty() && text.len() <= 262_144)
        .map(crate::gguf_metadata::template_capabilities).unwrap_or_else(||json!({}))
}

async fn read_model_template(client: &reqwest::Client, repo: &str, revision: &str, metadata: &Value) -> Value {
    if metadata.pointer("/gguf/chat_template").and_then(Value::as_str).is_some_and(|text| !text.trim().is_empty()) {
        return gguf_template_hints(metadata);
    }
    let contains = |filename| metadata["siblings"].as_array().is_some_and(|files|
        files.iter().any(|entry| entry["rfilename"].as_str()==Some(filename)));
    if contains("chat_template.jinja") {
        if let Some(text)=read_repo_text(client,repo,revision,"chat_template.jinja",262_144,false).await {
            return crate::gguf_metadata::template_capabilities(&text);
        }
    }
    if contains("tokenizer_config.json") {
        if let Some(config)=read_repo_text(client,repo,revision,"tokenizer_config.json",2_097_152,false)
            .await.and_then(|text|serde_json::from_str::<Value>(&text).ok()) {
            return tokenizer_template_hints(&config["chat_template"]);
        }
    }
    json!({})
}

#[test]
fn selects_only_known_tokenizer_templates_and_keeps_empty_hints() {
    let list=json!([
        {"name":"default","template":"{% if enable_thinking %}<think>{% endif %}"},
        {"name":"tool_use","template":"{{ tools }}{{ message.tool_calls }}"},
        {"name":"other","template":"{% if content.type == 'audio' %}<audio>{% endif %}"},
    ]);
    assert_eq!(tokenizer_template_hints(&list),json!({"reasoning":true,"tools":true}));
    assert_eq!(gguf_template_hints(&json!({"gguf":{"chat_template":"{{ message.content }}"}})),json!({}));
    assert_eq!(gguf_template_hints(&json!({})),json!({}));
}

fn tokenizer_template_hints(template: &Value) -> Value {
    if let Some(text)=template.as_str().filter(|text|text.len()<=262_144) {
        return crate::gguf_metadata::template_capabilities(text);
    }
    let mut hints = serde_json::Map::new();
    for name in ["default","tool_use"] {
        let named = template.get(name).and_then(Value::as_str).or_else(||
            template.as_array()?.iter().find(|entry|entry["name"]==name)?["template"].as_str());
        if let Some(text)=named.filter(|text|text.len()<=262_144) {
            if let Value::Object(found)=crate::gguf_metadata::template_capabilities(text) { hints.extend(found); }
        }
    }
    Value::Object(hints)
}

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
struct BaseModelCard {
    repo: String,
    pipeline: Option<String>,
    readme: Option<String>,
    hub_template: Value,
    tags: Vec<String>,
}

async fn card_metadata(client: &reqwest::Client, repo: &str, revision: Option<&str>) -> Option<Value> {
    tokio::time::timeout(Duration::from_secs(8), response_json(client, url(repo, "metadata", revision, None).ok()?)).await.ok()?.ok()
}

async fn read_base_model(client: &reqwest::Client, repo: Option<&str>) -> Option<BaseModelCard> {
    let repo = repo?;
    let metadata = card_metadata(client, repo, None).await?;
    let revision = metadata.get("sha")?.as_str().filter(|sha| valid_card_revision(sha))?;
    let (readme,hub_template)=tokio::join!(read_card_text(client,repo,revision),read_model_template(client,repo,revision,&metadata));
    Some(BaseModelCard { repo: repo.to_owned(), pipeline: model_pipeline(&metadata).map(str::to_owned), readme, hub_template, tags: model_tags(&metadata) })
}

fn valid_card_revision(revision: &str) -> bool {
    revision.len() == 40 && revision.bytes().all(|c| c.is_ascii_hexdigit())
}

#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
pub struct CardRevision {
    repo: String,
    revision: String,
    base_model_repo: Option<String>,
    #[serde(default)]
    indexed_template: bool,
}

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct CardEvidence {
    readme: Option<String>,
    base_model: Option<BaseModelCard>,
    hub_template: Value,
}

#[tauri::command]
pub async fn hub_capability_cards(models: Vec<CardRevision>) -> Result<Vec<Option<CardEvidence>>, String> {
    if models.len() > 6 { return Err("Zu viele Modellkarten pro Abfrage.".into()); }
    let client = client(None)?;
    let count = models.len();
    let mut tasks = tokio::task::JoinSet::new();
    for (index, model) in models.into_iter().enumerate() {
        if !valid_card_revision(&model.revision) || repository(&model.repo).is_err() { continue; }
        let client = client.clone();
        tasks.spawn(async move {
            let metadata=async {
                // The search result already supplies direct GGUF hints when indexed.
                if model.indexed_template && model.base_model_repo.is_some() {return None}
                card_metadata(&client,&model.repo,Some(&model.revision)).await
                    .filter(|meta|meta["sha"].as_str()==Some(&model.revision))
            };
            let (readme,metadata)=tokio::join!(read_card_text(&client,&model.repo,&model.revision),metadata);
            let base=metadata.as_ref().and_then(declared_base_model).or_else(|| if metadata.is_none() {
                model.base_model_repo.as_deref().filter(|repo|!repo.eq_ignore_ascii_case(&model.repo))
            } else {None});
            let template=async {
                match &metadata {
                    Some(meta) if !model.indexed_template=>read_model_template(&client,&model.repo,&model.revision,meta).await,
                    _=>json!({}),
                }
            };
            let (base_model,hub_template)=tokio::join!(read_base_model(&client,base),template);
            (index, CardEvidence {readme, base_model, hub_template})
        });
    }
    let mut cards: Vec<_> = (0..count).map(|_| None).collect();
    while let Some(result) = tasks.join_next().await {
        if let Ok((index, content)) = result { cards[index] = Some(content); }
    }
    Ok(cards)
}
#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
struct Job {id:String,repo:String,revision:String,file:String,status:String,downloaded:u64,total:u64,message:String,target:String,package_file:bool}
pub(crate) struct TransferRate {
    sample_started: Instant,
    sample_bytes: u64,
    last_progress: Instant,
    bytes_per_second: Option<u64>,
}
impl TransferRate {
    pub(crate) fn new(now: Instant, downloaded: u64) -> Self {
        Self { sample_started: now, sample_bytes: downloaded, last_progress: now, bytes_per_second: None }
    }

    pub(crate) fn record(&mut self, now: Instant, downloaded: u64) {
        let elapsed = now.duration_since(self.sample_started);
        self.last_progress = now;
        if elapsed >= Duration::from_secs(1) {
            let bytes = downloaded.saturating_sub(self.sample_bytes);
            self.bytes_per_second = Some((bytes as f64 / elapsed.as_secs_f64()).round() as u64);
            self.sample_started = now;
            self.sample_bytes = downloaded;
        }
    }

    pub(crate) fn speed(&self, now: Instant) -> Option<u64> {
        if now.duration_since(self.last_progress) >= Duration::from_secs(2) {
            return Some(0);
        }
        self.bytes_per_second
    }
}
struct Active {job:Job,stop:Arc<AtomicBool>,wake:Arc<tokio::sync::Notify>,rate:Option<TransferRate>,target_key:String,volume:String}
const PARALLEL_DOWNLOADS: usize = 2;
static DOWNLOAD_SLOTS: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
fn download_slots() -> &'static Arc<tokio::sync::Semaphore> {
    DOWNLOAD_SLOTS.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(PARALLEL_DOWNLOADS)))
}
pub(crate) fn reserve_slot() -> Result<tokio::sync::OwnedSemaphorePermit, String> {
    download_slots().clone().try_acquire_owned().map_err(|_| "Es können höchstens zwei Downloads gleichzeitig laufen.".into())
}
pub(crate) fn is_active() -> bool { download_slots().available_permits() < PARALLEL_DOWNLOADS }
pub(crate) fn active_status(status: &str) -> bool {
    matches!(status, "preparing" | "downloading" | "verifying" | "registering" | "pausing" | "cancelling")
}
pub(crate) fn new_job_id() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed).to_string()
}

static JOBS: Mutex<Vec<Active>> = Mutex::new(Vec::new());
fn jobs() -> &'static Mutex<Vec<Active>> { &JOBS }
fn change(id: &str, f: impl FnOnce(&mut Job)) {
    if let Ok(mut lock) = jobs().lock() {
        if let Some(active) = lock.iter_mut().find(|item| item.job.id == id) { f(&mut active.job); }
    }
}
fn record_progress(id: &str, downloaded: u64) {
    let Ok(mut lock) = jobs().lock() else { return };
    let Some(active) = lock.iter_mut().find(|item| item.job.id == id) else { return };
    active.job.downloaded = downloaded;
    let now = Instant::now();
    active.rate.get_or_insert_with(|| TransferRate::new(now, downloaded)).record(now, downloaded);
}

fn status(active: &Active) -> Value {
    let mut value = serde_json::to_value(&active.job).expect("serializable download");
    if active.job.status == "downloading" {
        if let Some(speed) = active.rate.as_ref().and_then(|rate| rate.speed(Instant::now())) {
            value["bytesPerSecond"] = json!(speed);
        }
    }
    value
}
#[tauri::command]
pub fn download_status() -> Vec<Value> {
    jobs().lock().map(|mut lock| {
        lock.retain(|item| item.job.package_file || download_visible(&item.job));
        lock.iter().map(status).collect()
    }).unwrap_or_default()
}
fn download_visible(job: &Job) -> bool {
    !matches!(job.status.as_str(), "complete" | "registration_pending") || Path::new(&job.target).is_file()
}
#[tauri::command]
pub fn dismiss_download(id: String) -> Result<(), String> {
    let mut lock = jobs().lock().map_err(|_| "Downloadstatus nicht verfügbar.")?;
    if let Some(position) = lock.iter().position(|item| item.job.id == id) {
        let job = &lock[position].job;
        if job.package_file || active_status(&job.status) { return Err("Ein laufender Download kann nicht aus der Liste entfernt werden.".into()); }
        lock.remove(position);
    }
    Ok(())
}
pub(crate) fn target_in_progress(path: &Path) -> bool {
    let key=path.to_string_lossy().replace('/',"\\").to_lowercase();
    jobs().lock().is_ok_and(|items|items.iter().any(|item|item.target_key==key&&active_status(&item.job.status)))
}
pub(crate) fn file_status(id: &str) -> Option<Value> {
    jobs().lock().ok()?.iter().find(|item| item.job.id == id).map(status)
}
pub(crate) fn forget_package_file(id: &str) {
    if let Ok(mut lock) = jobs().lock() {
        lock.retain(|item| item.job.id != id || !item.job.package_file || active_status(&item.job.status));
    }
}
#[tauri::command]
pub fn pause_download(id: String) -> Result<(), String> { interrupt_download(&id, false) }
#[tauri::command]
pub fn cancel_download(id: String) -> Result<(), String> { interrupt_download(&id, true) }
pub(crate) fn interrupt_download(id: &str, cancel: bool) -> Result<(), String> {
    let mut lock = jobs().lock().map_err(|_| "Downloadstatus nicht verfügbar.")?;
    let item = lock.iter_mut().find(|item| item.job.id == id && item.job.status == "downloading")
        .ok_or("Kein Download aktiv.")?;
    item.job.status = if cancel { "cancelling" } else { "pausing" }.into();
    item.stop.store(true, Ordering::Release);
    item.wake.notify_one();
    Ok(())
}
fn interrupted(id: &str) {
    change(id, |job| {
        job.status = if job.status == "cancelling" { "cancelled" } else { "paused" }.into();
        job.message = "Die Teildatei bleibt zum späteren Fortsetzen erhalten.".into();
    });
}
pub fn completed_file() -> Result<String, String> {
    jobs().lock().map_err(|_| "Downloadstatus nicht verfügbar.")?.iter().rev()
        .find(|item| !item.job.package_file && item.job.status == "complete")
        .map(|item| item.job.target.clone()).ok_or_else(|| "Kein geprüfter Download vorhanden.".into())
}
#[tauri::command]
pub fn discard_download(id: String) -> Result<String, String> {
    let mut guard = jobs().lock().map_err(|_| "Downloadstatus nicht verfügbar.")?;
    let index = guard.iter().position(|item| item.job.id == id).ok_or("Kein Download vorhanden.")?;
    let job = &guard[index].job;
    if job.package_file || !matches!(job.status.as_str(), "paused" | "cancelled" | "error") {
        return Err("Nur pausierte, abgebrochene oder fehlgeschlagene Downloads können verworfen werden.".into());
    }
    let target = Path::new(&job.target);
    let name = target.file_name().and_then(|value| value.to_str()).ok_or("Ungültiger Dateiname.")?;
    let partial = target.with_file_name(format!("{name}.nms-part"));
    let metadata = target.with_file_name(format!("{name}.nms-part.json"));
    let saved: Manifest = serde_json::from_slice(&fs::read(&metadata).map_err(|_| "Downloadmetadaten fehlen; keine Datei wurde gelöscht.")?)
        .map_err(|_| "Downloadmetadaten ungültig; keine Datei wurde gelöscht.")?;
    if saved.repo != job.repo || saved.file != job.file || saved.revision != job.revision {
        return Err("Downloadmetadaten stimmen nicht; keine Datei wurde gelöscht.".into());
    }
    if partial.exists() { fs::remove_file(partial).map_err(|_| "Teildatei konnte nicht entfernt werden.")?; }
    fs::remove_file(metadata).map_err(|_| "Downloadmetadaten konnten nicht entfernt werden.")?;
    guard.remove(index);
    Ok("Unvollständiger Download wurde verworfen.".into())
}
pub(crate) fn model_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut pending=vec![(root.to_owned(),0u8)];
    let mut found=Vec::new();
    let mut visited=0usize;
    while let Some((dir,depth))=pending.pop() {
        if depth>12 { continue; }
        for entry in fs::read_dir(&dir).map_err(|_|"Ein Modellordner kann nicht gelesen werden.")? {
            let entry=entry.map_err(|_|"Modellordner nicht lesbar.")?;
            visited+=1;
            if visited>50000 { return Err("Zu viele Dateien im Modellordner.".into()); }
            let kind=entry.file_type().map_err(|_|"Dateityp nicht lesbar.")?;
            if kind.is_symlink() { continue; }
            let path=entry.path();
            if kind.is_dir() {
                if crate::model_store::is_internal(&path) { continue; }
                let resolved=dunce::canonicalize(&path).map_err(|_|"Modellordner nicht lesbar.")?;
                if resolved.starts_with(root) { pending.push((resolved,depth+1)); }
            } else if kind.is_file() && (path.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("gguf"))
                || crate::model_package_recipe::native_strata(&path.to_string_lossy())
                || crate::profiles::external_gguf_file(&path.to_string_lossy())
                || path.extension().is_some_and(|ext|ext.eq_ignore_ascii_case("safetensors"))) {
                found.push(path);
            }
        }
    }
    found.sort_unstable();
    Ok(found)
}

#[tauri::command]
pub async fn scan_model_files(model_root:String)->Result<Vec<Value>,String> {
    tauri::async_runtime::spawn_blocking(move || scan_model_files_sync(model_root))
        .await.map_err(|_| "Modellordner konnte nicht geprüft werden.")?
}

pub(crate) fn scan_model_files_sync(model_root:String)->Result<Vec<Value>,String>{
    let root=local_download_root(&model_root)?;
    let mut found=Vec::new();
    let mut copies:std::collections::BTreeMap<(u64,String), Vec<usize>>=std::collections::BTreeMap::new();
    let register=crate::package_registry::LocalIndex::new();
    for path in model_files(&root)? {
        let size=fs::metadata(&path).map_err(|_|"Dateigröße nicht lesbar.")?.len();
        let info=read_info(&path);
        let source=info.as_ref().ok().and_then(Option::as_ref);
        let registered_role=register.role(&path,size,source.map(|source|source.manifest.sha256.as_str()));
        let role=registered_role.unwrap_or_else(||crate::model_package_recipe::local_file_role(&path));
        if role==crate::model_package_recipe::FileRole::Main {
            if let Some(source)=source.filter(|source|hex_digest(&source.manifest.sha256,64)) {
                copies.entry((size,source.manifest.sha256.to_ascii_lowercase())).or_default().push(found.len());
            }
        }
        found.push(json!({"path":path,"size":size,"modelTask":source.and_then(|source|source.pipeline.as_deref()),
            "infoError":info.is_err(),"role":role,"registered":registered_role.is_some(),"llamaFileIssues":crate::model_package_recipe::local_file_issues(&path)}));
    }
    for group in copies.values().filter(|group|group.len()>1) {
        let paths:Vec<_>=group.iter().take(5).filter_map(|index|found[*index]["path"].as_str().map(str::to_owned)).collect();
        for index in group {
            let path=found[*index]["path"].as_str().unwrap_or_default();
            found[*index]["sameDownloadFiles"]=json!(paths.iter().filter(|other|other.as_str()!=path).take(4).collect::<Vec<_>>());
            found[*index]["sameDownloadFileCount"]=json!(group.len()-1);
        }
    }
    Ok(found)
}
const PART_SUFFIX: &str = ".nms-part";
const PART_META_SUFFIX: &str = ".nms-part.json";

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingDownload {
    repo: Option<String>,
    revision: Option<String>,
    file: String,
    target: PathBuf,
    downloaded: u64,
    total: Option<u64>,
    resumable: bool,
    partial_exists: bool,
    metadata_exists: bool,
    final_exists: bool,
}

fn downloadable_file(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".gguf") || crate::profiles::external_gguf_file(path)
        || crate::model_package_recipe::native_strata(path) || crate::model_package_recipe::strata_optional_file(path)
}

fn partial_paths(target: &Path) -> Option<(PathBuf, PathBuf)> {
    let name = target.file_name()?.to_str()?;
    Some((target.with_file_name(format!("{name}{PART_SUFFIX}")), target.with_file_name(format!("{name}{PART_META_SUFFIX}"))))
}

fn local_download_root(model_root: &str) -> Result<PathBuf, String> {
    dunce::canonicalize(model_root).ok().filter(|root|root.is_dir())
        .ok_or_else(|| "Modellordner nicht lesbar.".into())
}

fn regular_file(path: &Path) -> Result<Option<fs::Metadata>, String> {
    match fs::symlink_metadata(path) {
        Ok(stat) if stat.is_file() && !stat.file_type().is_symlink() => Ok(Some(stat)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err("Downloadrest ist keine lesbare reguläre Datei.".into()),
    }
}

fn hex_digest(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn recovered_download(root: &Path, target: &Path) -> Option<PendingDownload> {
    let parent = target.parent()?;
    if dunce::canonicalize(parent).ok().as_deref() != Some(parent) { return None; }
    let relative = target.strip_prefix(root).ok()?.to_str()?.replace('\\', "/");
    let parts = safe_path(&relative).ok()?;
    if parts.len() < 3 || !downloadable_file(&relative) { return None; }
    repository(&parts[..2].join("/")).ok()?;
    let (partial, metadata) = partial_paths(target)?;
    let partial = regular_file(&partial).ok()?;
    let metadata_stat = regular_file(&metadata).ok()?;
    if partial.is_none() && metadata_stat.is_none() { return None; }
    let final_exists = match fs::symlink_metadata(target) {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return None,
    };
    let downloaded = partial.as_ref().map_or(0, fs::Metadata::len);
    let manifest = metadata_stat.as_ref().filter(|stat| stat.len() <= 65536)
        .and_then(|_|fs::read(metadata).ok())
        .and_then(|bytes|serde_json::from_slice::<Manifest>(&bytes).ok())
        .filter(|manifest| repository(&manifest.repo).is_ok() && safe_path(&manifest.file).is_ok()
            && relative.eq_ignore_ascii_case(&format!("{}/{}",manifest.repo,manifest.file))
            && hex_digest(&manifest.revision,40) && hex_digest(&manifest.sha256,64) && manifest.size>0);
    let resumable = manifest.as_ref().is_some_and(|manifest| !final_exists && downloaded<=manifest.size);
    Some(PendingDownload {
        file: manifest.as_ref().map_or_else(||parts[2..].join("/"),|m|m.file.clone()),
        target:target.to_owned(), downloaded, total:manifest.as_ref().map(|m|m.size),
        repo:manifest.as_ref().map(|m|m.repo.clone()),revision:manifest.map(|m|m.revision),
        resumable,partial_exists:partial.is_some(),metadata_exists:metadata_stat.is_some(),final_exists,
    })
}

#[tauri::command]
pub fn pending_downloads(model_root:String)->Result<Vec<PendingDownload>,String>{
    let root=local_download_root(&model_root)?;
    let mut dirs=vec![(root.clone(),0u8)];
    let mut targets=std::collections::BTreeSet::new();
    let mut visited=0usize;
    while let Some((dir,depth))=dirs.pop() {
        if depth>12 { continue; }
        for item in fs::read_dir(&dir).map_err(|_|"Modellordner nicht lesbar.")? {
            let item=item.map_err(|_|"Modellordner nicht lesbar.")?;
            visited+=1;
            if visited>50000 { return Err("Zu viele Dateien im Modellordner.".into()); }
            let kind=item.file_type().map_err(|_|"Dateityp nicht lesbar.")?;
            if kind.is_symlink() { continue; }
            if kind.is_dir() {
                if crate::model_store::is_internal(&item.path()) { continue; }
                let resolved=dunce::canonicalize(item.path()).map_err(|_|"Modellordner nicht lesbar.")?;
                if resolved.starts_with(&root) { dirs.push((resolved,depth+1)); }
            } else if kind.is_file() {
                if let Some(name) = item.file_name().to_str().and_then(|name|name.strip_suffix(PART_META_SUFFIX).or_else(||name.strip_suffix(PART_SUFFIX))) {
                    if downloadable_file(name) { targets.insert(dir.join(name)); }
                }
            }
        }
    }
    Ok(targets.iter().filter_map(|target|recovered_download(&root,target)).collect())
}

#[tauri::command]
pub fn discard_pending_download(model_root: String, expected: PendingDownload) -> Result<String, String> {
    let _slots = download_slots().clone().try_acquire_many_owned(PARALLEL_DOWNLOADS as u32)
        .map_err(|_| "Bitte den laufenden Download zuerst abschließen oder pausieren.")?;
    let root = local_download_root(&model_root)?;
    remove_pending_download(&root, &expected)?;
    if let Ok(mut lock) = jobs().lock() {
        lock.retain(|item| Path::new(&item.job.target)!=expected.target || !matches!(item.job.status.as_str(),"paused"|"cancelled"|"error"));
    }
    Ok("Unvollständiger Download wurde verworfen.".into())
}

fn remove_pending_download(root: &Path, expected: &PendingDownload) -> Result<(), String> {
    let actual = recovered_download(&root,&expected.target).ok_or("Downloadrest ist nicht mehr verfügbar.")?;
    if &actual != expected { return Err("Downloadrest hat sich geändert. Bitte erneut prüfen.".into()); }
    let (partial,metadata) = partial_paths(&actual.target).ok_or("Ungültiger Dateiname.")?;
    if actual.partial_exists { fs::remove_file(partial).map_err(|_|"Teildatei konnte nicht entfernt werden.")?; }
    if actual.metadata_exists { fs::remove_file(metadata).map_err(|_|"Downloadmetadaten konnten nicht entfernt werden.")?; }
    Ok(())
}
pub(crate) fn safe_path(path:&str)->Result<Vec<&str>,String>{let parts:Vec<_>=path.split('/').collect();if parts.is_empty()||parts.iter().any(|p|p.is_empty()||*p=="."||*p==".."||p.ends_with('.')||p.ends_with(' ')||p.chars().any(|c|c.is_control()||"\\:*?\"<>|".contains(c))){return Err("Dateipfad wird unter Windows nicht unterstützt.".into())}Ok(parts)}
#[derive(Clone,Serialize,Deserialize,PartialEq)]
struct Manifest{repo:String,revision:String,file:String,size:u64,sha256:String}
#[derive(Clone,Serialize,Deserialize,PartialEq)]
struct ModelInfo {
    manifest: Manifest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_alias: Option<String>,
    pipeline: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
}
fn publish_metadata<T: Serialize + serde::de::DeserializeOwned + PartialEq>(path: &Path, value: &T) -> Result<bool, String> {
    let read = || fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<T>(&bytes).ok());
    if regular_file(path)?.is_some() {
        return if read().as_ref()==Some(value) { Ok(false) } else { Err("Vorhandene Downloadmetadaten stimmen nicht überein.".into()) };
    }
    let encoded = serde_json::to_vec(value).map_err(|_|"Downloadmetadaten konnten nicht vorbereitet werden.")?;
    let nonce=getrandom::u64().map_err(|_|"Downloadmetadaten konnten nicht vorbereitet werden.")?;
    let temporary = path.with_extension(format!("tmp-{nonce:016x}"));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temporary)
        .map_err(|_|"Downloadmetadaten konnten nicht vorbereitet werden.")?;
    let result = file.write_all(&encoded).and_then(|_|file.sync_all());
    drop(file);
    if result.and_then(|_|move_no_replace(&temporary,path)).is_ok() { return Ok(true); }
    let _=fs::remove_file(temporary);
    if regular_file(path)?.is_some() && read().as_ref()==Some(value) { return Ok(false); }
    Err("Downloadmetadaten konnten nicht gespeichert werden.".into())
}
fn info_path(file:&Path)->Result<PathBuf,String>{let name=file.file_name().and_then(|s|s.to_str()).ok_or("Dateiname ungültig.")?;Ok(file.with_file_name(format!("{name}.nms-info.json")))}
fn chat_task(pipeline:Option<&str>)->bool {matches!(pipeline,Some("text-generation"|"conversational"|"image-text-to-text"))}
fn read_info(file:&Path)->Result<Option<ModelInfo>,String>{let path=info_path(file)?;match fs::read(path){Ok(b)=>{let info:ModelInfo=serde_json::from_slice(&b).map_err(|_|"Gespeicherte Modellinformationen sind ungültig.")?;if Path::new(info.local_alias.as_deref().unwrap_or(&info.manifest.file)).file_name()!=file.file_name()||fs::metadata(file).map_err(|_|"Modelldatei nicht lesbar.")?.len()!=info.manifest.size{return Err("Gespeicherte Modellinformationen passen nicht zur Datei.".into())}Ok(Some(info))},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(None),Err(_)=>Err("Gespeicherte Modellinformationen sind nicht lesbar.".into())}}
pub(crate) fn recorded_identity(file:&Path)->Option<(String,u64)> {
    let info=read_info(file).ok().flatten()?;
    Some((info.manifest.sha256.to_ascii_lowercase(),info.manifest.size))
}
/// Keep the remote identity when a verified PLE file supplies a numbered shard.
pub(crate) fn record_split_alias(source: &Path, target: &Path) -> Result<(), String> {
    let Some(mut info) = read_info(source)? else {return Ok(())};
    info.local_alias = Some(target.file_name().and_then(|name| name.to_str()).ok_or("Ungültiger Name des zweiten Modellteils.")?.to_owned());
    let path = info_path(target)?;
    if let Some(existing) = read_info(target)? {
        return if existing == info { Ok(()) } else { Err("Der zweite Modellteil hat bereits abweichende Herkunftsdaten.".into()) };
    }
    let bytes = serde_json::to_vec(&info).map_err(|_| "Herkunft des zweiten Modellteils konnte nicht gespeichert werden.")?;
    let temporary = path.with_extension(format!("tmp-{}", new_job_id()));
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temporary)
        .map_err(|_| "Herkunft des zweiten Modellteils konnte nicht gespeichert werden.")?;
    let written = file.write_all(&bytes).and_then(|_| file.sync_all());
    drop(file);
    if written.and_then(|_| move_no_replace(&temporary, &path)).is_ok() {
        return Ok(());
    }
    let _ = fs::remove_file(temporary);
    if read_info(target)?.as_ref() == Some(&info) { Ok(()) }
    else { Err("Herkunft des zweiten Modellteils konnte nicht gespeichert werden.".into()) }
}
pub(crate) fn local_info(file:&Path)->Option<Value>{read_info(file).ok().flatten().map(|i|json!({"repo":i.manifest.repo,"pipeline":i.pipeline,"revision":i.manifest.revision,"tags":i.tags}))}
pub(crate) fn check_manual_chat(file:&Path)->Result<(),String>{
 let first=read_info(file)?;
 if let Some(info)=&first {if let Some(task)=info.pipeline.as_deref(){if !chat_task(Some(task)){return Err(format!("Hugging Face bezeichnet dieses Modell als {task}. Dafür wird kein Chatmodell eingerichtet."))}}}
 if crate::model_package_recipe::split_main(file)?.as_deref()==Some(file) {
     let name=file.file_name().and_then(|s|s.to_str()).ok_or("Dateiname ungültig.")?;
     for part in crate::model_package_recipe::split_parts(name)?.into_iter().flatten().skip(1) {
         let item=file.with_file_name(part);
         if !item.is_file() { continue; }
         match (&first,read_info(&item)?) {
             (None,None)=>{},
             (Some(a),Some(b)) if a.manifest.repo==b.manifest.repo&&a.manifest.revision==b.manifest.revision&&a.pipeline==b.pipeline=>{},
             _=>return Err("Modellteile haben unterschiedliche oder unvollständige Herkunftsdaten und werden nicht kombiniert.".into()),
         }
     }
 }
 Ok(())
}
#[tauri::command]
pub async fn start_download(repo:String,revision:String,file:String,model_root:String,hf_token:Option<String>,server_root:Option<String>)->Result<String,String>{
 start_download_internal(repo,revision,file,model_root,hf_token,server_root,Some(reserve_slot()?),None).await
}
pub(crate) async fn start_download_internal(repo:String,revision:String,file:String,model_root:String,hf_token:Option<String>,server_root:Option<String>,slot:Option<tokio::sync::OwnedSemaphorePermit>,registered_identity:Option<(u64,&str)>)->Result<String,String>{
 repository(&repo)?;safe_path(&repo)?;let parts=safe_path(&file)?;
 let registered_role=crate::package_registry::active().and_then(|register|
     crate::package_registry::catalog_role(&register.variants,&repo,&revision,&file));
 if !downloadable_file(&file) && registered_identity.is_none() && registered_role.is_none(){
     return Err("Nur GGUF- und Strata-Dateien werden unterstützt.".into())
 }
 if revision.len()!=40||!revision.chars().all(|x|x.is_ascii_hexdigit()){return Err("Ungültige Revision.".into())}
 let c=client(hf_token.as_deref())?;let metadata=response_json(&c,url(&repo,"metadata",Some(&revision),None)?).await?;
 if metadata["sha"].as_str()!=Some(revision.as_str()){return Err("Modellinformationen gehören nicht zur ausgewählten Revision.".into())}
 let pipeline=model_pipeline(&metadata).map(str::to_ascii_lowercase);let (entries,_)=tree_files(&c,&repo,&revision).await?;
 let entry=entries.iter().find(|e|e["path"].as_str()==Some(&file)).ok_or("Datei nicht in der angeforderten Revision gefunden.")?;
 let size=entry["size"].as_u64().filter(|size|*size>0).ok_or("Dateigröße unbekannt.")?;let sha=entry.pointer("/lfs/oid").and_then(Value::as_str).ok_or("Keine vertrauenswürdige SHA-256-Prüfsumme verfügbar.")?.to_owned();
 if sha.len()!=64||!sha.chars().all(|x|x.is_ascii_hexdigit()){return Err("Ungültige SHA-256-Prüfsumme.".into())}
 if registered_identity.is_some_and(|(expected_size,expected_sha)| (expected_size,expected_sha)!=(size,sha.as_str())) {
     return Err(format!("Hub-Datei stimmt nicht mit dem Paketregister überein: {file}"));
 }
 let root=Path::new(&model_root);if !root.is_dir(){return Err("Modellverzeichnis existiert nicht.".into())}let canonical=dunce::canonicalize(root).map_err(|_|"Modellverzeichnis nicht lesbar.")?;
 let mut dir=canonical.clone();
 for part in repo.split('/').chain(parts[..parts.len()-1].iter().copied()) {
     dir.push(part);
     if let Err(error)=fs::create_dir(&dir) {
         if error.kind()!=std::io::ErrorKind::AlreadyExists{return Err("Zielordner konnte nicht erstellt werden.".into())}
     }
     if fs::symlink_metadata(&dir).map_err(|_|"Ziel nicht lesbar.")?.file_type().is_symlink(){
         return Err("Verknüpfungen im Zielpfad werden nicht unterstützt.".into());
     }
     let resolved=dunce::canonicalize(&dir).map_err(|_|"Zielordner nicht lesbar.")?;
     if !resolved.starts_with(&canonical){return Err("Zielordner liegt außerhalb des Modellverzeichnisses.".into())}
     dir=resolved;
 }
 let source=url(&repo,"download",Some(&revision),Some(&file))?;
 let target=dir.join(parts.last().ok_or("Datei fehlt.")?);
 let (partial,manifest_path)=partial_paths(&target).ok_or("Ungültiger Dateiname.")?;
 let manifest=Manifest{repo:repo.clone(),revision:revision.clone(),file:file.clone(),size,sha256:sha.clone()};
 let info=ModelInfo{local_alias:None,manifest:manifest.clone(),pipeline:pipeline.clone(),tags:model_tags(&metadata)};
 let needs_package=crate::profiles::requires_external_weights(&file)
     || crate::model_package_recipe::external_ple_recipe(&repo,&revision,&file).is_some()
     || registered_identity.is_some()
     || (registered_role.is_some() && !(repo.eq_ignore_ascii_case(&crate::model_package_recipe::RECIPE.repo)
         && crate::model_package_recipe::model(&file).is_some_and(|pin| pin.sha256==sha && pin.size==size)));
 let auto_manifest=if server_root.is_some() && chat_task(pipeline.as_deref()) && !needs_package
     && crate::profiles::auto_candidate(&target.to_string_lossy())?.is_some(){Some(manifest.clone())}else{None};
 let target_key=target.to_string_lossy().replace('/',"\\").to_lowercase();
 let target_volume=crate::storage::volume_path(&dir)?;
 let mut lock=jobs().lock().map_err(|_|"Downloadstatus nicht verfügbar.")?;
 if lock.iter().any(|item|item.target_key==target_key&&active_status(&item.job.status)){
     return Err("Für diese Datei läuft bereits ein Download.".into());
 }
 if let Some(existing)=regular_file(&target).map_err(|_|"Die vorhandene Datei passt nicht zum Download und bleibt erhalten.")? {
     if existing.len()!=size
         || !dunce::canonicalize(&target).is_ok_and(|path| path.starts_with(&canonical))
     {
         return Err("Die vorhandene Datei passt nicht zum Download und bleibt erhalten.".into());
     }
     let id=new_job_id();
     lock.retain(|item|item.target_key!=target_key||item.job.package_file);
     lock.push(Active{
         job:Job{id:id.clone(),repo,revision,file,status:"verifying".into(),downloaded:0,total:size,
             message:"Vorhandene Datei wird anhand der SHA-256 geprüft.".into(),
             target:target.to_string_lossy().into_owned(),package_file:slot.is_none()},
         stop:Arc::new(AtomicBool::new(false)),wake:Arc::new(tokio::sync::Notify::new()),rate:None,target_key,volume:target_volume,
     });
     drop(lock);
     let task=id.clone();
     tauri::async_runtime::spawn(async move {
         let _slot=slot;
         let checked=target.clone();
         let task_for_verify=task.clone();
         let store_root=canonical.clone();
         let check=tauri::async_runtime::spawn_blocking(move || {
             let mut updated=Instant::now();
             verify_checksum_with_progress(&checked,&sha,|bytes|{
                 if bytes>=size || updated.elapsed()>=Duration::from_millis(200) {
                     change(&task_for_verify,|job|job.downloaded=bytes.min(size));
                     updated=Instant::now();
                 }
                 Ok(())
             }).map_err(|_|"SHA-256 der vorhandenen Datei stimmt nicht. Die Datei bleibt erhalten.")?;
             let recorded=if let Some(existing) = read_info(&checked)? {
                 if existing.manifest.repo!=info.manifest.repo || existing.manifest.file!=info.manifest.file
                     || !existing.manifest.sha256.eq_ignore_ascii_case(&info.manifest.sha256) {
                     return Err("Die verifizierte Datei hat bereits abweichende Herkunftsdaten.".into());
                 }
                 existing.manifest
             } else {
                 publish_metadata(&info_path(&checked)?,&info)?;
                 info.manifest
             };
             if auto_manifest.is_some() { publish_metadata(&marker_path(&checked)?,&recorded)?; }
             crate::model_store::remember_verified(&store_root,&checked,&sha.to_ascii_lowercase());
             if !partial.exists() && regular_file(&manifest_path).ok().flatten().is_some()
                 && fs::read(&manifest_path).ok().and_then(|bytes|serde_json::from_slice::<Manifest>(&bytes).ok()).as_ref()==Some(&manifest) {
                 let _=fs::remove_file(manifest_path);
             }
             Ok::<_,String>(auto_manifest.is_some())
         }).await;
         let result=match check {
             Ok(Ok(register))=> {finish_verified_download(&task,server_root.filter(|_|register),model_root,target,pipeline,needs_package).await;return;}
             Ok(Err(message))=>message,
             Err(_)=>"Dateiprüfung konnte nicht abgeschlossen werden.".into(),
         };
         change(&task,|job|{job.status="error".into();job.message=result});
     });
     return Ok(id);
 }
 let partial_stat=regular_file(&partial)?;
 let saved_manifest=regular_file(&manifest_path)?;
 if partial_stat.is_some() && saved_manifest.is_none() { return Err("Unvollständiger Download ohne passende Metadaten; Datei bleibt erhalten.".into()); }
 if saved_manifest.is_some() && fs::read(&manifest_path).ok().and_then(|bytes|serde_json::from_slice::<Manifest>(&bytes).ok()).as_ref()!=Some(&manifest) {
     return Err("Vorhandener unvollständiger Download gehört zu einer anderen Datei und bleibt erhalten.".into());
 }
 let offset=partial_stat.as_ref().map_or(0,fs::Metadata::len);
 if offset>size{return Err("Unvollständige Datei ist größer als erwartet und bleibt erhalten.".into())}
 let reserved=lock.iter().filter(|item|item.volume==target_volume&&active_status(&item.job.status)).fold(0u64,|sum,item|sum.saturating_add(item.job.total.saturating_sub(item.job.downloaded)));
 if size-offset>crate::storage::free_space(&dir)?.0.saturating_sub(reserved)
     && !(offset==0 && crate::model_store::may_reuse(&canonical,&sha,size)) {
     return Err("Nicht genug freier Speicherplatz für diesen und die laufenden Downloads.".into())
 }
 if saved_manifest.is_none() { publish_metadata(&manifest_path,&manifest)?; }
 if partial_stat.is_none() { fs::OpenOptions::new().write(true).create_new(true).open(&partial).map_err(|_|"Temporäre Datei konnte nicht erstellt werden.")?; }
 let target_for_auto=target.clone();
 let id=new_job_id();
 let stop=Arc::new(AtomicBool::new(false));
 let wake=Arc::new(tokio::sync::Notify::new());
 lock.retain(|item|item.target_key!=target_key||item.job.package_file);
 lock.push(Active{
     job:Job{id:id.clone(),repo:repo.clone(),revision:revision.clone(),file:file.clone(),status:"downloading".into(),downloaded:offset,total:size,message:String::new(),target:target.to_string_lossy().into_owned(),package_file:slot.is_none()},
     stop:stop.clone(),wake:wake.clone(),rate:None,target_key,volume:target_volume,
 });
 drop(lock);
 let task_id=id.clone();
 tauri::async_runtime::spawn(async move {
  let _slot=slot;
  match download(&task_id,c,source,partial,manifest_path,target,size,sha,offset,stop,wake,auto_manifest.clone(),info,Some(canonical)).await {
   Ok(true)=>{},
   Ok(false)=>{interrupted(&task_id);return},
   Err(error)=>{change(&task_id,|job|{job.status="error".into();job.message=error});return},
  }
  finish_verified_download(&task_id,server_root.filter(|_|auto_manifest.is_some()),model_root,target_for_auto,pipeline,needs_package).await;
 });
 Ok(id)
}

async fn finish_verified_download(task_id:&str,server_root:Option<String>,model_root:String,target:PathBuf,pipeline:Option<String>,needs_package:bool) {
  let (status,message)=if let Some(server)=server_root {
   change(task_id,|job|{job.status="registering".into();job.message="Datei geprüft; Modell wird automatisch hinzugefügt.".into();});
   match register_file(server,model_root,target,false).await {
    Ok(crate::profiles::AutoOutcome::Ready(id))=>("complete",format!("SHA-256 geprüft. Modell automatisch hinzugefügt: {id}")),
    Ok(crate::profiles::AutoOutcome::Auxiliary)=>("complete","Zusatzdatei geprüft; kein eigenständiges Chatmodell.".into()),
    Ok(crate::profiles::AutoOutcome::AwaitingParts)=>("complete","Teil geprüft; das Modell wird hinzugefügt, sobald alle Teile vorhanden sind.".into()),
    Err(e)=>("registration_pending",format!("Datei geprüft; automatisches Hinzufügen ausstehend: {e}")),
   }
  } else {
   ("complete",if crate::profiles::auto_candidate(&target.to_string_lossy()).ok().flatten().is_none(){"SHA-256 geprüft. Zusatzdatei gespeichert; kein eigenständiges Chatmodell.".into()}else if pipeline.is_none(){"SHA-256 geprüft. Modelltyp unbekannt; bitte vor dem manuellen Hinzufügen prüfen.".into()}else if needs_package{"SHA-256 geprüft. Lade das Modellpaket mit den erforderlichen externen Gewichten herunter.".into()}else if !chat_task(pipeline.as_deref()){format!("SHA-256 geprüft. Modelltyp {} wird nicht automatisch als Chat eingerichtet.",pipeline.as_deref().unwrap_or("unbekannt"))}else{"SHA-256 geprüft. Datei gespeichert.".into()})
  };
  change(task_id, |job| {job.status=status.into();job.message=message;});
}
fn marker_path(file:&Path)->Result<PathBuf,String>{let name=file.file_name().and_then(|s|s.to_str()).ok_or("Dateiname ungültig.")?;Ok(file.with_file_name(format!("{name}.nms-auto.json")))}
pub(crate) static PROFILE_REGISTRATION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
async fn register_ista_files(
    server_root: String, model_root: String, main: &Path, info: &ModelInfo,
) -> Result<crate::profiles::AutoOutcome, String> {
    let recipe = &*crate::model_package_recipe::RECIPE;
    let Some(main_pin) = recipe.models.iter().find(|row| row.path == info.manifest.file
        && row.size == info.manifest.size && row.sha256 == info.manifest.sha256) else {
        return Err("Die Hauptdatei stimmt nicht mit der geprüften Paketregel überein.".into());
    };
    let parent = main.parent().ok_or("Modellordner fehlt.")?;
    let root = dunce::canonicalize(&model_root).map_err(|_| "Modellordner nicht lesbar.")?;
    let expected = root.join(&info.manifest.repo).join(&main_pin.path);
    if main != expected || !chat_task(info.pipeline.as_deref()) {
        return Err("Hauptdatei stimmt nicht mit den Registrierungsdaten überein.".into());
    }
    let marker = marker_path(main)?;
    let Ok(data) = fs::read(&marker) else {return Ok(crate::profiles::AutoOutcome::AwaitingParts)};
    if serde_json::from_slice::<Manifest>(&data).ok().as_ref() != Some(&info.manifest) {
        return Err("Registrierungsdaten stimmen nicht mit der Hauptdatei überein.".into());
    }
    let table = recipe.alternatives.iter().find_map(|pin| {
        let target = parent.join(&pin.path);
        let path = dunce::canonicalize(&target).ok().filter(|path| *path == target)?;
        let source = read_info(&path).ok().flatten()?.manifest;
        (source.repo == info.manifest.repo && source.revision == info.manifest.revision &&
            source.file == pin.path && source.size == pin.size && source.sha256 == pin.sha256).then_some(path)
    });
    let Some(table) = table else {return Ok(crate::profiles::AutoOutcome::AwaitingParts)};
    let outcome = crate::profiles::auto_register_package(
        server_root, model_root, main.to_string_lossy().into_owned(), None, None, Some(table.to_string_lossy().into_owned()),
    ).await?;
    if matches!(outcome, crate::profiles::AutoOutcome::Ready(_)) {
        fs::remove_file(marker).map_err(|_| "Modell ist angelegt; Registrierungsmarkierung konnte nicht entfernt werden.")?;
    }
    Ok(outcome)
}

async fn register_file(server_root:String,model_root:String,file:PathBuf,reverify:bool)->Result<crate::profiles::AutoOutcome,String>{
 let _guard=PROFILE_REGISTRATION.lock().await;
 let Some(candidate)=crate::profiles::auto_candidate(&file.to_string_lossy())? else{return Ok(crate::profiles::AutoOutcome::Auxiliary)};
 let candidate=PathBuf::from(candidate);if !candidate.is_file(){return Ok(crate::profiles::AutoOutcome::AwaitingParts)}
 let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner nicht lesbar.")?;
 let candidate=dunce::canonicalize(&candidate).map_err(|_|"Modelldatei nicht lesbar.")?;if !candidate.starts_with(&root){return Err("Datei liegt außerhalb des Modellordners.".into())}
 if crate::model_package_recipe::model(&candidate.to_string_lossy()).is_some()
     && let Some(info) = read_info(&candidate)?
     && info.manifest.repo.eq_ignore_ascii_case(&crate::model_package_recipe::RECIPE.repo)
 {
     return register_ista_files(server_root, model_root, &candidate, &info).await;
 }
 if let Err(e)=crate::profiles::validate_shards(&candidate.to_string_lossy()){if e.contains("unvollständig"){return Ok(crate::profiles::AutoOutcome::AwaitingParts)}return Err(e)}
 let name=candidate.file_name().and_then(|n|n.to_str()).ok_or("Dateiname ungültig.")?;
 let files=crate::model_package_recipe::split_parts(name)?.map_or_else(||vec![candidate.clone()],
     |parts|parts.into_iter().map(|name|candidate.with_file_name(name)).collect::<Vec<_>>());
 let multiple=files.len()>1;let mut markers=Vec::new();let mut group_source:Option<(String,String)>=None;
 for item in files {
  let marker=marker_path(&item)?;let data=match fs::read(&marker){Ok(v)=>v,Err(_)=>return Ok(crate::profiles::AutoOutcome::AwaitingParts)};
  let m:Manifest=serde_json::from_slice(&data).map_err(|_|"Registrierungsdaten ungültig.")?;repository(&m.repo)?;let parts=safe_path(&m.file)?;
  let info=read_info(&item)?.ok_or("Modelltyp nicht belegt; bitte das Modell manuell prüfen und hinzufügen.")?;if info.manifest!=m||!chat_task(info.pipeline.as_deref()){return Err("Modelltyp erlaubt keine automatische Chat-Einrichtung.".into())}
  if let Some((repo,revision))=&group_source {if repo!=&m.repo||revision!=&m.revision{return Err("Modellteile stammen aus unterschiedlichen Repository-Revisionen und werden nicht automatisch kombiniert.".into())}}else{group_source=Some((m.repo.clone(),m.revision.clone()));}
  let mut expected=root.clone();for part in m.repo.split('/').chain(parts.iter().copied()){expected.push(part)}
  let actual=dunce::canonicalize(&item).map_err(|_|"Modelldatei fehlt.")?;let expected=dunce::canonicalize(expected).map_err(|_|"Modelldatei fehlt.")?;
  if actual!=expected||fs::metadata(&actual).map_err(|_|"Modelldatei nicht lesbar.")?.len()!=m.size||m.sha256.len()!=64||!m.sha256.chars().all(|c|c.is_ascii_hexdigit()){return Err("Registrierungsdaten stimmen nicht mit der Modelldatei überein.".into())}
  if reverify || multiple {let hash_path=actual.clone();let digest=m.sha256.clone();tauri::async_runtime::spawn_blocking(move||verify_checksum(&hash_path,&digest)).await.map_err(|_|"Dateiprüfung fehlgeschlagen.")??;}
  markers.push(marker);
 }
 let outcome=crate::profiles::auto_register(server_root,model_root,candidate.to_string_lossy().into_owned(),None).await?;
 if let crate::profiles::AutoOutcome::Ready(_) = &outcome {for marker in markers{fs::remove_file(marker).map_err(|_|"Modell ist angelegt; Registrierungsmarkierung konnte nicht entfernt werden.")?;}}
 Ok(outcome)
}
#[tauri::command]
pub async fn reconcile_auto_models(server_root:String,model_root:String)->Result<Vec<String>,String>{
 if is_active(){return Ok(Vec::new())}
 let files=model_files(&local_download_root(&model_root)?)?;let mut messages=Vec::new();
 for path in files {if !marker_path(&path)?.is_file(){continue}
  match register_file(server_root.clone(),model_root.clone(),path.clone(),true).await {
   Ok(crate::profiles::AutoOutcome::Ready(id))=>{let message=format!("Modell automatisch hinzugefügt: {id}");if let Ok(mut jobs)=jobs().lock(){for item in jobs.iter_mut().filter(|item|item.job.status=="registration_pending"&&item.job.target.eq_ignore_ascii_case(&path.to_string_lossy())){item.job.status="complete".into();item.job.message=message.clone();}}messages.push(message)},
   Ok(crate::profiles::AutoOutcome::AwaitingParts|crate::profiles::AutoOutcome::Auxiliary)=>{},
   Err(e)=>messages.push(format!("Modell wartet auf automatische Einrichtung: {e}")),
  }
 }
 Ok(messages)
}
#[cfg(windows)]
fn move_no_replace(source:&Path,target:&Path)->std::io::Result<()>{
 use std::os::windows::ffi::OsStrExt;
 #[link(name="kernel32")] unsafe extern "system" {fn MoveFileW(existing:*const u16,new_name:*const u16)->i32;}
 let from:Vec<u16>=source.as_os_str().encode_wide().chain(Some(0)).collect();let to:Vec<u16>=target.as_os_str().encode_wide().chain(Some(0)).collect();
 if unsafe{MoveFileW(from.as_ptr(),to.as_ptr())}==0{Err(std::io::Error::last_os_error())}else{Ok(())}
}
#[cfg(not(windows))]
fn move_no_replace(source:&Path,target:&Path)->std::io::Result<()>{fs::hard_link(source,target)?;fs::remove_file(source)}
pub(crate) fn verify_checksum(partial:&Path,sha:&str)->Result<(),String>{
    verify_checksum_with_progress(partial,sha,|_|Ok(()))
}

pub(crate) fn verify_checksum_with_progress(
    path: &Path,
    sha: &str,
    report: impl FnMut(u64) -> Result<(), String>,
) -> Result<(), String> {
    let actual = file_sha256(path, report)?;
    if !actual.eq_ignore_ascii_case(sha) {
        return Err("SHA-256 stimmt nicht; Datei bleibt als unvollständig erhalten.".into());
    }
    Ok(())
}

pub(crate) fn file_sha256(
    path: &Path, mut report: impl FnMut(u64) -> Result<(), String>,
) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|_|"Teildatei nicht lesbar.")?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut bytes = 0;
    loop {
        let count = file.read(&mut buffer).map_err(|_|"Dateiprüfung fehlgeschlagen.")?;
        if count == 0 { break; }
        hash.update(&buffer[..count]);
        bytes += count as u64;
        report(bytes)?;
    }
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}
async fn download(id:&str,c:reqwest::Client,source:reqwest::Url,partial:PathBuf,manifest:PathBuf,target:PathBuf,size:u64,sha:String,offset:u64,stop:Arc<AtomicBool>,wake:Arc<tokio::sync::Notify>,auto_manifest:Option<Manifest>,info:ModelInfo,store_root:Option<PathBuf>)->Result<bool,String>{
 let cached = if offset == 0 && let Some(root)=store_root.clone() {
     let candidate=target.with_extension(format!("nms-reuse-{}",new_job_id()));
     let path=candidate.clone();
     let digest=sha.to_ascii_lowercase();
     let reused=tauri::async_runtime::spawn_blocking(move||crate::model_store::reuse(&root,&path,&digest,size))
         .await.ok().and_then(Result::ok).unwrap_or(false);
     reused.then_some(TemporaryFile(candidate))
 } else {None};
 if cached.is_none() && offset<size {
  let mut request=c.get(source);if offset>0{request=request.header(reqwest::header::RANGE,format!("bytes={offset}-"));}
  let mut r=tokio::select!{r=request.send()=>r.map_err(|_|"Downloadverbindung fehlgeschlagen; Fortsetzen ist möglich.".to_owned())?,_=wake.notified()=>{return Ok(false)}};
  if !r.status().is_success(){return Err(hub_status_error("Download abgelehnt:",r.status()))}
 if offset>0 { if r.status()!=reqwest::StatusCode::PARTIAL_CONTENT{return Err("Fortsetzen vom Server nicht unterstützt; vorhandene Teildatei bleibt erhalten.".into())} let expected=format!("bytes {offset}-"); if !r.headers().get(reqwest::header::CONTENT_RANGE).and_then(|v|v.to_str().ok()).is_some_and(|v|v.starts_with(&expected)&&v.ends_with(&format!("/{size}"))) {return Err("Ungültiger Fortsetzungsbereich; Teildatei bleibt erhalten.".into())} }
  let mut out=fs::OpenOptions::new().append(true).open(&partial).map_err(|_|"Teildatei nicht beschreibbar.")?;let mut count=offset;
  loop {let next=tokio::select!{v=r.chunk()=>v.map_err(|_|"Verbindung unterbrochen; Fortsetzen ist möglich.")?,_=wake.notified()=>{out.flush().ok();return Ok(false)}};let Some(chunk)=next else {break};if stop.load(Ordering::Acquire){out.flush().ok();return Ok(false)}count=count.checked_add(chunk.len() as u64).ok_or("Dateigröße zu groß.")?;if count>size{return Err("Server lieferte mehr Daten als erwartet; Teildatei bleibt erhalten.".into())}out.write_all(&chunk).map_err(|_|"Schreiben fehlgeschlagen; Speicherplatz prüfen.")?;record_progress(id,count);}
 }
 if stop.load(Ordering::Acquire){return Ok(false)}
 let verified=cached.as_ref().map_or(partial.as_path(),|file|file.0.as_path());
 if fs::metadata(verified).map_err(|_|"Teildatei fehlt.")?.len()!=size{return Err("Download unvollständig; Fortsetzen ist möglich.".into())}
 {let mut lock=jobs().lock().map_err(|_|"Downloadstatus nicht verfügbar.")?;if stop.load(Ordering::Acquire){return Ok(false)}if let Some(item)=lock.iter_mut().find(|item|item.job.id==id){item.job.status="verifying".into();item.job.downloaded=size;}}
 if cached.is_none() {
     let path_for_hash=partial.clone();let expected_hash=sha.clone();
     tauri::async_runtime::spawn_blocking(move||verify_checksum(&path_for_hash,&expected_hash)).await.map_err(|_|"Dateiprüfung konnte nicht abgeschlossen werden.")??;
 }
 let info_file=info_path(&target)?;
 let marker=marker_path(&target)?;
 let info_created=publish_metadata(&info_file,&info)?;
 let marker_created=if let Some(source)=auto_manifest {
     match publish_metadata(&marker,&source) {
         Ok(created)=>created,
         Err(error)=>{
             if info_created { let _=fs::remove_file(&info_file); }
             return Err(error);
         }
     }
 } else { false };
 if move_no_replace(verified,&target).is_err(){
     if marker_created { let _=fs::remove_file(&marker); }
     if info_created { let _=fs::remove_file(&info_file); }
     return Err("Zieldatei konnte nicht angelegt werden oder existiert bereits; Teildatei bleibt erhalten.".into());
 }
 if let Some(root)=store_root { crate::model_store::remember_verified(&root,&target,&sha.to_ascii_lowercase()); }
 if cached.is_some() { let _=fs::remove_file(partial); }
 let _=fs::remove_file(manifest);
 Ok(true)
}
struct TemporaryFile(PathBuf);
impl Drop for TemporaryFile {
    fn drop(&mut self) { let _=fs::remove_file(&self.0); }
}
#[cfg(test)]
mod tests {
 use super::*;
 static TEST_AUTO_LOCK:Mutex<()>=Mutex::new(());
 #[test]
 fn recovered_package_parts_and_orphans_are_discardable_without_touching_final_files() {
     let temp=std::env::temp_dir().join(format!("nms-recovery-{}",getrandom::u64().unwrap()));
     fs::create_dir_all(temp.join("owner/repo/quant")).unwrap();
     struct Cleanup(PathBuf);
     impl Drop for Cleanup { fn drop(&mut self) { let _=fs::remove_dir_all(&self.0); } }
     let _cleanup=Cleanup(temp.clone());
     let root=dunce::canonicalize(&temp).unwrap();
     let target=root.join("owner/repo/quant/model-00001-of-00002.gguf");
     let (partial,metadata)=partial_paths(&target).unwrap();
     let manifest=Manifest{repo:"owner/repo".into(),revision:"a".repeat(40),
        file:"quant/model-00001-of-00002.gguf".into(),size:8,sha256:"b".repeat(64)};
     assert!(publish_metadata(&metadata,&manifest).unwrap());
     assert!(!publish_metadata(&metadata,&manifest).unwrap());
     let recovered=recovered_download(&root,&target).unwrap();
     assert!(recovered.resumable);
     assert!(!recovered.partial_exists);
     fs::write(&partial,b"part").unwrap();
     assert!(remove_pending_download(&root,&recovered).is_err());
     let pending=pending_downloads(root.to_string_lossy().into_owned()).unwrap();
     assert_eq!(pending.len(),1);
     assert!(pending[0].resumable);
     assert_eq!(pending[0].downloaded,4);
     fs::write(&target,b"complete").unwrap();
     assert!(remove_pending_download(&root,&pending[0]).is_err());
     let recovered=recovered_download(&root,&target).unwrap();
     assert!(recovered.final_exists);
     assert!(!recovered.resumable);
     remove_pending_download(&root,&recovered).unwrap();
     assert_eq!(fs::read(&target).unwrap(),b"complete");
     assert!(!metadata.exists());
     assert!(!partial.exists());
     fs::write(&partial,b"orphan").unwrap();
     let orphan=recovered_download(&root,&target).unwrap();
     assert!(orphan.repo.is_none());
     assert!(!orphan.resumable);
     remove_pending_download(&root,&orphan).unwrap();
     assert_eq!(fs::read(&target).unwrap(),b"complete");
 }
 fn fixture_job(id:&str,path:&Path)->Active {
     Active{
         job:Job{id:id.into(),repo:"a/b".into(),revision:"r".into(),file:"a.gguf".into(),status:"downloading".into(),downloaded:4,total:10,message:String::new(),target:path.to_string_lossy().into_owned(),package_file:false},
         stop:Arc::new(AtomicBool::new(false)),wake:Arc::new(tokio::sync::Notify::new()),rate:None,
         target_key:path.to_string_lossy().to_lowercase(),volume:"fixture".into(),
     }
 }
 #[test]
 fn permits_two_top_level_downloads_and_frees_a_slot() {
     let first=reserve_slot().unwrap();
     let second=reserve_slot().unwrap();
     assert!(reserve_slot().is_err());
     drop(first);
     assert!(reserve_slot().is_ok());
     drop(second);
 }


 #[test]
 fn runs_two_file_transfers_and_pauses_only_one() {
     use std::{net::TcpListener, sync::mpsc};
     let root=std::env::temp_dir().join(format!("nms-parallel-download-{}",getrandom::u64().unwrap()));
     fs::create_dir(&root).unwrap();
     struct Cleanup(PathBuf);
     impl Drop for Cleanup { fn drop(&mut self){let _=fs::remove_dir_all(&self.0);} }
     let _cleanup=Cleanup(root.clone());
     let body=b"GGUF fixture";
     let mut transfers=Vec::new();
     for id in ["parallel-first","parallel-second"] {
         let listener=TcpListener::bind("127.0.0.1:0").unwrap();
         let source=reqwest::Url::parse(&format!("http://{}/model",listener.local_addr().unwrap())).unwrap();
         let (finish,release)=mpsc::channel();
         let server=std::thread::spawn(move||{
             let (mut stream,_)=listener.accept().unwrap();
             stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
             let mut request=[0;512];
             assert!(stream.read(&mut request).unwrap()>0);
             write!(stream,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
             stream.write_all(&body[..4]).unwrap();
             if release.recv_timeout(Duration::from_secs(10)).is_ok(){let _=stream.write_all(&body[4..]);}
         });
         let target=root.join(format!("{id}.gguf"));
         let partial=target.with_extension("part");
         let manifest=target.with_extension("json");
         fs::write(&partial,b"").unwrap();
         fs::write(&manifest,b"").unwrap();
         let mut active=fixture_job(id,&target);
         active.job.downloaded=0;
         active.job.total=body.len() as u64;
         let stop=active.stop.clone();
         let wake=active.wake.clone();
         jobs().lock().unwrap().push(active);
         let hash=Sha256::digest(body).iter().map(|byte|format!("{byte:02x}")).collect::<String>();
         let info=ModelInfo{local_alias:None,manifest:Manifest{repo:"a/b".into(),revision:"r".into(),file:format!("{id}.gguf"),size:body.len() as u64,sha256:hash.clone()},pipeline:None,tags:Vec::new()};
         let written=target.clone();
         let partial_for_task=partial.clone();
         let task=tauri::async_runtime::spawn(async move {
             download(id,reqwest::Client::builder().no_proxy().build().unwrap(),source,partial_for_task,manifest,target,body.len() as u64,hash,0,stop,wake,None,info,None).await
         });
         transfers.push((id,written,partial,finish,server,task));
     }
     let mut transfers=transfers.into_iter();
     let (a,a_target,a_part,a_finish,a_server,a_task)=transfers.next().unwrap();
     let (b,b_target,b_part,b_finish,b_server,b_task)=transfers.next().unwrap();
     tauri::async_runtime::block_on(async {
         tokio::time::timeout(Duration::from_secs(8),async{
             while file_status(a).unwrap()["downloaded"]!=4 || file_status(b).unwrap()["downloaded"]!=4 {
                 tokio::time::sleep(Duration::from_millis(10)).await;
             }
         }).await.expect("both downloads should advance before either finishes");
         pause_download(a.into()).unwrap();
         assert!(!a_task.await.unwrap().unwrap());
         b_finish.send(()).unwrap();
         assert!(b_task.await.unwrap().unwrap());
     });
     drop(a_finish);
     a_server.join().unwrap();
     b_server.join().unwrap();
     assert_eq!(fs::read(a_part).unwrap(),b"GGUF");
     assert!(!a_target.exists());
     assert!(!b_part.exists());
     assert_eq!(fs::read(b_target).unwrap(),body);
     jobs().lock().unwrap().retain(|item|item.job.id!=a&&item.job.id!=b);
 }

 #[test]
 fn measures_new_bytes_and_reports_a_stalled_transfer() {
     let start = Instant::now();
     let offset = 4 * 1024 * 1024 * 1024;
     let mut rate = TransferRate::new(start, offset);
     rate.record(start + Duration::from_millis(500), offset + 1024);
     assert_eq!(rate.speed(start + Duration::from_millis(500)), None);
     rate.record(start + Duration::from_millis(1250), offset + 5120);
     assert_eq!(rate.speed(start + Duration::from_millis(1250)), Some(4096));
     assert_eq!(rate.speed(start + Duration::from_millis(3250)), Some(0));
 }

 #[test]
 fn merges_hub_and_model_card_metadata_and_reads_older_sidecars() {
     let metadata = json!({
         "tags": [" GGUF ", null, "tool-calling"],
         "cardData": {"pipeline_tag": "image-text-to-text", "tags": ["TOOL-CALLING", "reasoning"]}
     });
     assert_eq!(model_pipeline(&metadata), Some("image-text-to-text"));
     assert_eq!(model_tags(&metadata), vec!["gguf", "reasoning", "tool-calling"]);
     let old_sidecar: ModelInfo = serde_json::from_value(json!({
         "manifest": {"repo":"a/b", "revision":"1".repeat(40), "file":"a.gguf", "size":1, "sha256":"0".repeat(64)},
         "pipeline": "text-generation"
     })).unwrap();
     assert!(old_sidecar.tags.is_empty());
 }
 #[test] fn scans_gguf_files_and_ignores_partial_files(){
  let dir=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("scan-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(dir.join("sub")).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(dir.clone());
  fs::write(dir.join("sub/a.gguf"),b"GGUF").unwrap();fs::write(dir.join("sub/b.gguf.nms-part"),b"partial").unwrap();
  let files=scan_model_files_sync(dir.to_string_lossy().into_owned()).unwrap();assert_eq!(files.len(),1);assert!(files[0]["path"].as_str().unwrap().ends_with("a.gguf"));
 }
 #[test] fn pause_cancel_and_discard_only_remove_owned_partial_files(){
  let dir=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("discard-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&dir).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(dir.clone());
  let target=dir.join("a.gguf");let partial=dir.join("a.gguf.nms-part");let manifest=dir.join("a.gguf.nms-part.json");let sentinel=dir.join("untouched.txt");fs::write(&partial,b"part").unwrap();fs::write(&sentinel,b"safe").unwrap();
  fs::write(&manifest,serde_json::to_vec(&Manifest{repo:"a/b".into(),revision:"r".into(),file:"a.gguf".into(),size:10,sha256:"s".into()}).unwrap()).unwrap();
  let first = fixture_job("test", &target);
  let stop = first.stop.clone();
  let second = fixture_job("other", &dir.join("other.gguf"));
  let other_stop = second.stop.clone();
  jobs().lock().unwrap().extend([first,second]);
  pause_download("test".into()).unwrap();
  assert!(stop.load(Ordering::Acquire));
  assert!(!other_stop.load(Ordering::Acquire));
  record_progress("other",7);
  interrupted("test");
  assert_eq!(file_status("test").unwrap()["status"],"paused");
  assert_eq!(file_status("other").unwrap()["downloaded"],7);
  change("test",|job|job.status="downloading".into());
  stop.store(false,Ordering::Release);
  cancel_download("test".into()).unwrap();
  interrupted("test");
  assert_eq!(file_status("test").unwrap()["status"],"cancelled");
  discard_download("test".into()).unwrap();
  assert!(!partial.exists());
  assert!(!manifest.exists());
  assert_eq!(file_status("other").unwrap()["status"],"downloading");
  jobs().lock().unwrap().retain(|item|item.job.id!="other");
  assert_eq!(fs::read(sentinel).unwrap(),b"safe");
 }
 #[test] fn detects_wrong_sha_without_deleting_the_partial(){let p=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("hash-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::write(&p,b"test").unwrap();assert!(verify_checksum(&p,&"0".repeat(64)).is_err());assert!(p.exists());fs::remove_file(p).unwrap();}
 #[test] fn finalize_never_replaces_existing_destination(){let dir=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("finalize-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&dir).unwrap();let source=dir.join("a.part");let target=dir.join("a.gguf");fs::write(&source,b"new").unwrap();fs::write(&target,b"existing").unwrap();assert!(move_no_replace(&source,&target).is_err());assert_eq!(fs::read(&source).unwrap(),b"new");assert_eq!(fs::read(&target).unwrap(),b"existing");fs::remove_file(&source).unwrap();fs::remove_file(&target).unwrap();fs::remove_dir(dir).unwrap();}
 #[test] fn automatic_registration_remains_pending_when_server_unavailable(){let _lock=TEST_AUTO_LOCK.lock().unwrap();
  let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("pending-auto-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));let dir=root.join("a/b");fs::create_dir_all(&dir).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(root.clone());
  let file=dir.join("test.gguf");let bytes=b"GGUF-test-data";fs::write(&file,bytes).unwrap();let hash=Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect::<String>();
  let marker=marker_path(&file).unwrap();let m=Manifest{repo:"a/b".into(),revision:"1".repeat(40),file:"test.gguf".into(),size:bytes.len() as u64,sha256:hash};fs::write(&marker,serde_json::to_vec(&m).unwrap()).unwrap();fs::write(info_path(&file).unwrap(),serde_json::to_vec(&ModelInfo{local_alias:None,manifest:m,pipeline:Some("text-generation".into()),tags:Vec::new()}).unwrap()).unwrap();
  let result=tauri::async_runtime::block_on(register_file(root.join("missing-server").to_string_lossy().into_owned(),root.to_string_lossy().into_owned(),file.clone(),true));
  assert!(result.is_err());assert!(marker.is_file());assert_eq!(fs::read(&file).unwrap(),bytes);
 }
 #[test] fn automatic_registration_rejects_mixed_shard_revisions(){let _lock=TEST_AUTO_LOCK.lock().unwrap();
  let root=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("mixed-revision-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));let dir=root.join("a/b");fs::create_dir_all(&dir).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(root.clone());
  let bytes=b"GGUF-test";let digest=Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect::<String>();
  for n in 1..=2 {let name=format!("model-{n:05}-of-00002.gguf");let file=dir.join(&name);fs::write(&file,bytes).unwrap();let m=Manifest{repo:"a/b".into(),revision:n.to_string().repeat(40),file:name,size:bytes.len() as u64,sha256:digest.clone()};fs::write(marker_path(&file).unwrap(),serde_json::to_vec(&m).unwrap()).unwrap();fs::write(info_path(&file).unwrap(),serde_json::to_vec(&ModelInfo{local_alias:None,manifest:m,pipeline:Some("text-generation".into()),tags:Vec::new()}).unwrap()).unwrap();}
  assert!(check_manual_chat(&dir.join("model-00001-of-00002.gguf")).unwrap_err().contains("Herkunftsdaten"));
  let file=dir.join("model-00002-of-00002.gguf");let result=tauri::async_runtime::block_on(register_file(root.join("server").to_string_lossy().into_owned(),root.to_string_lossy().into_owned(),file,true));assert!(result.unwrap_err().contains("unterschiedlichen"));
 }
 #[test] fn rejects_unsafe_paths(){for p in ["../a.gguf","a/../../b.gguf","c:\\file.gguf","/absolute.gguf","a/../b.gguf"]{assert!(safe_path(p).is_err(),"{p}");}}
 #[test] fn rejects_invalid_repository(){for p in ["../x","x/../y","x y/z","x"]{assert!(repository(p).is_err(),"{p}");}}
 #[test] fn chat_registration_requires_known_suitable_hub_task(){
  assert!(chat_task(Some("text-generation")));assert!(chat_task(Some("image-text-to-text")));
  for task in [None,Some("feature-extraction"),Some("sentence-similarity"),Some("text-to-image"),Some("automatic-speech-recognition"),Some("unrecognized")] {assert!(!chat_task(task));}
 }
 #[test] fn non_chat_provenance_blocks_manual_chat_registration(){
  let dir=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("model-info-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&dir).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(dir.clone());
  let file=dir.join("model.gguf");fs::write(&file,b"GGUF").unwrap();assert!(check_manual_chat(&file).is_ok());
  let info=ModelInfo{local_alias:None,manifest:Manifest{repo:"a/b".into(),revision:"1".repeat(40),file:"model.gguf".into(),size:4,sha256:"0".repeat(64)},pipeline:Some("feature-extraction".into()),tags:Vec::new()};
  fs::write(info_path(&file).unwrap(),serde_json::to_vec(&info).unwrap()).unwrap();assert!(check_manual_chat(&file).unwrap_err().contains("feature-extraction"));
  fs::write(info_path(&file).unwrap(),b"invalid").unwrap();assert!(check_manual_chat(&file).is_err());
 }
 #[test] #[ignore = "downloads a small test model and temporarily adds a live server profile"]
 fn live_profile_registration_preserves_existing_configuration(){
  let temp=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("hub-profile-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&temp).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(temp.clone());
  let root=crate::test_paths::SERVER.as_str();let config=Path::new(root).join("config/models.ini");let original=fs::read(&config).unwrap();
  struct Restore{root:String,path:PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}
  let restore=Restore{root:root.into(),path:config.clone(),bytes:original.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let d=hub_details("ggml-org/models".into(),None).await.unwrap();let revision=d["revision"].as_str().unwrap().to_owned();
   start_download("ggml-org/models".into(),revision,"tinyllamas/stories260K.gguf".into(),temp.to_string_lossy().into_owned(),None,None).await.unwrap();
   let mut ok=false;for _ in 0..600{let j=download_status().pop().unwrap();if j["status"]=="complete"{ok=true;break}if j["status"]=="error"{panic!("{}",j["message"])}tokio::time::sleep(Duration::from_millis(100)).await;}assert!(ok);
   crate::profiles::create_download_profile(root.into(),"nms-temp-fixture-512".into(),512).await.unwrap();
      let snap=crate::server_snapshot(root.into()).await.unwrap();assert!(snap["profiles"].as_array().unwrap().iter().any(|v|v["id"]=="nms-temp-fixture-512"));
   let mut ready=false;for _ in 0..100{let snap=crate::server_snapshot(root.into()).await.unwrap();if snap["profiles"].as_array().unwrap().iter().any(|v|v["id"]=="qwen3.8-27b-8k"&&v["state"]=="loaded"){ready=true;break}tokio::time::sleep(Duration::from_millis(300)).await;}assert!(ready,"startup model did not load");
   crate::model_action(root.into(),"nms-temp-fixture-512".into(),"load".into(),None).await.unwrap();
   let mut loaded=false;for _ in 0..100{let snap=crate::server_snapshot(root.into()).await.unwrap();if snap["profiles"].as_array().unwrap().iter().any(|v|v["id"]=="nms-temp-fixture-512"&&v["state"]=="loaded"&&v["loadedContext"]==512){loaded=true;break}tokio::time::sleep(Duration::from_millis(300)).await;}assert!(loaded,"downloaded fixture did not load");
  }));drop(restore);assert_eq!(fs::read(config).unwrap(),original);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
 #[test] #[ignore = "downloads three small split GGUF files and temporarily adds a live server profile"]
 fn live_split_download_registration_and_load(){
  let temp=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("hub-split-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&temp).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(temp.clone());
  let root=crate::test_paths::SERVER.as_str();let config=Path::new(root).join("config/models.ini");let original=fs::read(&config).unwrap();
  struct Restore{root:String,path:PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}
  let restore=Restore{root:root.into(),path:config.clone(),bytes:original.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let d=hub_details("ggml-org/models".into(),None).await.unwrap();let rev=d["revision"].as_str().unwrap().to_owned();
   for n in 1..=3 {let file=format!("tinyllamas/split/stories15M-q8_0-{n:05}-of-00003.gguf");start_download("ggml-org/models".into(),rev.clone(),file,temp.to_string_lossy().into_owned(),None,Some(root.into())).await.unwrap();let mut complete=false;for _ in 0..1200 {let j=download_status().pop().unwrap();if j["status"]=="complete"{complete=true;break}if j["status"]=="error"{panic!("{}",j["message"])}tokio::time::sleep(Duration::from_millis(100)).await;}assert!(complete);}
   let first=temp.join("ggml-org/models/tinyllamas/split/stories15M-q8_0-00001-of-00003.gguf");assert!(first.is_file());assert!(!marker_path(&first).unwrap().exists(),"Unbekannter Modelltyp darf nicht automatisch eingerichtet werden");
   let message=crate::profiles::add_local_model(root.into(),temp.to_string_lossy().into_owned(),first.to_string_lossy().into_owned(),None,None).await.unwrap();assert!(message.contains("API-Modell-ID"));
   let profile_id="stories15m-q8_0";
   let mut ready=false;for _ in 0..100{let s=crate::server_snapshot(root.into()).await.unwrap();if s["profiles"].as_array().unwrap().iter().any(|v|v["id"]=="qwen3.8-27b-8k"&&v["state"]=="loaded"){ready=true;break}tokio::time::sleep(Duration::from_millis(300)).await;}assert!(ready);
   let mut idle=false;for _ in 0..120{let slots=crate::get_json(&crate::client().unwrap(),"http://127.0.0.1:11113/slots?model=qwen3.8-27b-8k&autoload=false",&None).await.unwrap();if slots.as_array().unwrap().iter().all(|s|s["is_processing"]==false){idle=true;break}tokio::time::sleep(Duration::from_millis(500)).await;}assert!(idle,"startup model did not become idle");
   crate::model_action(root.into(),profile_id.into(),"load".into(),None).await.unwrap();
   let mut loaded=false;for _ in 0..100{let s=crate::server_snapshot(root.into()).await.unwrap();if s["profiles"].as_array().unwrap().iter().any(|v|v["id"]==profile_id&&v["state"]=="loaded"){loaded=true;break}tokio::time::sleep(Duration::from_millis(300)).await;}assert!(loaded,"split model did not load");
  }));drop(restore);assert_eq!(fs::read(config).unwrap(),original);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
 #[test] #[ignore = "downloads a real 0.5B chat model to D:, registers it and tests chat; keeps the model"]
 fn live_automatic_download_register_and_chat(){
  let root=crate::test_paths::SERVER.as_str().to_owned();let model_root=crate::test_paths::MODELS.as_str().to_owned();let repo="Qwen/Qwen2.5-0.5B-Instruct-GGUF";let file="qwen2.5-0.5b-instruct-q4_k_m.gguf";
  let target=Path::new(&model_root).join("Qwen/Qwen2.5-0.5B-Instruct-GGUF").join(file);assert!(!target.exists(),"Test model already exists; refusing overwrite");
  let outcome=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let details=hub_details(repo.into(),None).await.unwrap();let revision=details["revision"].as_str().unwrap().to_owned();
   println!("Starte Testdownload ({} Bytes)",details["files"].as_array().unwrap().iter().find(|v|v["path"]==file).unwrap()["size"]);
   start_download(repo.into(),revision,file.into(),model_root.clone(),None,Some(root.clone())).await.unwrap();
   let mut last=String::new();let mut done=false;
   for n in 0..3600 {let j=download_status().pop().unwrap();let state=j["status"].as_str().unwrap_or("");if state!=last {println!("Teststatus: {}",state);last=state.to_owned();}
    if state=="complete" {assert!(j["message"].as_str().unwrap_or("").contains("automatisch hinzugefügt"),"{}",j["message"]);done=true;break}
    if state=="error" {panic!("Downloadfehler: {}",j["message"])}
    if state=="registration_pending" && n%50==0 {let _=reconcile_auto_models(root.clone(),model_root.clone()).await;}
    tokio::time::sleep(Duration::from_millis(100)).await;
   }
   assert!(done,"automatische Einrichtung nicht abgeschlossen");assert!(target.is_file());
   let snapshot=crate::server_snapshot(root.clone()).await.unwrap();let profile=snapshot["profiles"].as_array().unwrap().iter().find(|p|p["path"].as_str().is_some_and(|v|v.replace('\\',"/").eq_ignore_ascii_case(&target.to_string_lossy().replace('\\',"/")))).expect("automatic profile missing");
   let id=profile["id"].as_str().unwrap().to_owned();assert_eq!(profile["configuredContext"],8192);println!("Automatisch hinzugefügt: {id}");
   let mut switched=false;for _ in 0..90 {match crate::model_action(root.clone(),id.clone(),"load".into(),None).await {Ok(_)=>{switched=true;break},Err(e) if e.contains("bearbeitet gerade")||e.contains("noch nicht abgeschlossen")=>tokio::time::sleep(Duration::from_secs(1)).await,Err(e)=>panic!("Laden fehlgeschlagen: {e}")}}assert!(switched,"Server blieb belegt");
   let c=crate::client().unwrap();let body=json!({"model":id,"messages":[{"role":"user","content":"What is 2+2? Reply with only the digit."}],"temperature":0,"max_tokens":32});
   let response=c.post("http://127.0.0.1:11113/v1/chat/completions").timeout(Duration::from_secs(90)).json(&body).send().await.unwrap();assert!(response.status().is_success());let answer:Value=response.json().await.unwrap();assert_eq!(answer["model"],id);let text=answer.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or("");assert!(text.contains('4'),"Chatantwort enthielt nicht das erwartete Ergebnis");println!("Chatantwort und Modell-ID geprüft.");
  }));
  let restored=tauri::async_runtime::block_on(async{for _ in 0..90{match crate::model_action(root.clone(),"qwen3.8-27b-8k".into(),"load".into(),None).await{Ok(_)=>return true,Err(e) if e.contains("bearbeitet gerade")||e.contains("noch nicht abgeschlossen")=>tokio::time::sleep(Duration::from_secs(1)).await,Err(_)=>return false}}false});
  assert!(restored,"Das ursprüngliche Qwen-8K-Profil konnte nicht wiederhergestellt werden.");if let Err(e)=outcome{std::panic::resume_unwind(e)}
 }
 #[test] #[ignore = "rechecks a known verified model and its existing live profile"]
 fn live_registration_recovery_does_not_duplicate_or_restart(){
  let root=crate::test_paths::SERVER.as_str().to_owned();let models=crate::test_paths::MODELS.as_str().to_owned();let path=Path::new(&models).join("Qwen/Qwen2.5-0.5B-Instruct-GGUF/qwen2.5-0.5b-instruct-q4_k_m.gguf");
  assert!(path.is_file(),"first run live_automatic_download_register_and_chat");let marker=marker_path(&path).unwrap();assert!(!marker.exists(),"refusing to overwrite a pending marker");
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_file(&self.0);}}let _cleanup=Cleanup(marker.clone());
  let m=Manifest{repo:"Qwen/Qwen2.5-0.5B-Instruct-GGUF".into(),revision:"9217f5db79a29953eb74d5343926648285ec7e67".into(),file:"qwen2.5-0.5b-instruct-q4_k_m.gguf".into(),size:491400032,sha256:"74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db".into()};
  fs::OpenOptions::new().write(true).create_new(true).open(&marker).unwrap().write_all(&serde_json::to_vec(&m).unwrap()).unwrap();
  let before=fs::read_to_string(Path::new(&root).join("config/router.pid")).unwrap();
  tauri::async_runtime::block_on(async{let messages=reconcile_auto_models(root.clone(),models).await.unwrap();assert!(messages.iter().any(|v|v.contains("qwen2.5-0.5b-instruct-q4_k_m-8k")));});
  assert!(!marker.exists());assert_eq!(before,fs::read_to_string(Path::new(&root).join("config/router.pid")).unwrap());
 }
 #[test] #[ignore = "downloads a 1.2 MB public GGUF test fixture from Hugging Face"]
 fn real_small_gguf_is_downloaded_verified_and_never_overwritten(){
  let temp=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("hub-test-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&temp).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(temp.clone());
  tauri::async_runtime::block_on(async{
   let details=hub_details("ggml-org/models".into(),None).await.unwrap();let revision=details["revision"].as_str().unwrap().to_string();let file="tinyllamas/stories260K.gguf";
   assert!(details["files"].as_array().unwrap().iter().any(|v|v["path"]==file));
   start_download("ggml-org/models".into(),revision.clone(),file.into(),temp.to_string_lossy().into_owned(),None,Some("server-not-present".into())).await.unwrap();
   let mut complete=false;for _ in 0..600{let state=download_status().pop().unwrap();if state["status"]=="complete"{assert!(state["message"].as_str().unwrap().contains("unbekannt"));complete=true;break}if state["status"]=="error"{panic!("download failed: {}",state["message"])}tokio::time::sleep(Duration::from_millis(100)).await;}assert!(complete);
   let target=temp.join("ggml-org/models/tinyllamas/stories260K.gguf");assert_eq!(fs::metadata(&target).unwrap().len(),1185376);
   let data=fs::read(&target).unwrap();
   let modified=fs::metadata(&target).unwrap().modified().unwrap();
   let retry=|revision:String,root:String| start_download("ggml-org/models".into(),revision,file.into(),root,None,None);
   let verify=|id:String| async move {
       for _ in 0..600 {
           let state=file_status(&id).unwrap();
           if matches!(state["status"].as_str(),Some("complete"|"error")) {return state}
           tokio::time::sleep(Duration::from_millis(100)).await;
       }
       panic!("Existing file verification timed out");
   };
   let reused=verify(retry(revision.clone(),temp.to_string_lossy().into_owned()).await.unwrap()).await;
   assert_eq!(reused["status"],"complete");
   assert_eq!(fs::metadata(&target).unwrap().modified().unwrap(),modified);
   assert_eq!(fs::read(&target).unwrap(),data);
   let mut wrong=data.clone();wrong[0]^=1;fs::write(&target,&wrong).unwrap();
   let refused=verify(retry(revision.clone(),temp.to_string_lossy().into_owned()).await.unwrap()).await;
   assert_eq!(refused["status"],"error");
   assert_eq!(fs::read(&target).unwrap(),wrong);
   let part=target.with_file_name("stories260K.gguf.nms-part");let manifest=target.with_file_name("stories260K.gguf.nms-part.json");
   fs::remove_file(&target).unwrap();fs::write(&part,&data[..data.len()/2]).unwrap();fs::write(&manifest,serde_json::to_vec(&Manifest{repo:"ggml-org/models".into(),revision:revision.clone(),file:file.into(),size:data.len() as u64,sha256:"270cba1bd5109f42d03350f60406024560464db173c0e387d91f0426d3bd256d".into()}).unwrap()).unwrap();
   let pending=pending_downloads(temp.to_string_lossy().into_owned()).unwrap();assert_eq!(pending.len(),1);assert_eq!(pending[0].file,file);assert_eq!(pending[0].downloaded,data.len() as u64/2);assert!(pending[0].resumable);
   start_download("ggml-org/models".into(),revision.clone(),file.into(),temp.to_string_lossy().into_owned(),None,None).await.unwrap();
   pause_download(download_status().pop().unwrap()["id"].as_str().unwrap().into()).unwrap();let mut paused=false;for _ in 0..100{let state=download_status().pop().unwrap();if state["status"]=="paused"{paused=true;break}tokio::time::sleep(Duration::from_millis(50)).await;}assert!(paused,"download did not pause promptly");
   start_download("ggml-org/models".into(),revision,file.into(),temp.to_string_lossy().into_owned(),None,None).await.unwrap();
   let mut resumed=false;for _ in 0..600{let state=download_status().pop().unwrap();if state["status"]=="complete"{resumed=true;break}if state["status"]=="error"{panic!("resume failed: {}",state["message"])}tokio::time::sleep(Duration::from_millis(100)).await;}assert!(resumed);assert_eq!(fs::read(&target).unwrap(),data);
  });
 }
 #[test] #[ignore = "downloads a 105 MB chat model and temporarily restarts the live model server"]
 fn live_catalog_download_auto_register_and_chat_restores_server(){
  let temp=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("catalog-e2e-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&temp).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(temp.clone());
  let root=crate::test_paths::SERVER.as_str();let config=Path::new(root).join("config/models.ini");let original=fs::read(&config).unwrap();
  struct Restore{root:String,path:PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}
  let restore=Restore{root:root.into(),path:config.clone(),bytes:original.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let repo="bartowski/SmolLM2-135M-Instruct-GGUF";let file="SmolLM2-135M-Instruct-Q4_K_M.gguf";let d=hub_details(repo.into(),None).await.unwrap();assert_eq!(d["pipeline"],"text-generation");let rev=d["revision"].as_str().unwrap().to_owned();
   start_download(repo.into(),rev,file.into(),temp.to_string_lossy().into_owned(),None,Some(root.into())).await.unwrap();
   let mut profile=None;for _ in 0..3600 {let job=download_status().pop().unwrap();match job["status"].as_str().unwrap_or(""){"complete"=>{profile=job["message"].as_str().and_then(|s|s.split("hinzugefügt: ").nth(1)).map(str::to_owned);break},"error"|"registration_pending"=>panic!("{}",job["message"]),_=>tokio::time::sleep(Duration::from_millis(100)).await}}
   let id=profile.expect("automatische Profilanlage nicht bestätigt");let target=temp.join(repo).join(file);assert!(target.is_file());assert!(info_path(&target).unwrap().is_file());assert!(!marker_path(&target).unwrap().exists());
   for _ in 0..100 {let s=crate::server_snapshot(root.into()).await.unwrap();if s["profiles"].as_array().unwrap().iter().any(|p|p["id"]==id){break}tokio::time::sleep(Duration::from_millis(300)).await;}
   let mut loaded=false;for _ in 0..120{match crate::model_action(root.into(),id.clone(),"load".into(),None).await{Ok(_)=>{loaded=true;break},Err(e) if e.contains("bearbeitet gerade")||e.contains("noch nicht abgeschlossen")=>tokio::time::sleep(Duration::from_secs(1)).await,Err(e)=>panic!("Laden: {e}")}}assert!(loaded,"Modell nicht geladen");
   let c=crate::client().unwrap();let response=c.post("http://127.0.0.1:11113/v1/chat/completions").timeout(Duration::from_secs(90)).json(&json!({"model":id,"messages":[{"role":"user","content":"Say hello."}],"max_tokens":24})).send().await.unwrap();assert!(response.status().is_success());let answer:Value=response.json().await.unwrap();assert_eq!(answer["model"],id);assert!(!answer.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or("").trim().is_empty());
  }));drop(restore);assert_eq!(fs::read(config).unwrap(),original);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
 #[test] #[ignore = "downloads a small vision model and projector and temporarily restarts the live model server"]
 fn live_vision_download_manual_projector_and_chat(){
  let temp=Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join(format!("catalog-vision-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir_all(&temp).unwrap();
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}let _cleanup=Cleanup(temp.clone());
  let root=crate::test_paths::SERVER.as_str();let config=Path::new(root).join("config/models.ini");let original=fs::read(&config).unwrap();
  struct Restore{root:String,path:PathBuf,bytes:Vec<u8>}impl Drop for Restore{fn drop(&mut self){if fs::read(&self.path).ok().as_deref()!=Some(self.bytes.as_slice()){let _=crate::launcher(&self.root,"stop");let _=fs::write(&self.path,&self.bytes);let _=crate::launcher(&self.root,"start");}}}
  let restore=Restore{root:root.into(),path:config.clone(),bytes:original.clone()};
  let result=std::panic::catch_unwind(||tauri::async_runtime::block_on(async{
   let repo="ggml-org/SmolVLM2-256M-Video-Instruct-GGUF";let model="SmolVLM2-256M-Video-Instruct-Q4_K_M.gguf";let projector="mmproj-SmolVLM2-256M-Video-Instruct-Q8_0.gguf";
   let d=hub_details(repo.into(),None).await.unwrap();assert_eq!(d["pipeline"],"image-text-to-text");let rev=d["revision"].as_str().unwrap().to_owned();
   for file in [model,projector] {start_download(repo.into(),rev.clone(),file.into(),temp.to_string_lossy().into_owned(),None,Some(root.into())).await.unwrap();let mut done=false;for _ in 0..3600 {let j=download_status().pop().unwrap();match j["status"].as_str().unwrap_or(""){"complete"=>{done=true;break},"error"|"registration_pending"=>panic!("{}",j["message"]),_=>tokio::time::sleep(Duration::from_millis(100)).await}}assert!(done);}
   let model_path=temp.join(repo).join(model);let projector_path=temp.join(repo).join(projector);assert!(!marker_path(&model_path).unwrap().exists());assert!(!marker_path(&projector_path).unwrap().exists());
   let snapshot=crate::server_snapshot(root.into()).await.unwrap();let id=snapshot["profiles"].as_array().unwrap().iter().find(|p|p["path"].as_str().and_then(|path|dunce::canonicalize(path).ok())==dunce::canonicalize(&model_path).ok()).unwrap()["id"].as_str().unwrap().to_owned();let before=crate::profiles::get_profile_settings(root.into(),id.clone()).unwrap();let mut after=before.clone();after.projector=Some(projector_path.to_string_lossy().into_owned());crate::profiles::set_profile_settings(root.into(),id.clone(),temp.to_string_lossy().into_owned(),before,after).await.unwrap();
   let mut loaded=false;for _ in 0..120 {match crate::model_action(root.into(),id.clone(),"load".into(),None).await {Ok(_)=>{loaded=true;break},Err(e) if e.contains("bearbeitet gerade")||e.contains("noch nicht abgeschlossen")=>tokio::time::sleep(Duration::from_secs(1)).await,Err(e)=>panic!("{e}")}}assert!(loaded);
   let image="data:image/jpeg;base64,/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAMCAgMCAgMDAwMEAwMEBQgFBQQEBQoHBwYIDAoMDAsKCwsNDhIQDQ4RDgsLEBYQERMUFRUVDA8XGBYUGBIUFRT/2wBDAQMEBAUEBQkFBQkUDQsNFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBT/wAARCACAAIADASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwD50ooor8MP9UwooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigAooooAKKKKACiiigD/2Q==";
   let response=crate::client().unwrap().post("http://127.0.0.1:11113/v1/chat/completions").timeout(Duration::from_secs(120)).json(&json!({"model":id,"messages":[{"role":"user","content":[{"type":"text","text":"Describe the image briefly."},{"type":"image_url","image_url":{"url":image}}]}],"max_tokens":32})).send().await.unwrap();let status=response.status();let body:Value=response.json().await.unwrap();assert!(status.is_success(),"{body}");assert!(!body.pointer("/choices/0/message/content").and_then(Value::as_str).unwrap_or("").trim().is_empty(),"{body}");
  }));drop(restore);assert_eq!(fs::read(config).unwrap(),original);if let Err(e)=result{std::panic::resume_unwind(e)}
 }
}
