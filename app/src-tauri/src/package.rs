use crate::{hub, profiles};
use serde::Serialize;
use serde_json::Value;
use std::{path::{Path,PathBuf},sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},time::{Duration,Instant}};

#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
struct PackageJob {id:String,model_root:String,transfer_id:Option<String>,repo:String,revision:String,model_file:String,projector_file:Option<String>,registry_sequence:Option<u64>,external_weights:Vec<String>,strata_profile:bool,status:String,current_file:Option<String>,completed:usize,total:usize,message:String,verification_read:u64,verification_total:u64,verification_bytes_per_second:Option<u64>}
struct Active {job:PackageJob,canonical_root:String,verified_paths:Vec<PathBuf>,stop:Arc<AtomicBool>,cancel:Arc<AtomicBool>}
static PACKAGES:Mutex<Vec<Active>>=Mutex::new(Vec::new());
fn change(id: &str, f: impl FnOnce(&mut PackageJob)) {
    if let Ok(mut packages)=PACKAGES.lock() {
        if let Some(item)=packages.iter_mut().find(|item|item.job.id==id){f(&mut item.job)}
    }
}
#[tauri::command]
pub fn package_status()->Vec<Value>{
    PACKAGES.lock().map(|mut packages|{
        packages.retain(|item| item.job.status!="complete" || (!item.verified_paths.is_empty()
            && item.verified_paths.iter().all(|path|path.is_file())));
        packages.iter().filter_map(|item|serde_json::to_value(&item.job).ok()).collect()
    }).unwrap_or_default()
}
#[tauri::command]
pub fn dismiss_package(id:String)->Result<(),String>{
    let mut packages=PACKAGES.lock().map_err(|_|"Paketstatus nicht verfügbar.")?;
    if let Some(index)=packages.iter().position(|item|item.job.id==id){
        if hub::active_status(&packages[index].job.status){return Err("Ein laufendes Paket kann nicht aus der Liste entfernt werden.".into())}
        packages.remove(index);
    }
    Ok(())
}
#[tauri::command]
pub fn pause_package(id:String,cancel:bool)->Result<(),String>{
    let child={
        let mut packages=PACKAGES.lock().map_err(|_|"Paketstatus nicht verfügbar.")?;
        let item=packages.iter_mut().find(|item|item.job.id==id).ok_or("Kein Paket aktiv.")?;
        if !matches!(item.job.status.as_str(),"preparing"|"downloading"|"verifying"){return Err("Dieses Paket kann gerade nicht angehalten werden.".into())}
        item.job.status=if cancel{"cancelling"}else{"pausing"}.into();
        item.cancel.store(cancel,Ordering::Release);
        item.stop.store(true,Ordering::Release);
        item.job.transfer_id.clone()
    };
    if let Some(child)=child{let _=hub::interrupt_download(&child,cancel);}
    Ok(())
}
fn stopped(id:&str,cancel:&AtomicBool){
    change(id,|job|{
        job.status=if cancel.load(Ordering::Acquire){"cancelled"}else{"paused"}.into();
        job.transfer_id=None;
        job.message="Das Paket kann später fortgesetzt werden; vorhandene Dateien bleiben erhalten.".into();
    });
}
fn projector(path:&str)->bool {path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase().contains("mmproj")}
fn get_entry<'a>(entries:&'a [Value],path:&str)->Result<&'a Value,String>{entries.iter().find(|e|e["type"]=="file"&&e["path"].as_str()==Some(path)).ok_or_else(||format!("Datei in der gewählten Revision nicht gefunden: {path}"))}
fn verified_entry<'a>(entries:&'a [Value],path:&str)->Result<&'a Value,String>{let e=get_entry(entries,path)?;let sha=e.pointer("/lfs/oid").and_then(Value::as_str).ok_or_else(||format!("Keine SHA-256-Prüfsumme für {path}."))?;if sha.len()!=64||!sha.chars().all(|c|c.is_ascii_hexdigit())||!e["size"].as_u64().is_some_and(|n|n>0){return Err(format!("Ungültige Dateiinformationen für {path}."))}Ok(e)}
fn append_projector(entries: &[Value], model: &str, extra: Option<&str>, files: &mut Vec<String>) -> Result<(), String> {
    if let Some(path) = extra {
        hub::safe_path(path)?;
        let same_directory = path.rsplit_once('/').map(|(dir, _)| dir)
            == model.rsplit_once('/').map(|(dir, _)| dir);
        if !projector(path) || !path.to_ascii_lowercase().ends_with(".gguf") || files.iter().any(|file| file == path)
            || (path.contains('/') && !same_directory)
        {
            return Err("Bitte eine erkennbare mmproj-Datei aus dem Varianten- oder Repository-Ordner auswählen.".into());
        }
        verified_entry(entries, path)?;
        files.push(path.to_owned());
    }
    Ok(())
}

