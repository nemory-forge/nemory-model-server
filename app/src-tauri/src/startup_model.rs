use serde_json::{json, Value};
use std::{fs, path::Path};

fn inspect(text: &str) -> Result<(Vec<String>, Option<String>), String> {
    let mut ids=Vec::new(); let mut selected=None; let mut current=None;
    for line in text.lines() {
        let l=line.trim();
        if l.starts_with('[') && l.ends_with(']') {
            let id=&l[1..l.len()-1];
            if id.is_empty() || ids.iter().any(|x| x==id) {return Err("Ungültige oder doppelte Profil-ID.".into())}
            ids.push(id.to_owned()); current=Some(id.to_owned());
        } else if let Some((name,value))=l.split_once('=') {
            if name.trim()=="load-on-startup" && value.trim().eq_ignore_ascii_case("true") {
                let id=current.clone().ok_or("Startprofil außerhalb eines Profils.")?;
                if selected.replace(id).is_some() {return Err("Mehrere Startprofile konfiguriert; bitte Konfiguration prüfen.".into())}
            }
        }
    }
    Ok((ids,selected))
}
fn change(text:&str, selected:Option<&str>)->Result<String,String>{
    let (ids,_)=inspect(text)?;
    if selected.is_some_and(|id|!ids.iter().any(|v|v==id)){return Err("Gewähltes Profil existiert nicht.".into())}
    let nl=if text.contains("\r\n"){"\r\n"}else{"\n"};
    let mut out=String::new();let mut current:Option<&str>=None;let mut had=false;
    for line in text.lines(){
        let l=line.trim();
        if l.starts_with('[')&&l.ends_with(']'){
            if let Some(id)=current {if !had && Some(id)==selected {out.push_str(&format!("load-on-startup = true{nl}"));}}
            current=Some(&l[1..l.len()-1]);had=false;
        }
        if current.is_some() && l.split_once('=').is_some_and(|(k,_)|k.trim()=="load-on-startup") {
            if had{return Err("Doppelte Startoption im Profil.".into())} had=true;
            out.push_str(&format!("load-on-startup = {}{nl}",if current==selected {"true"}else{"false"}));
        }else {out.push_str(line);out.push_str(nl)}
    }
    if let Some(id)=current {if !had && Some(id)==selected {out.push_str(&format!("load-on-startup = true{nl}"));}}
    Ok(out)
}
#[tauri::command]
pub fn get_startup_model(server_root:String)->Result<Value,String>{
    let text=fs::read_to_string(Path::new(&server_root).join("config/models.ini")).map_err(|_|"Modellprofile konnten nicht gelesen werden.")?;
    let (ids,selected)=inspect(&text)?;Ok(json!({"profiles":ids,"selected":selected}))
}
#[tauri::command]
pub fn set_startup_model(server_root:String, profile:Option<String>)->Result<Value,String>{
    let _guard=super::OperationGuard::acquire()?;
    let path=Path::new(&server_root).join("config/models.ini");
    let old=fs::read_to_string(&path).map_err(|_|"Modellprofile konnten nicht gelesen werden.")?;
    let new=change(&old,profile.as_deref())?;
    if fs::read_to_string(&path).map_err(|e|e.to_string())?!=old{return Err("Profilkonfiguration wurde zwischenzeitlich geändert. Bitte erneut versuchen.".into())}
    fs::write(&path,new).map_err(|e|format!("Startprofil konnte nicht gespeichert werden: {e}"))?;
    get_startup_model(server_root)
}
#[cfg(test)] mod tests {use super::*; #[test] fn selection_preserves_profiles(){let t="version = 1\r\n\r\n[a]\r\nmodel = a.gguf\r\nload-on-startup = true\r\n[b]\r\nmodel = b.gguf\r\n";let b=change(t,Some("b")).unwrap();assert_eq!(inspect(&b).unwrap().1.as_deref(),Some("b"));assert!(b.contains("model = a.gguf\r\n"));let off=change(&b,None).unwrap();assert_eq!(inspect(&off).unwrap().1,None);assert!(change(t,Some("missing")).is_err());}}
