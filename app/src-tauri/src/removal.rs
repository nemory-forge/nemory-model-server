use crate::{profiles,OperationGuard};
use serde::{Deserialize,Serialize};
use std::{collections::HashSet,fs,path::{Path,PathBuf}};

#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct RemovalPlan {
    model_path: String,
    profiles: Vec<String>,
    files: Vec<String>,
    retained_files: Vec<String>,
    retained_folders: Vec<String>,
    missing_files: Vec<String>,
}

fn same(a:&Path,b:&Path)->bool{a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())}
fn safe_file(path:&Path,root:&Path)->Result<PathBuf,String>{
 let meta=fs::symlink_metadata(path).map_err(|_|format!("Datei nicht lesbar: {}",path.display()))?;
 if !meta.file_type().is_file()||meta.file_type().is_symlink(){return Err(format!("Keine reguläre Datei: {}",path.display()))}
 let file=dunce::canonicalize(path).map_err(|_|"Dateipfad nicht auflösbar.")?;
 if !file.starts_with(root)||same(&file,root){return Err("Datei liegt außerhalb des gewählten Modellordners.".into())}Ok(file)
}
fn is_missing_model(path:&Path,root:&Path)->Result<bool,String>{
 match fs::symlink_metadata(path) {
  Ok(_) => return Ok(false),
  Err(error) if error.kind()==std::io::ErrorKind::NotFound => {},
  Err(_) => return Err(format!("Datei nicht lesbar: {}",path.display())),
 }
 for parent in path.ancestors().skip(1) {
  match dunce::canonicalize(parent) {
   Ok(resolved) if resolved.is_dir() && resolved.starts_with(root) => return Ok(true),
   Ok(_) => return Err("Datei liegt außerhalb des gewählten Modellordners.".into()),
   Err(error) if error.kind()==std::io::ErrorKind::NotFound => {},
   Err(_) => return Err("Dateipfad nicht auflösbar.".into()),
  }
 }
 Err("Dateipfad nicht auflösbar.".into())
}
pub(crate) fn sections(text:&str)->Result<Vec<(Option<String>,String)>,String>{
 let mut result:Vec<(Option<String>,String)>=vec![(None,String::new())];
 let mut names=HashSet::new();
 for line in text.split_inclusive('\n'){
  let t=line.trim();
  if t.starts_with('['){let name=t.strip_prefix('[').and_then(|v|v.strip_suffix(']')).ok_or("Ungültige Profilkonfiguration.")?;
   if name.is_empty()||!names.insert(name.to_ascii_lowercase()){return Err("Profilkonfiguration enthält ungültige oder doppelte Profile.".into())}
   result.push((Some(name.to_owned()),String::new()));}
  result.last_mut().unwrap().1.push_str(line);
 }
 Ok(result)
}
pub(crate) fn section_model(section:&str)->Result<Option<String>,String>{
 let mut value=None;
 for line in section.lines(){let t=line.trim();if t.starts_with(['#',';','[']){continue}
  if let Some((key,v))=t.split_once('='){if key.trim().eq_ignore_ascii_case("model"){
   if value.is_some(){return Err("Ein Profil enthält mehrere Modelldateien.".into())}
   value=Some(v.trim().to_owned());
  }}
 }Ok(value)
}
fn is_strata_profile(section: &str) -> bool {
    section.lines().any(|line| line.split_once('=').is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case("# nms-strata")))
}

#[derive(Default)]
struct ProfileDependencies {
    files: Vec<PathBuf>,
    prepared: Option<PathBuf>,
}

fn profile_dependencies(section: &str, server: &Path) -> Result<ProfileDependencies, String> {
    let mut dependencies = ProfileDependencies::default();
    for (key, value) in section.lines().filter_map(|line| line.split_once('=')) {
        let value = value.trim();
        let join = |path: &str| server.join(path.trim().trim_matches('"'));
        match key.trim().to_ascii_lowercase().as_str() {
            "model" | "mmproj" | "spec-draft-model" if !value.is_empty() => {
                let path = join(value);
                if (key.trim().eq_ignore_ascii_case("spec-draft-model")
                    || key.trim().eq_ignore_ascii_case("model") && !is_strata_profile(section))
                    && let Some(parts) = path.file_name().and_then(|name| name.to_str())
                        .and_then(|name| crate::model_package_recipe::split_parts(name).ok().flatten()) {
                    dependencies.files.extend(parts.into_iter().skip(1).map(|name| path.with_file_name(name)));
                }
                dependencies.files.push(path);
            }
            "shard" | "ple" => dependencies.files.extend(value.split(',').filter(|path| !path.trim().is_empty()).map(join)),
            "# nms-strata" => {
                let config: serde_json::Value = serde_json::from_str(value).map_err(|_| "Strata-Profil ist ungültig.")?;
                let run_config = config["runConfig"].as_str().ok_or("Strata-Konfiguration fehlt.")?;
                let binding = crate::model_package_recipe::strata_binding(server, run_config)?;
                dependencies.files.extend(binding.files);
                dependencies.prepared = binding.prepared;
            }
            _ => {}
        }
    }
    Ok(dependencies)
}