fn detected_ple_files(
    entries: &[Value], model: &str, extra: Option<&str>, weights: &[String], plan: &crate::ple_catalog::Plan,
) -> Result<(Vec<String>, String), String> {
    let table = plan.tables.iter().find(|table| weights.is_empty() || weights == [table.as_str()])
        .ok_or("Keine passende n-Gram-Datei in dieser Revision bestätigt. Prüfe die Modellkarte und importiere die Dateien manuell.")?;
    verified_entry(entries, model)?;
    verified_entry(entries, table)?;
    let mut files = vec![model.to_owned(), table.clone()];
    append_projector(entries, model, extra, &mut files)?;
    Ok((files, table.clone()))
}
fn package_files(entries:&[Value],model:&str,extra:Option<&str>,weights:&[String])->Result<Vec<String>,String>{
 hub::safe_path(model)?;if !model.to_ascii_lowercase().ends_with(".gguf")||profiles::auxiliary_gguf_file(model){return Err("Bitte ein eigenständiges Hauptmodell auswählen; diese Datei ist eine Zusatzdatei oder ihr Zweck ist unklar.".into())}
 let first=profiles::auto_candidate(model)?.ok_or("Die gewählte Datei ist kein eigenständiges Modell.")?;if first.replace('\\',"/")!=model{return Err("Bitte den ersten Teil der Modellvariante auswählen.".into())}
 let name = model.rsplit('/').next().unwrap_or(model);
 let directory = model.strip_suffix(name).unwrap_or("");
 let mut files = match crate::model_package_recipe::split_parts(name)? {
     Some(parts) => parts.into_iter().map(|part| format!("{directory}{part}")).collect(),
     None => vec![model.to_owned()],
 };
 for f in &files {verified_entry(entries,f)?;}
 append_projector(entries, model, extra, &mut files)?;
 if weights.is_empty() && profiles::requires_external_weights(model) {
     return Err("Dieses Modell benötigt eine externe PLE-GGUF-Datei.".into());
 }
 for weight in weights {
     hub::safe_path(weight)?;
     if files.len()>1 && profiles::external_gguf_file(weight)
        && !profiles::requires_external_weights(model) && name.contains("-of-") {
         return Err("Diese Modellvariante enthält nummerierte GGUF-Teile. Eine alternative Engram-Datei gehört nicht zusätzlich in das Standardpaket.".into());
     }
     if !(weight.to_ascii_lowercase().ends_with(".gguf") || profiles::external_gguf_file(weight)) || !profiles::external_weight_file(weight)
        || weight.contains(',') || files.contains(weight) {
         return Err("Ungültige externe GGUF-Gewichte für dieses Modellpaket.".into());
     }
     verified_entry(entries,weight)?;
     files.push(weight.clone());
 }
 Ok(files)
}
fn resolve_files(
    entries: &[Value], repo: &str, revision: &str, model: &str,
    extra: Option<&str>, weights: &[String],
) -> Result<Vec<String>, String> {
 if crate::model_package_recipe::native_strata(model) {
     hub::safe_path(model)?;
     if crate::model_package_recipe::auxiliary_strata(model) || extra.is_some() {
         return Err("Wähle die Hauptdatei des Strata-Modells. Strata Control bestimmt die passenden Zusatzdateien.".into());
     }
     verified_entry(entries, model)?;
     let recipe=crate::model_package_recipe::STRATA_RECIPES.iter().find(|recipe|recipe.repo.eq_ignore_ascii_case(repo));
     let Some(recipe)=recipe else {
         if !weights.is_empty(){return Err("Für dieses Strata-Paket liegt keine geprüfte Zuordnung für Zusatzdateien vor.".into());}
         return Ok(vec![model.to_owned()]);
     };
     let matches = |file:&crate::model_package_recipe::File| verified_entry(entries,&file.path).is_ok_and(|entry|
         entry["size"].as_u64()==Some(file.size) && entry.pointer("/lfs/oid").and_then(Value::as_str)==Some(file.sha256.as_str()));
     if !recipe.models.iter().any(|file|file.path==model && matches(file)) {
         return Err("Strata-Hauptdatei stimmt nicht mit der geprüften Paketregel überein.".into());
     }
     let table=recipe.alternatives.iter().find(|file|matches(file))
         .ok_or("Passende PLE-Datei fehlt oder stimmt nicht mit der geprüften Paketregel überein.")?;
     let mut files=vec![model.to_owned(),table.path.clone()];
     for weight in weights {
         if files.contains(weight) || !recipe.optional.iter().any(|file|file.path==*weight && matches(file)) {
             return Err(format!("Strata-Zusatzdatei stimmt nicht mit der geprüften Paketregel überein: {weight}"));
         }
         files.push(weight.clone());
     }
     return Ok(files);
 }
 if let Some((recipe, main)) = crate::model_package_recipe::external_ple_recipe(repo,revision,model) {
     let matches = |file: &crate::model_package_recipe::File| verified_entry(entries,&file.path).is_ok_and(|entry|
         entry["size"].as_u64()==Some(file.size) && entry.pointer("/lfs/oid").and_then(Value::as_str)==Some(file.sha256.as_str()));
     if !matches(main) {
         return Err("Die Hauptdatei stimmt nicht mit dem veröffentlichten PLE-Paket überein.".into());
     }
     let table = recipe.alternatives.iter().find(|table| matches(table) && (weights.is_empty() || weights==[table.path.clone()]))
         .ok_or("Passende PLE-Datei fehlt oder stimmt nicht mit der geprüften Paketregel überein.")?;
     return package_files(entries,model,extra,std::slice::from_ref(&table.path));
 }
 let recipe = &*crate::model_package_recipe::RECIPE;
 let special = repo.eq_ignore_ascii_case(&recipe.repo) && revision.len() == 40
     && revision.bytes().all(|byte| byte.is_ascii_hexdigit())
     && recipe.models.iter().any(|file| file.path == model);
 if special {
     let main = recipe.models.iter().find(|file| file.path == model).unwrap();
     let matches = |file: &crate::model_package_recipe::File| verified_entry(entries,&file.path).is_ok_and(|entry|
         entry["size"].as_u64() == Some(file.size)
             && entry.pointer("/lfs/oid").and_then(Value::as_str) == Some(file.sha256.as_str()));
     if !matches(main) {
         return Err(format!("Datei stimmt nicht mit der geprüften Paketregel überein: {}", main.path));
     }
     let table = recipe.alternatives.iter().find(|table| matches(table) && (weights.is_empty() || weights==[table.path.clone()])).ok_or_else(|| format!(
         "Passende PLE-Datei fehlt oder stimmt nicht mit der geprüften Paketregel überein: {}",
         recipe.alternatives.iter().map(|table| table.path.as_str()).collect::<Vec<_>>().join(" / ")
     ))?;
     let mut files = vec![main.path.clone(), table.path.clone()];
     if let Some(path) = extra {
         hub::safe_path(path)?;
         if path.contains('/') || !projector(path) || !path.to_ascii_lowercase().ends_with(".gguf") {
             return Err("Ungültige Vision-Zusatzdatei für dieses Paket.".into());
         }
         verified_entry(entries, path)?;
         files.push(path.to_owned());
     }
     Ok(files)
 } else {
     package_files(entries, model, extra, weights)
 }
}
fn target(root:&Path,repo:&str,file:&str)->Result<PathBuf,String>{let mut out=root.to_owned();for part in repo.split('/').chain(hub::safe_path(file)?){out.push(part)}Ok(out)}

#[tauri::command]
pub async fn start_package_download(repo:String,revision:String,model_file:String,projector_file:Option<String>,model_root:String,hf_token:Option<String>,server_root:Option<String>,external_weights:Option<Vec<String>>,strata_profile:Option<bool>,existing_only:Option<bool>)->Result<String,String>{
 start_package(repo,revision,model_file,projector_file,model_root,hf_token,server_root,external_weights,strata_profile,existing_only,None).await
}
#[tauri::command]
pub async fn start_registered_package_download(repo:String,revision:String,model_file:String,projector_file:Option<String>,model_root:String,hf_token:Option<String>,server_root:Option<String>,external_weights:Option<Vec<String>>,strata_profile:Option<bool>,existing_only:Option<bool>,registry_sequence:u64)->Result<String,String>{
 start_package(repo,revision,model_file,projector_file,model_root,hf_token,server_root,external_weights,strata_profile,existing_only,Some(registry_sequence)).await
}
async fn start_package(repo:String,revision:String,model_file:String,projector_file:Option<String>,model_root:String,hf_token:Option<String>,server_root:Option<String>,external_weights:Option<Vec<String>>,strata_profile:Option<bool>,existing_only:Option<bool>,registry_sequence:Option<u64>)->Result<String,String>{
 hub::repository(&repo)?;hub::safe_path(&repo)?;hub::safe_path(&model_file)?;
 if let Some(p)=&projector_file{hub::safe_path(p)?;}
 if revision.len()!=40||!revision.chars().all(|c|c.is_ascii_hexdigit()){return Err("Ungültige Repository-Revision.".into())}
 let strata_profile=strata_profile.unwrap_or(false);
 let gsq_recipe=&*crate::model_package_recipe::RECIPE;
 if strata_profile && repo.eq_ignore_ascii_case(&gsq_recipe.repo) && gsq_recipe.models.iter().any(|file|
     file.path==model_file && !file.strata_backends.is_empty() && !file.strata_backends.iter().any(|backend| backend=="cuda")) {
     return Err("Diese Modellvariante wird von Strata unter NVIDIA CUDA nicht unterstützt.".into());
 }
 let canonical_root=dunce::canonicalize(&model_root).ok().filter(|path|path.is_dir())
     .ok_or("Modellverzeichnis existiert nicht.")?.to_string_lossy().into_owned();
 let slot=hub::reserve_slot()?;
 let id=hub::new_job_id();
 let stop=Arc::new(AtomicBool::new(false));
 let cancel=Arc::new(AtomicBool::new(false));
 let weights=external_weights.unwrap_or_default();
 let registered = match registry_sequence {
     Some(sequence) => Some(crate::package_registry::find_at(sequence,&repo,&revision,&model_file)
         .ok_or("Die gewählte Version des Paketregisters ist nicht mehr verfügbar.")?),
     None => crate::package_registry::find(&repo,&revision,&model_file),
 };
 let registered = registered.map(|variant| {
     use crate::package_registry::Runtime;
     let runtime=if strata_profile { Runtime::Strata } else { Runtime::Llama };
     let selections=projector_file.iter().chain(&weights).cloned().collect::<Vec<_>>();
     crate::package_registry::resolve(variant,runtime,&selections)
 }).transpose()?;

 {
     let mut packages=PACKAGES.lock().map_err(|_|"Paketstatus nicht verfügbar.")?;
     let same_target=|item:&Active| item.canonical_root.eq_ignore_ascii_case(&canonical_root)
         &&item.job.repo.eq_ignore_ascii_case(&repo)&&item.job.model_file.eq_ignore_ascii_case(&model_file);
     if packages.iter().any(|item|same_target(item)&&hub::active_status(&item.job.status)){
         return Err("Für diese Datei läuft bereits ein Download.".into());
     }
     packages.retain(|item|!same_target(item));
     packages.push(Active{
         job:PackageJob{id:id.clone(),repo:repo.clone(),revision:revision.clone(),model_file:model_file.clone(),projector_file:projector_file.clone(),external_weights:weights.clone(),registry_sequence,strata_profile,model_root:model_root.clone(),status:"preparing".into(),current_file:None,transfer_id:None,completed:0,total:0,message:"Dateien und Prüfsummen werden geprüft …".into(),verification_read:0,verification_total:0,verification_bytes_per_second:None},
         canonical_root:canonical_root.clone(),verified_paths:vec![],stop:stop.clone(),cancel:cancel.clone(),
     });
 }
 let task_id=id.clone();
 tauri::async_runtime::spawn(async move {
     let _slot=slot;
     if let Err(error)=run(&task_id,repo,revision,model_file,projector_file,canonical_root,hf_token,server_root,weights,strata_profile,existing_only.unwrap_or(false),stop.clone(),cancel.clone(),registered).await {
         if stop.load(Ordering::Acquire){stopped(&task_id,&cancel)}
         else{change(&task_id,|job|{job.status="error".into();job.transfer_id=None;job.message=error});}
     }
 });
 Ok(id)
}
async fn run(id:&str,repo:String,revision:String,model:String,extra:Option<String>,model_root:String,token:Option<String>,server_root:Option<String>,weights:Vec<String>,strata_profile:bool,existing_only:bool,stop:Arc<AtomicBool>,cancel:Arc<AtomicBool>,registered:Option<crate::package_registry::Plan>)->Result<(),String>{
 let c=hub::client(token.as_deref())?;let meta=hub::response_json(&c,hub::url(&repo,"metadata",Some(revision.as_str()),None)?).await?;if meta["sha"].as_str()!=Some(revision.as_str()){return Err("Metadaten gehören nicht zur gewählten Revision.".into())}
 let pipeline=hub::model_pipeline(&meta);
 let tags=hub::model_tags(&meta);
 let (entries,truncated)=hub::tree_files(&c,&repo,&revision).await?;if truncated{return Err("Die Dateiliste ist unvollständig; das Paket kann nicht sicher zusammengestellt werden.".into())}
 let (files, detected_table) = if let Some(plan)=&registered {
     let mut trees = std::collections::HashMap::new();
     for asset in plan.assets() {
         let source = asset.source(&plan.variant);
         if source == (repo.as_str(), revision.as_str()) {
             crate::package_registry::check_hub(asset, &entries)?;
         } else {
             if !trees.contains_key(&source) {
                 let (external, truncated) = hub::tree_files(&c,source.0,source.1).await?;
                 if truncated { return Err("Die Dateiliste einer Zusatzquelle ist unvollständig.".into()); }
                 trees.insert(source, external);
             }
             crate::package_registry::check_hub(asset, &trees[&source])?;
         }
     }
     (plan.assets().map(|asset| {
         let (source, revision) = asset.source(&plan.variant);
         (source.to_owned(),revision.to_owned(),asset.path.clone(),asset.size,asset.sha256.clone())
     }).collect::<Vec<_>>(),None)
 } else {
     let ple=crate::ple_catalog::resolve(&c,&repo,&revision,&entries,&model).await?;
     let (files,table)=if ple.required {
         let (files,table)=detected_ple_files(&entries,&model,extra.as_deref(),&weights,&ple)?;
         (files,Some(table))
     } else {
         (resolve_files(&entries,&repo,&revision,&model,extra.as_deref(),&weights)?,None)
     };
     let files=files.into_iter().map(|file| {
         let entry=verified_entry(&entries,&file)?;
         Ok::<_,String>((repo.clone(),revision.clone(),file,entry["size"].as_u64().unwrap(),
             entry.pointer("/lfs/oid").and_then(Value::as_str).unwrap().to_owned()))
     }).collect::<Result<Vec<_>,_>>()?;
     (files,table)
 };
 let root=dunce::canonicalize(&model_root).map_err(|_|"Modellordner nicht lesbar.")?;
 change(id,|j|{
     j.total=files.len();
     j.message=if existing_only {"Vorhandene Paketdateien werden geprüft."} else {"Modellpaket wird geladen und jede Datei geprüft."}.into();
 });
 for (index,(source,source_revision,file,total,digest)) in files.iter().enumerate(){if stop.load(Ordering::Acquire){stopped(id,&cancel);return Ok(())}change(id,|j|{j.current_file=Some(file.clone());j.completed=index;j.status=if existing_only{"preparing"}else{"downloading"}.into();j.verification_read=0;j.verification_total=0;});let destination=target(&root,source,file)?;
  loop {
   if stop.load(Ordering::Acquire){stopped(id,&cancel);return Ok(())}
   if destination.exists(){
    let actual=dunce::canonicalize(&destination).map_err(|_|"Vorhandene Datei nicht lesbar.")?;
    if !actual.starts_with(&root)||!actual.is_file(){return Err("Vorhandene Datei liegt außerhalb des Modellordners.".into())}
    let total = *total;
    if std::fs::metadata(&actual).map_err(|_|"Vorhandene Datei nicht lesbar.")?.len()!=total{return Err(format!("Vorhandene Datei hat eine andere Größe und bleibt erhalten: {file}"))}
    let digest=digest.clone();
    change(id,|job|{
        if stop.load(Ordering::Acquire) { return; }
        job.status="verifying".into();
        job.message="Vorhandene Datei wird anhand der SHA-256 geprüft.".into();
        job.verification_read=0;
        job.verification_total=total;
        job.verification_bytes_per_second=None;
    });
    let job_id = id.to_owned();
    let store_root=root.clone();
    let check_stop = stop.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut last_update = Instant::now();
        let mut rate = hub::TransferRate::new(last_update, 0);
        hub::verify_checksum_with_progress(&actual, &digest, |bytes| {
            if check_stop.load(Ordering::Acquire) { return Err("Dateiprüfung unterbrochen.".into()); }
            let now = Instant::now();
            if bytes >= total || now.duration_since(last_update) >= Duration::from_millis(200) {
                last_update = now;
                rate.record(now, bytes);
                change(&job_id, |job| {
                    job.verification_read = bytes.min(total);
                    job.verification_bytes_per_second = rate.speed(now);
                });
            }
            Ok(())
        })?;
        crate::model_store::remember_verified(&store_root,&actual,&digest);
        Ok::<_,String>(())
    }).await.map_err(|_|"Dateiprüfung fehlgeschlagen.")?
        .map_err(|_|format!("SHA-256 der vorhandenen Datei stimmt nicht; sie bleibt unverändert: {file}"))?;
    break;
   }
   if existing_only {
       return Err(format!("Für die Einrichtung fehlt eine lokale Paketdatei: {file}"));
   }
   if hub::target_in_progress(&destination){
       tokio::time::sleep(Duration::from_millis(200)).await;
       continue;
   }
   let transfer=match hub::start_download_internal(source.clone(),source_revision.clone(),file.clone(),model_root.clone(),token.clone(),None,None,registered.as_ref().map(|_|(*total,digest.as_str()))).await{
       Ok(id)=>id,
       Err(error)=>{
           if destination.exists()||hub::target_in_progress(&destination){continue}
           return Err(error)
       }
   };
   change(id,|job|job.transfer_id=Some(transfer.clone()));
   let result=loop {
       if stop.load(Ordering::Acquire){let _=hub::interrupt_download(&transfer,cancel.load(Ordering::Acquire));}
       let job=hub::file_status(&transfer).ok_or("Dateistatus ist nicht verfügbar.")?;
       match job["status"].as_str().unwrap_or(""){
           "complete"=>break Ok(true),
           "paused"|"cancelled"=>break Ok(false),
           "error"=>break Err(job["message"].as_str().unwrap_or("Download fehlgeschlagen.").to_owned()),
           _=>tokio::time::sleep(Duration::from_millis(200)).await,
       }
   };
   hub::forget_package_file(&transfer);
   change(id,|job|job.transfer_id=None);
   if !result?{stopped(id,&cancel);return Ok(())}
   break;
  }
  change(id,|job|{job.completed=index+1;job.message="Datei SHA-256-geprüft.".into()});

 }
 if stop.load(Ordering::Acquire){stopped(id,&cancel);return Ok(())}
 let verified_paths=files.iter().map(|(source,_,file,_,_)|target(&root,source,file)).collect::<Result<Vec<_>,_>>()?;
 if let Ok(mut packages)=PACKAGES.lock()
     && let Some(item)=packages.iter_mut().find(|item|item.job.id==id) {
     item.verified_paths=verified_paths.clone();
 }
 if let Some(plan)=registered {
     let Some(server)=server_root else {
         change(id,|j|{j.status="complete".into();j.message="Alle Registerdateien wurden geprüft.".into()});
         return Ok(());
     };
     let paths=verified_paths.iter().map(|file| {
         dunce::canonicalize(file).map_err(|_|format!("Paketdatei nicht gefunden: {}",file.display()))
     }).collect::<Result<Vec<_>,_>>()?;
     change(id,|j|{j.status="registering".into();j.current_file=None;j.message="Geprüftes Modellpaket wird eingerichtet …".into()});
     let result=crate::package_registry::register_paths(server,model_root,plan,paths,Some(stop.clone())).await;
     if stop.load(Ordering::Acquire) { stopped(id,&cancel);return Ok(()) }
     match result {
         Ok(profile)=>change(id,|j|{j.status="complete".into();j.message=format!("Dateien geprüft; Modell zum Server hinzugefügt: {profile}.")}),
         Err(error)=>change(id,|j|{j.status="registration_pending".into();j.message=format!("Dateien geprüft; Servereinrichtung ausstehend: {error}")}),
     }
     return Ok(());
 }
 let files=files.into_iter().map(|(_,_,path,_,_)|path).collect::<Vec<_>>();
 let ista = repo.eq_ignore_ascii_case(&crate::model_package_recipe::RECIPE.repo)
     && crate::model_package_recipe::model(&model).is_some();
 let external = if let Some(table) = &detected_table {
     vec![table]
 } else if ista {
     crate::model_package_recipe::RECIPE.alternatives.iter().filter(|table| files.contains(&table.path)).map(|table| &table.path).collect()
 } else if let Some((recipe,_)) = crate::model_package_recipe::external_ple_recipe(&repo,&revision,&model) {
     recipe.alternatives.iter().filter(|table| files.contains(&table.path)).map(|table| &table.path).collect::<Vec<_>>()
 } else {
     weights.iter().collect()
 };
 if strata_profile && let Some(server)=server_root.as_deref() {
     let main=target(&root,&repo,&model)?;
     change(id,|j|{j.status="registering".into();j.current_file=None;j.message="Strata-Profil wird vorbereitet …".into()});
     let projector=extra.as_deref().map(|file|target(&root,&repo,file)).transpose()?;
     let native=crate::model_package_recipe::native_strata(&model);
     let ple=if !native && external.len()==1 { Some(target(&root,&repo,external[0])?) } else { None };
     let companions=if native {files[1..].iter().collect()} else if ple.is_none() {external.clone()} else {Vec::new()};
     let companions=companions.into_iter().map(|file|target(&root,&repo,file)).collect::<Result<Vec<_>,_>>()?;
     let assets=crate::strata_import::PackageAssets {projector,ple,companions};
     let prepared=crate::strata_import::prepare(server.to_owned(),model_root,main.to_string_lossy().into_owned(),Some(assets),Some(stop.clone())).await;
     if stop.load(Ordering::Acquire){stopped(id,&cancel);return Ok(())}
     match prepared {
         Ok(profile_id)=>change(id,|j|{j.status="complete".into();j.message=format!("Dateien geprüft. Strata-Profil wurde angelegt: {profile_id}.")}),
         Err(error)=>change(id,|j|{j.status="registration_pending".into();j.message=format!("Dateien geprüft; Servereinrichtung ausstehend: {error}")}),
     }
     return Ok(());
 }
 if crate::model_package_recipe::native_strata(&model) {
     change(id,|j|{j.status="complete".into();j.message="Strata-Datei geprüft. Unter Meine Modelle für Strata einrichten.".into()});
     return Ok(());
 }
 let chat=matches!(pipeline,Some("text-generation"|"conversational"|"image-text-to-text"))||(pipeline.is_none()&&tags.iter().any(|tag|matches!(tag.as_str(),"conversational"|"text-generation"|"image-text-to-text")));
 if !chat{change(id,|j|{j.status="complete".into();j.message="Alle erkannten Dateien sind geprüft. Der Modelltyp ist unbekannt oder kein Chatmodell; die Einrichtung erfolgt nicht automatisch.".into()});return Ok(())}
 let Some(server)=server_root else{change(id,|j|{j.status="complete".into();j.message="Alle erkannten Dateien sind geprüft; es wurde kein Server zur automatischen Einrichtung angegeben.".into()});return Ok(())};
 let main=target(&root,&repo,&model)?;let proj=extra.as_ref().map(|p|target(&root,&repo,p)).transpose()?;change(id,|j|{j.status="registering".into();j.current_file=None;j.message="Dateien geprüft; Modell wird zum Server hinzugefügt, sobald der Slot frei ist.".into()});
 let _registration=hub::PROFILE_REGISTRATION.lock().await;
 let shards=external.into_iter().map(|file|target(&root,&repo,file).map(|p|p.to_string_lossy().replace('\\',"/"))).collect::<Result<Vec<_>,_>>()?;
 let external_ple_required = if shards.is_empty() {
     let main = main.clone();
     tauri::async_runtime::spawn_blocking(move||crate::model_package_recipe::external_qwen4_ple(&main).map(|layout|layout.is_some()))
         .await.map_err(|_|"PLE-Prüfung konnte nicht abgeschlossen werden.")??
 } else { false };
 let (shards, table) = if ista || detected_table.is_some() {
     (None, shards.into_iter().next())
 } else {
     ((!shards.is_empty()).then(||shards.join(",")), None)
 };
 let result = if external_ple_required {
     Err("Wähle die passende externe PLE-GGUF-Datei für dieses Paket aus.".into())
 } else {
     profiles::auto_register_package(server,model_root,main.to_string_lossy().into_owned(),proj.map(|p|p.to_string_lossy().into_owned()),shards,table).await
 };
 match result {
     Ok(profiles::AutoOutcome::Ready(profile_id))=>change(id,|j|{j.status="complete".into();j.message=format!("Alle erkannten Dateien SHA-256-geprüft; Modell zum Server hinzugefügt: {profile_id}.")}),
     Ok(_)=>return Err("Modellpaket ist noch unvollständig oder nur eine Zusatzdatei.".into()),
     Err(error)=>change(id,|j|{j.status="registration_pending".into();j.message=format!("Dateien geprüft; Servereinrichtung ausstehend: {error}")}),
 }
 Ok(())
}