fn retained_folders(mut prepared: Vec<PathBuf>, main: &Path) -> Vec<String> {
    if let Some(parent) = main.parent() {
        // This namespace can hold caches for several profiles/models. Report
        // the folder as retained without acquiring or deleting its contents.
        let cache = parent.join(".nms-prompt-cache");
        if fs::symlink_metadata(&cache).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink()) {
            prepared.push(cache);
        }
    }
    prepared.sort();
    prepared.dedup();
    prepared.into_iter().map(|path| path.to_string_lossy().into_owned()).collect()
}

fn retained_dependencies(dependencies: Vec<PathBuf>, deleting: &[PathBuf]) -> Vec<String> {
    let mut retained: Vec<_> = dependencies.into_iter().filter_map(|file| dunce::canonicalize(file).ok())
        .filter(|file| file.is_file() && !deleting.iter().any(|candidate| same(candidate, file)))
        .map(|file| file.to_string_lossy().into_owned()).collect();
    retained.sort();
    retained.dedup();
    retained
}

fn make_plan(text: &str, root: &Path, server: &Path, id: &str) -> Result<(RemovalPlan, String), String> {
    let root = dunce::canonicalize(root).map_err(|_| "Modellordner nicht erreichbar.")?;
    if !root.is_dir() {
        return Err("Modellordner ist kein Verzeichnis.".into());
    }
    let sections = sections(text)?;
    let (selected_name, selected) = sections.iter().find(|(name, _)| name.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(id)))
        .ok_or("Das Modellprofil wurde nicht gefunden.")?;
    let model = section_model(selected)?.ok_or("Das Profil enthält keine Modelldatei.")?;
    let model_path = Path::new(&model);
    let native = crate::model_package_recipe::native_strata(&model) && is_strata_profile(selected);
    if !model_path.is_absolute() || (!model.to_ascii_lowercase().ends_with(".gguf") && !native) {
        return Err("Modelldatei muss einen absoluten GGUF- oder Strata-Pfad haben.".into());
    }
    if is_missing_model(model_path, &root)? {
        let dependencies = profile_dependencies(selected, server).unwrap_or_default();
        let retained_files = retained_dependencies(dependencies.files, &[]);
        let retained_folders = retained_folders(dependencies.prepared.into_iter().collect(), model_path);
        let name = selected_name.clone().ok_or("Das Modellprofil wurde nicht gefunden.")?;
        let updated = sections.into_iter().filter(|(candidate, _)| candidate.as_ref() != Some(&name))
            .map(|(_, section)| section).collect();
        return Ok((RemovalPlan {
            model_path: model.clone(), profiles: vec![name], files: Vec::new(), retained_files, retained_folders, missing_files: vec![model],
        }, updated));
    }
    let main = safe_file(model_path, &root)?;
    let mut ids = Vec::new();
    let mut updated = String::new();
    let mut uses_llama = false;
    let mut retained = Vec::new();
    let mut prepared = Vec::new();
    let mut other_profiles = Vec::new();
    for (name, section) in &sections {
        let associated = if let Some(path) = section_model(section)? {
            match dunce::canonicalize(server.join(path.trim_matches('"'))) {
                Ok(resolved) => same(&resolved, &main),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(_) => return Err(format!("Ein Profil verweist auf eine nicht lesbare Modelldatei: {path}. Bitte zuerst prüfen.")),
            }
        } else {
            false
        };
        if associated {
            ids.push(name.clone().ok_or("Modelldatei außerhalb eines Profils ist nicht unterstützt.")?);
            uses_llama |= !is_strata_profile(section);
            // Even when the selected profile has a broken run configuration,
            // delete only its identifiable main file and refuse unrelated files.
            let dependencies = profile_dependencies(section, server).unwrap_or_default();
            retained.extend(dependencies.files);
            prepared.extend(dependencies.prepared);
        } else {
            other_profiles.push((name, section));
            updated.push_str(section);
        }
    }
    if ids.is_empty() {
        return Err("Keine zugehörigen Profile gefunden.".into());
    }
    let mut files = vec![main.clone()];
    let mut missing_files = Vec::new();
    let filename = main.file_name().and_then(|value| value.to_str()).ok_or("Ungültiger Dateiname.")?;
    if uses_llama && let Some(parts) = crate::model_package_recipe::split_parts(filename)? {
        let source = crate::hub::local_info(&main);
        for name in parts.into_iter().skip(1) {
            let part = main.with_file_name(name);
            if is_missing_model(&part, &root)? {
                missing_files.push(part.to_string_lossy().into_owned());
                continue;
            }
            let part = safe_file(&part, &root)?;
            if let Some((first, next)) = source.as_ref().zip(crate::hub::local_info(&part))
                && (first["repo"] != next["repo"] || first["revision"] != next["revision"]) {
                return Err("Ein Modellteil hat eine andere Herkunft. Die Dateien bleiben erhalten.".into());
            }
            files.push(part);
        }
    }
    for (name, section) in other_profiles {
        let name = name.as_deref().unwrap_or("(global)");
        for dependency in profile_dependencies(section, server).map_err(|error| format!("{name}: {error}"))?.files {
            if let Ok(reference) = dunce::canonicalize(dependency)
                && files.iter().any(|file| same(file, &reference)) {
                return Err(format!("Eine zu löschende Datei wird noch von Profil {name} verwendet."));
            }
        }
    }
    let mut ancillary = Vec::new();
    for file in &files {
        let name = file.file_name().and_then(|value| value.to_str()).ok_or("Ungültiger Dateiname.")?;
        for suffix in [".nms-info.json", ".nms-auto.json"] {
            let sidecar = file.with_file_name(format!("{name}{suffix}"));
            if sidecar.exists() {
                ancillary.push(safe_file(&sidecar, &root)?);
            }
        }
    }
    files.extend(ancillary);
    let retained_files = retained_dependencies(retained, &files);
    let retained_folders = retained_folders(prepared, &main);
    Ok((RemovalPlan {
        model_path: main.to_string_lossy().into_owned(), profiles: ids,
        files: files.iter().map(|file| file.to_string_lossy().into_owned()).collect(),
        retained_files, retained_folders, missing_files,
    }, updated))
}
#[tauri::command]
pub fn prepare_model_removal(server_root:String,model_root:String,id:String)->Result<RemovalPlan,String>{
 let text=fs::read_to_string(Path::new(&server_root).join("config/models.ini")).map_err(|_|"Profilkonfiguration nicht lesbar.")?;
 Ok(make_plan(&text,Path::new(&model_root),Path::new(&server_root),&id)?.0)
}
#[tauri::command]
pub async fn remove_model(server_root:String,model_root:String,id:String,expected:RemovalPlan)->Result<String,String>{
 let _guard=OperationGuard::acquire()?;
 if crate::tray::active_download(){return Err("Bitte den laufenden Download zuerst abschließen oder pausieren.".into())}
 let config=Path::new(&server_root).join("config/models.ini");let old=fs::read(&config).map_err(|_|"Profilkonfiguration nicht lesbar.")?;
 let text=std::str::from_utf8(&old).map_err(|_|"Profilkonfiguration ist nicht UTF-8.")?;let (actual,updated)=make_plan(text,Path::new(&model_root),Path::new(&server_root),&id)?;
 if actual!=expected{return Err("Modell oder Profilzuordnung hat sich geändert. Bitte den Löschvorgang erneut öffnen.".into())}
 if actual.files.is_empty() {
  let ownership=crate::ownership::check(server_root.clone()).await?;
  if let Some(conflict)=ownership.conflict{return Err(conflict)}
  if !ownership.router {
   if make_plan(text,Path::new(&model_root),Path::new(&server_root),&id)?.0!=expected{return Err("Modell oder Profilzuordnung hat sich geändert. Bitte den Löschvorgang erneut öffnen.".into())}
   crate::bulk_planner::commit_config(&config,&old,updated.as_bytes())?;
   return Ok("Verwaistes Modellprofil entfernt.".into());
  }
 }
 let result=profiles::apply_local_profile_change(&server_root,&old,&updated,&actual.profiles,&actual.files,Some(&model_root)).await?;
 if !result.retained.is_empty(){
     return Err(format!("Profile entfernt, aber diese zwischengespeicherten Dateien konnten nicht gelöscht werden: {}",result.retained.join(", ")));
 }
 if actual.files.is_empty() { return Ok("Verwaistes Modellprofil entfernt.".into()); }
 Ok(format!("Modell und {} zugehörige Profile entfernt. Zusatzdateien bleiben erhalten.",actual.profiles.len()))
}