#[cfg(test)] mod tests {use super::*;use serde_json::json;
 #[test]
 fn native_strata_package_requires_the_pinned_table_and_keeps_drafts_optional() {
     let recipe=&crate::model_package_recipe::STRATA_RECIPES[0];
     let main=&recipe.models[0];
     let ple=&recipe.alternatives[1];
     let mtp=&recipe.optional[0];
     let entries=[main,ple,mtp].map(|file| json!({"type":"file","path":file.path,"size":file.size,"lfs":{"oid":file.sha256}}));
     let files=resolve_files(&entries,&recipe.repo,"revision",&main.path,None,&[]).unwrap();
     assert_eq!(files,vec![main.path.clone(),ple.path.clone()]);
     let files=resolve_files(&entries,&recipe.repo,"revision",&main.path,None,&[mtp.path.clone()]).unwrap();
     assert_eq!(files,vec![main.path.clone(),ple.path.clone(),mtp.path.clone()]);
     assert!(resolve_files(&entries[..1],&recipe.repo,"revision",&main.path,None,&[]).is_err());
     assert!(resolve_files(&entries,&recipe.repo,"revision",&mtp.path,None,&[]).is_err());
 }
 #[test]
 fn packs_no_ple_backbone_and_selected_weights_from_same_revision() {
     let files=vec![file("model-no-ple-Q4_K_M.gguf"),file("engram/weights-ple-Q8_0.gguf_file"),file("another-model.gguf")];
     let main="model-no-ple-Q4_K_M.gguf";
     let ple="engram/weights-ple-Q8_0.gguf_file".to_owned();
     assert!(profiles::auto_candidate(&ple).unwrap().is_none());
     assert!(package_files(&files,main,None,&[]).is_err());
     assert!(package_files(&files,main,None,&["another-model.gguf".to_owned()]).is_err());
     assert!(package_files(&files,main,None,&[ple.clone(),ple.clone()]).is_err());
     assert_eq!(package_files(&files,main,None,&[ple.clone()]).unwrap(),vec![main.to_owned(),ple]);
 }
 #[test]
 fn resolves_verified_shared_table_only_for_its_published_package() {
     let recipe = &*crate::model_package_recipe::RECIPE;
     let model = recipe.models.iter().find(|file| file.path.contains("IQ3_XXS")).unwrap();
     let table = &recipe.alternatives[0];
     let entry = |file: &crate::model_package_recipe::File| {
         json!({"type":"file","path":file.path,"size":file.size,"lfs":{"oid":file.sha256}})
     };
     let files = vec![entry(model), entry(table)];
     let resolve = |files: &[Value], repo: &str, revision: &str| {
         resolve_files(files, repo, revision, &model.path, None, &[])
     };
     assert_eq!(resolve(&files, &recipe.repo, &recipe.revision).unwrap(), vec![model.path.clone(), table.path.clone()]);
     let alternate = &recipe.alternatives[1];
     assert_eq!(resolve(&[entry(model),entry(alternate)], &recipe.repo, &"f".repeat(40)).unwrap(),
         vec![model.path.clone(), alternate.path.clone()]);
     assert_eq!(resolve_files(&[entry(model),entry(table),entry(alternate)],&recipe.repo,&recipe.revision,
         &model.path,None,std::slice::from_ref(&alternate.path)).unwrap(),vec![model.path.clone(),alternate.path.clone()]);
     assert!(resolve(&files[..1], &recipe.repo, &recipe.revision).unwrap_err().contains(&table.path));
     assert!(resolve(&files, "other/repo", &recipe.revision).is_err());
     let mut tampered = files;
     tampered[1]["lfs"]["oid"] = json!("f".repeat(64));
     assert!(resolve(&tampered, &recipe.repo, &recipe.revision).is_err());
 }
 #[test]
 fn resolves_orca_as_main_and_required_ple_with_optional_vision() {
     let repo = "master-is-six/Qwen4-35B-A3B-RP-Uncensored-Orca-RCO-GGUF";
     let revision = "d12c45a72ac89a5e58772004f0b0259229f3b3c3";
     let model = "Qwen4-35B-A3B-RP-Uncensored-OrcaRCO-IQ3_XXS.gguf";
     let (recipe, main) = crate::model_package_recipe::external_ple_recipe(repo,revision,model).unwrap();
     let ple = &recipe.alternatives[0];
     let entry = |file: &crate::model_package_recipe::File| {
         json!({"type":"file","path":file.path,"size":file.size,"lfs":{"oid":file.sha256}})
     };
     let projector = "Qwen4-35B-A3B-RP-Uncensored-mmproj-F16.gguf";
     let mut entries = vec![entry(main),entry(ple),file(projector)];
     assert_eq!(resolve_files(&entries,repo,revision,model,None,&[]).unwrap(),[model,&ple.path]);
     assert_eq!(resolve_files(&entries,repo,revision,model,Some(projector),&[]).unwrap(),[model,projector,&ple.path]);
     entries[1]["lfs"]["oid"]=json!("f".repeat(64));
     assert!(resolve_files(&entries,repo,revision,model,None,&[]).is_err());
 }
 #[test]
 #[ignore = "verifies existing Orca files against Hugging Face and registers only in an isolated offline server"]
 fn existing_orca_package_registers_for_llama_without_a_transfer() {
     let model_root = std::env::var("NMS_TEST_ORCA_MODEL_ROOT").expect("select a root with the downloaded Orca package");
     let server = std::env::temp_dir().join(format!("nms-orca-registration-{}",getrandom::u64().unwrap()));
     std::fs::create_dir_all(server.join("config")).unwrap();
     std::fs::write(server.join("launcher.ps1"),"# Offline acceptance fixture").unwrap();
     std::fs::write(server.join("config/models.ini"),"version = 1\n").unwrap();
     let sockets = (0..3).map(|_|std::net::TcpListener::bind("127.0.0.1:0").unwrap()).collect::<Vec<_>>();
     let ports = sockets.iter().map(|socket|socket.local_addr().unwrap().port()).collect::<Vec<_>>();
     drop(sockets);
     std::fs::write(server.join("config/api-network.json"),json!({
         "localEnabled":false,"lanEnabled":false,"lanAddress":"127.0.0.1",
         "httpPort":ports[0],"httpsPort":ports[1],"internalPort":ports[2]
     }).to_string()).unwrap();
     tauri::async_runtime::block_on(async {
         let id = start_package_download(
             "master-is-six/Qwen4-35B-A3B-RP-Uncensored-Orca-RCO-GGUF".into(),
             "d12c45a72ac89a5e58772004f0b0259229f3b3c3".into(),
             "Qwen4-35B-A3B-RP-Uncensored-OrcaRCO-IQ3_XXS.gguf".into(),Some("Qwen4-35B-A3B-RP-Uncensored-mmproj-F16.gguf".into()),
             model_root,None,Some(server.to_string_lossy().into_owned()),None,Some(false),Some(true)
         ).await.unwrap();
         for _ in 0..600 {
             let row=package_status().into_iter().find(|row|row["id"]==id).unwrap();
             assert!(row["transferId"].is_null());
             match row["status"].as_str().unwrap() {
                 "complete" => {
                     assert_eq!(row["completed"],3);
                     let config=std::fs::read_to_string(server.join("config/models.ini")).unwrap();
                     assert!(config.lines().any(|line|line.starts_with("shard = ")&&line.ends_with("ngram/Qwen4-35B-A3B-ngram-Q8_0.gguf")));
                     assert!(config.lines().any(|line|line.starts_with("mmproj = ")&&line.ends_with("mmproj-F16.gguf")));
                     return;
                 }
                 "error"|"registration_pending" => panic!("{}",row["message"]),
                 _=>tokio::time::sleep(Duration::from_millis(250)).await,
             }
         }
         panic!("Timed out while verifying the local package");
     });
 }
 #[test]
 #[ignore = "checks live Hugging Face catalogs without downloading weights"]
 fn published_strata_catalog_packages_resolve_all_roles() {
     tauri::async_runtime::block_on(async {
         let client = hub::client(None).unwrap();
         let snapshots = async |repo: &str| {
             let current = hub::response_json(&client,hub::url(repo,"metadata",None,None).unwrap()).await.unwrap();
             let revision = current["sha"].as_str().unwrap().to_owned();
             let (entries, truncated) = hub::tree_files(&client,repo,&revision).await.unwrap();
             assert!(!truncated);
             (revision,entries)
         };
         let gsq = &*crate::model_package_recipe::RECIPE;
         let (rev, entries) = snapshots(&gsq.repo).await;
         let projector = "mmproj-Qwen4-35B-A3B-BF16.gguf";
         for main in &gsq.models {
             assert_eq!(resolve_files(&entries,&gsq.repo,&rev,&main.path,Some(projector),&[]).unwrap(),
                 [main.path.clone(),gsq.alternatives[0].path.clone(),projector.to_owned()]);
         }
         let native = &crate::model_package_recipe::STRATA_RECIPES[0];
         let (rev, entries) = snapshots(&native.repo).await;
         let optional: Vec<_> = native.optional.iter().map(|file| file.path.clone()).collect();
         for main in &native.models {
             let files = resolve_files(&entries,&native.repo,&rev,&main.path,None,&optional).unwrap();
             assert_eq!(files[0],main.path);
             assert_eq!(files[1],native.alternatives[0].path);
             assert_eq!(files[2..],optional);
         }
     });
 }
 fn file(name:&str)->Value{json!({"type":"file","path":name,"size":100,"lfs":{"oid":"a".repeat(64)}})}
 #[test]
 fn dflash_files_cannot_be_downloaded_as_a_main_model() {
     let drafts = ["MTP/dflash-Qwen4-35B-A3B-Q4_K_M.gguf", "model_DFlash2_Q8_0.gguf"];
     let native_draft = "model-DFlash2.strata";
     let main = "MTP/Qwen4-35B-A3B-Q4_K_M.gguf";
     let files = [file(drafts[0]), file(drafts[1]), file(native_draft), file(main)];

     for draft in drafts {
         assert!(package_files(&files, draft, None, &[]).is_err());
         assert_eq!(profiles::auto_candidate(draft).unwrap(), None);
     }
     assert!(resolve_files(&files, "owner/repo", &"a".repeat(40), native_draft, None, &[]).is_err());
     assert_eq!(package_files(&files, main, None, &[]).unwrap(), [main]);
 }
 #[test]fn resolves_all_shards_and_selected_projector(){let files=vec![file("x/model-Q4-00001-of-00002.gguf"),file("x/model-Q4-00002-of-00002.gguf"),file("x/mmproj-F16.gguf"),file("x/mmproj-Q8.gguf")];let r=package_files(&files,"x/model-Q4-00001-of-00002.gguf",Some("x/mmproj-F16.gguf"),&[]).unwrap();assert_eq!(r,vec!["x/model-Q4-00001-of-00002.gguf","x/model-Q4-00002-of-00002.gguf","x/mmproj-F16.gguf"]);assert!(package_files(&files,"x/model-Q4-00001-of-00002.gguf",None,&[]).is_ok());assert!(package_files(&files,"x/model-Q4-00002-of-00002.gguf",Some("x/mmproj-F16.gguf"),&[]).is_err());assert!(package_files(&files[..2],"x/model-Q4-00001-of-00002.gguf",None,&[]).is_ok());assert!(package_files(&files[..1],"x/model-Q4-00001-of-00002.gguf",None,&[]).is_err());}
 #[test]fn rejects_auxiliary_as_main_and_unsafe_paths(){let f=vec![file("mmproj-F16.gguf"),file("model-Q4.gguf")];assert!(package_files(&f,"mmproj-F16.gguf",None,&[]).is_err());assert!(package_files(&f,"../model-Q4.gguf",None,&[]).is_err());assert!(package_files(&f,"model-Q4.gguf",Some("model-Q4.gguf"),&[]).is_err());}
 #[test]fn does_not_attach_a_projector_from_another_model_directory(){let f=vec![file("text/model-Q4.gguf"),file("different/mmproj-F16.gguf")];assert_eq!(package_files(&f,"text/model-Q4.gguf",None,&[]).unwrap(),vec!["text/model-Q4.gguf"]);assert!(package_files(&f,"text/model-Q4.gguf",Some("different/mmproj-F16.gguf"),&[]).is_err());}
 #[test] #[ignore="downloads a small split fixture from Hugging Face into an isolated temporary directory"]
 fn live_split_package_pause_resume_and_verify_existing(){
  let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let dir=base.join(format!("package-fixture-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));std::fs::create_dir_all(&dir).unwrap();assert_eq!(dir.parent().unwrap(),base);
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");if let (Ok(base),Ok(dir))=(dunce::canonicalize(base),dunce::canonicalize(&self.0)){if dir.parent()==Some(base.as_path())&&dir.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.starts_with("package-fixture-")){let _=std::fs::remove_dir_all(dir);}}}}let _cleanup=Cleanup(dir.clone());
  tauri::async_runtime::block_on(async{
   let repo="ggml-org/models";let model="tinyllamas/split/stories15M-q8_0-00001-of-00003.gguf";let d=hub::hub_details(repo.into(),None).await.unwrap();let rev=d["revision"].as_str().unwrap().to_owned();let root=dir.to_string_lossy().into_owned();
   start_package_download(repo.into(),rev.clone(),model.into(),None,root.clone(),None,None,None,None,None).await.unwrap();pause_package(package_status().pop().unwrap()["id"].as_str().unwrap().into(),false).unwrap();let mut paused=false;for _ in 0..600{let p=package_status().pop().unwrap();if p["status"]=="paused"{paused=true;break}if p["status"]=="error"{panic!("{}",p["message"])}tokio::time::sleep(Duration::from_millis(100)).await}assert!(paused);
   start_package_download(repo.into(),rev.clone(),model.into(),None,root.clone(),None,None,None,None,None).await.unwrap();let mut done=false;for _ in 0..2400{let p=package_status().pop().unwrap();if p["status"]=="complete"{assert_eq!(p["completed"],3);assert_eq!(p["total"],3);done=true;break}if p["status"]=="error"{panic!("{}",p["message"])}tokio::time::sleep(Duration::from_millis(100)).await}assert!(done);for n in 1..=3{assert!(dir.join(format!("ggml-org/models/tinyllamas/split/stories15M-q8_0-{n:05}-of-00003.gguf")).is_file())}
   let first=dir.join("ggml-org/models/tinyllamas/split/stories15M-q8_0-00001-of-00003.gguf");let original=std::fs::read(&first).unwrap();let mut bad=original.clone();bad[0]^=1;std::fs::write(&first,&bad).unwrap();
   start_package_download(repo.into(),rev,model.into(),None,root,None,None,None,None,None).await.unwrap();let mut rejected=false;for _ in 0..600{let p=package_status().pop().unwrap();if p["status"]=="error"{assert!(p["message"].as_str().unwrap().contains("SHA-256"));rejected=true;break}tokio::time::sleep(Duration::from_millis(100)).await}assert!(rejected);assert_eq!(std::fs::read(first).unwrap(),bad);
  });
 }
 #[test] #[ignore="downloads a vision model and projector and registers them on an isolated test server"]
 fn live_vision_package_registers_projector_on_isolated_server(){
  let runtime=std::env::var("NMS_VISION_TEST_LLAMA_SERVER").expect("Set NMS_VISION_TEST_LLAMA_SERVER to a test llama-server.exe");
  assert!(Path::new(&runtime).is_absolute() && Path::new(&runtime).is_file());
  let probe=std::net::TcpListener::bind(("127.0.0.1",0)).expect("reserve isolated port");let port=probe.local_addr().unwrap().port();drop(probe);let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let dir=base.join(format!("package-vision-{}",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));let server=dir.join("server");let models=dir.join("models");std::fs::create_dir_all(server.join("config")).unwrap();std::fs::create_dir_all(&models).unwrap();assert_eq!(dir.parent().unwrap(),base);
  struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let root=self.0.join("server").to_string_lossy().into_owned();let _=crate::launcher(&root,"stop");let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");if let (Ok(base),Ok(dir))=(dunce::canonicalize(base),dunce::canonicalize(&self.0)){if dir.parent()==Some(base.as_path())&&dir.file_name().and_then(|s|s.to_str()).is_some_and(|s|s.starts_with("package-vision-")){let _=std::fs::remove_dir_all(dir);}}}}let _cleanup=Cleanup(dir.clone());
  let bin=server.join("bin");
  std::fs::create_dir(&bin).unwrap();
  let runtime=Path::new(&runtime);
  for entry in std::fs::read_dir(runtime.parent().unwrap()).unwrap().flatten() {
   if entry.path()==runtime || entry.path().extension().is_some_and(|ext|ext.eq_ignore_ascii_case("dll")) {
    let source=entry.path();
    let destination=bin.join(entry.file_name());
    if std::fs::hard_link(&source,&destination).is_err(){std::fs::copy(source,destination).unwrap();}
   }
  }
  std::fs::write(server.join("config/api-network.json"),json!({"localEnabled":false,"lanEnabled":false,"lanAddress":"127.0.0.1","httpPort":12771,"httpsPort":12772,"internalPort":port}).to_string()).unwrap();std::fs::write(server.join("config/server-access.json"),r#"{"apiKeyEnabled":false}"#).unwrap();std::fs::write(server.join("config/models.ini"),"version = 1\n[isolated-base]\nmodel = fixture.gguf\nctx-size = 1024\nn-gpu-layers = 0\nparallel = 1\nload-on-startup = false\n").unwrap();
  let script=r#"param([string]$Action)
$ErrorActionPreference='Stop'
$pidFile=Join-Path $PSScriptRoot 'config\router.pid'
if($Action -eq 'stop') { if(Test-Path -LiteralPath $pidFile) { $testPid=[int](Get-Content -LiteralPath $pidFile -Raw); $p=Get-CimInstance Win32_Process -Filter "ProcessId=$testPid"; if($p -and $p.CommandLine.Contains($PSScriptRoot) -and $p.Name -eq 'llama-server.exe') {Stop-Process -Id $testPid -Force; Wait-Process -Id $testPid -ErrorAction SilentlyContinue -Timeout 10}; Remove-Item -LiteralPath $pidFile -Force }; exit 0 }
$env:CUDA_VISIBLE_DEVICES='-1';$ini=Join-Path $PSScriptRoot 'config\models.ini'
$nmsPort=(Get-Content (Join-Path $PSScriptRoot 'config/api-network.json') -Raw | ConvertFrom-Json).internalPort
$args=@('--host','127.0.0.1','--port',"$nmsPort",'--models-preset',('"'+$ini+'"'),'--models-max','1','--no-webui')
$p=Start-Process -FilePath (Join-Path $PSScriptRoot 'bin\llama-server.exe') -ArgumentList $args -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $PSScriptRoot 'router-out.log') -RedirectStandardError (Join-Path $PSScriptRoot 'router-error.log')
Set-Content -LiteralPath $pidFile -Value $p.Id
for($i=0;$i -lt 120;$i++){try {$r=Invoke-WebRequest -Uri "http://127.0.0.1:${nmsPort}/health" -TimeoutSec 1 -UseBasicParsing;if($r.StatusCode -eq 200){exit 0}}catch{}; Start-Sleep -Milliseconds 250};exit 1
"#;std::fs::write(server.join("launcher.ps1"),script).unwrap();let root=server.to_string_lossy().into_owned();let model_root=models.to_string_lossy().into_owned();crate::launcher(&root,"start").unwrap();
  tauri::async_runtime::block_on(async{
   let repo="ggml-org/SmolVLM2-256M-Video-Instruct-GGUF";let model="SmolVLM2-256M-Video-Instruct-Q4_K_M.gguf";let extra="mmproj-SmolVLM2-256M-Video-Instruct-Q8_0.gguf";let d=hub::hub_details(repo.into(),None).await.unwrap();let rev=d["revision"].as_str().unwrap().to_owned();
   start_package_download(repo.into(),rev.clone(),model.into(),Some(extra.into()),model_root.clone(),None,Some(root.clone()),None,None,None).await.unwrap();let mut done=false;for _ in 0..3600{let p=package_status().pop().unwrap();match p["status"].as_str().unwrap_or(""){"complete"=>{assert_eq!(p["completed"],2);assert!(p["message"].as_str().unwrap().contains("hinzugefügt"));done=true;break},"error"|"registration_pending"=>panic!("{}",p["message"]),_=>tokio::time::sleep(Duration::from_millis(100)).await}}assert!(done);
   let target=models.join(repo).join(model);let projector=models.join(repo).join(extra);assert!(target.is_file()&&projector.is_file());let s=crate::server_snapshot(root.clone()).await.unwrap();let id=s["profiles"].as_array().unwrap().iter().find(|p|p["path"].as_str().and_then(|v|dunce::canonicalize(v).ok())==dunce::canonicalize(&target).ok()).unwrap()["id"].as_str().unwrap().to_owned();let settings=profiles::get_profile_settings(root.clone(),id).unwrap();assert_eq!(settings.projector.and_then(|v|dunce::canonicalize(v).ok()),dunce::canonicalize(projector).ok());
   let pid_before=std::fs::read(server.join("config/router.pid")).unwrap();start_package_download(repo.into(),rev,model.into(),Some(extra.into()),model_root,None,Some(root),None,None,None).await.unwrap();let mut again=false;for _ in 0..3600{let p=package_status().pop().unwrap();match p["status"].as_str().unwrap_or(""){"complete"=>{again=true;break},"error"|"registration_pending"=>panic!("{}",p["message"]),_=>tokio::time::sleep(Duration::from_millis(100)).await}}assert!(again);assert_eq!(std::fs::read(server.join("config/router.pid")).unwrap(),pid_before,"existing model must not be registered twice");
  });
 }
}