#[cfg(test)] mod tests{
 use super::*;
 use std::time::{SystemTime,UNIX_EPOCH};
 #[test]
 fn missing_model_removes_only_the_selected_profile() {
  let dir=std::env::temp_dir().join(format!("nms-orphan-{}",getrandom::u64().unwrap()));
  fs::create_dir(&dir).unwrap();
  let missing=dir.join("old/removed.gguf");
  let keep=dir.join("keep.gguf");
  fs::write(&keep,b"retained").unwrap();
  let ini=format!("version = 1\n[old]\nmodel = {}\n[second]\nmodel = {}\n[keep]\nmodel = {}\n",
    missing.display(),missing.display(),keep.display());
  let (plan,updated)=make_plan(&ini,&dir,&dir,"old").unwrap();
  assert_eq!(plan.profiles,["old"]);
  assert!(plan.files.is_empty());
  assert!(!updated.contains("[old]"));
  assert!(updated.contains("[second]"));
  assert!(updated.contains("[keep]"));
  assert_ne!(make_plan(&ini,&dir,&dir,"keep").unwrap().0.files,plan.files);
  assert_eq!(fs::read(&keep).unwrap(),b"retained");
  assert!(make_plan(&ini.replace(&missing.display().to_string(),&dir.with_extension("gguf").display().to_string()),&dir,&dir,"old").is_err());
  fs::remove_file(keep).unwrap();
  fs::remove_dir(dir).unwrap();
 }
 #[test] fn plan_includes_all_profiles_and_shards_but_not_other_models_or_projectors(){
  let base=Path::new(env!("CARGO_MANIFEST_DIR")).join("target");let dir=base.join(format!("removal-plan-{}",SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();
  let part1=dir.join("model-00001-of-00002.gguf");let part2=dir.join("model-00002-of-00002.gguf");let other=dir.join("other.gguf");let vision=dir.join("mmproj.gguf");let side=dir.join("model-00001-of-00002.gguf.nms-info.json");
  for f in [&part1,&part2,&other,&vision,&side]{fs::write(f,b"test").unwrap()}
  let ini=format!("version=1\n[a-8k]\nmodel = {}\nmmproj = {}\n[b-16k]\nmodel = {}\n[c]\nmodel = {}\n",part1.display(),vision.display(),part1.display(),other.display());
  let (plan,updated)=make_plan(&ini,&dir,&dir,"a-8k").unwrap();assert_eq!(plan.profiles,vec!["a-8k","b-16k"]);assert_eq!(plan.files.len(),3);assert!(!plan.files.iter().any(|p|p.ends_with("other.gguf")||p.ends_with("mmproj.gguf")));assert!(!updated.contains("[a-8k]"));assert!(!updated.contains("[b-16k]"));assert!(updated.contains("[c]"));
  let shared=ini.replace("[c]\n",&format!("[c]\nmmproj = {}\n",part2.display()));assert!(make_plan(&shared,&dir,&dir,"a-8k").is_err());
  assert!(make_plan(&ini,&dir.join("not-found"),&dir,"a-8k").is_err());assert!(make_plan(&ini,&dir,&dir,"unknown").is_err());
  for f in [&part1,&part2,&other,&vision,&side]{fs::remove_file(f).unwrap()}fs::remove_dir(dir).unwrap();
 }
 #[test]
 fn makes_incomplete_and_strata_only_removals_reviewable_without_deleting_shared_assets() {
    let root = std::env::temp_dir().join(format!("nms-removal-assets-{}", getrandom::u64().unwrap()));
    let models = root.join("models");
    let profiles = root.join("strata/profiles");
    let prepared = root.join("strata/prepared/model-test");
    let cache = models.join(".nms-prompt-cache");
    for path in [&models, &profiles, &prepared, &cache] { fs::create_dir_all(path).unwrap(); }
    let model = models.join("model-00001-of-00002.gguf");
    let table = models.join("ngram.gguf");
    let config = profiles.join("test.json");
    fs::write(&model, b"model").unwrap();
    fs::write(&table, b"dependency").unwrap();
    fs::write(&config, serde_json::to_vec(&serde_json::json!({"nmsBinding": {
        "files": [{"path": model}, {"path": table}], "preparedRoot": prepared,
    }})).unwrap()).unwrap();
    let ordinary = format!("[ordinary]\nmodel = {}\n", model.display());
    let plan = make_plan(&ordinary, &models, &root, "ordinary").unwrap().0;
    assert_eq!(plan.files.len(), 1);
    assert!(plan.missing_files[0].ends_with("model-00002-of-00002.gguf"));
    let strata = format!("[strata]\nmodel = {}\n# nms-strata = {}\n", model.display(), serde_json::json!({"runConfig": config}));
    let plan = make_plan(&strata, &models, &root, "strata").unwrap().0;
    assert_eq!(plan.files.len(), 1);
    assert!(plan.missing_files.is_empty());
    assert!(plan.retained_files[0].ends_with("ngram.gguf"));
    assert_eq!(plan.retained_folders.len(), 2);
    let referenced = format!("{strata}\n[other]\nmodel = {}\n", table.display());
    assert!(make_plan(&referenced, &models, &root, "other").unwrap_err().contains("strata"));
    for path in [&model, &table, &config] { fs::remove_file(path).unwrap(); }
    for path in [profiles, prepared, root.join("strata/prepared"), root.join("strata"), cache, models, root] {
        fs::remove_dir(path).unwrap();
    }
 }
 #[test] #[ignore="reads the existing Windows Qwen configuration without changing it"]
 fn live_preview_identifies_shared_qwen_profiles_without_deleting(){
  let plan=prepare_model_removal(crate::test_paths::SERVER.as_str().into(),crate::test_paths::MODELS.as_str().into(),"qwen3.8-27b-8k".into()).unwrap();
  assert!(plan.profiles.iter().any(|p|p=="qwen3.8-27b-8k"));assert!(plan.profiles.iter().any(|p|p=="qwen3.8-27b-16k"));assert!(Path::new(&plan.model_path).is_file());
 }
 #[test]
 #[ignore = "requires a dedicated local gateway with two workers and generated model fixtures"]
 fn managed_desktop_edit_and_remove_keep_the_other_model_loaded() {
    let root=PathBuf::from(std::env::var_os("NMS_TEST_PROFILE_ROOT").expect("isolated NMS root"));
    let root=dunce::canonicalize(root).unwrap();
    assert!(root.file_name().unwrap().to_string_lossy().starts_with("acceptance-live-profile-"));
    assert_eq!(fs::read_to_string(root.join("test-fixture")).unwrap(),"isolated profiles");
    let root=root.to_string_lossy().into_owned();
    let models=Path::new(&root).join("models").to_string_lossy().into_owned();
    tauri::async_runtime::block_on(async {
        let network=crate::network_control::read(&root).unwrap().unwrap();
        let client=crate::client().unwrap();
        let address=format!("http://127.0.0.1:{}",network.http_port);
        let catalog_url=format!("{address}/v1/models");
        let catalog=|| crate::get_json(&client,&catalog_url,&None);
        let state=|data:&serde_json::Value,id:&str| data["data"].as_array().unwrap().iter()
            .find(|m| m["id"]==id).map(|m| m["status"]["value"].clone());
        let prior=catalog().await.unwrap();
        assert_eq!(state(&prior,"target"),Some(serde_json::json!("loaded")));
        assert_eq!(state(&prior,"keep"),Some(serde_json::json!("loaded")));

        let original=profiles::get_profile_settings(root.clone(),"target".into()).unwrap();
        let mut settings=serde_json::to_value(&original).unwrap();
        settings["context"]=serde_json::json!(2048);
        profiles::set_profile_settings(root.clone(),"target".into(),models.clone(),original,
            serde_json::from_value(settings).unwrap()).await.unwrap();
        let after=catalog().await.unwrap();
        assert_eq!(state(&after,"target"),Some(serde_json::json!("unloaded")));
        assert_eq!(state(&after,"keep"),Some(serde_json::json!("loaded")));
        let result=crate::get_json(&client,&format!("{address}/props?model=target"),&None).await.unwrap();
        assert_eq!(result["default_generation_settings"]["n_ctx"],2048);

        let plan=prepare_model_removal(root.clone(),models.clone(),"target".into()).unwrap();
        assert_eq!(plan.profiles,["target","target-alias"]);
        remove_model(root,models.clone(),"target".into(),plan).await.unwrap();
        let after=catalog().await.unwrap();
        assert_eq!(state(&after,"keep"),Some(serde_json::json!("loaded")));
        assert_eq!(state(&after,"target"),None);
        assert_eq!(state(&after,"target-alias"),None);
        assert!(!Path::new(&models).join("target.gguf").exists());
        assert!(Path::new(&models).join("keep.gguf").is_file());
    });
 }
}
