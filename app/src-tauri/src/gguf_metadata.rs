use serde_json::{json, Map, Value};
use std::{fs::File, io::{BufReader, Read, Seek}, path::Path};

fn u32le(r:&mut impl Read)->Result<u32,String>{let mut b=[0;4];r.read_exact(&mut b).map_err(|_|"GGUF-Metadaten unvollständig")?;Ok(u32::from_le_bytes(b))}
fn u64le(r:&mut impl Read)->Result<u64,String>{let mut b=[0;8];r.read_exact(&mut b).map_err(|_|"GGUF-Metadaten unvollständig")?;Ok(u64::from_le_bytes(b))}
fn string(r:&mut impl Read,max:u64)->Result<String,String>{let n=u64le(r)?;if n>max{return Err("GGUF-Text zu lang".into())}let mut b=vec![0;n as usize];r.read_exact(&mut b).map_err(|_|"GGUF-Text unvollständig")?;String::from_utf8(b).map_err(|_|"GGUF-Text ungültig".into())}
fn skip(r:&mut BufReader<File>,n:u64)->Result<(),String>{if n>256*1024*1024{return Err("GGUF-Metadaten zu groß".into())}r.seek_relative(n as i64).map_err(|_|"GGUF-Daten unvollständig".into())}
fn value(r:&mut BufReader<File>,kind:u32)->Result<Option<Value>,String>{
 match kind {
  8=>Ok(Some(Value::String(string(r,1024*1024)?))),
  4=>Ok(Some(json!(u32le(r)?))),10=>Ok(Some(json!(u64le(r)?))),
  0|1|7=>{skip(r,1)?;Ok(None)},2|3=>{skip(r,2)?;Ok(None)},5|6=>{skip(r,4)?;Ok(None)},11|12=>{skip(r,8)?;Ok(None)},
  9=>{let inner=u32le(r)?;let count=u64le(r)?;if count>1_000_000{return Err("GGUF-Array zu groß".into())}if inner==8 {for _ in 0..count{let len=u64le(r)?;skip(r,len)?}}else{let width=match inner{0|1|7=>1,2|3=>2,4|5|6=>4,10|11|12=>8,_=>return Err("Unbekannter GGUF-Arraytyp".into())};skip(r,count.checked_mul(width).ok_or("GGUF-Array zu groß")?)?}Ok(None)},
  _=>Err("Unbekannter GGUF-Typ".into())
 }
}
pub(crate) fn read_metadata(path:&Path)->Result<Value,String>{
 let file=File::open(path).map_err(|_|"Modelldatei nicht lesbar")?;let size=file.metadata().map_err(|_|"Modelldatei nicht lesbar")?.len();let mut r=BufReader::new(file);let mut magic=[0;4];r.read_exact(&mut magic).map_err(|_|"GGUF-Kopf unvollständig")?;if &magic!=b"GGUF"{return Err("Keine GGUF-Datei".into())}let version=u32le(&mut r)?;if !(2..=3).contains(&version){return Err("GGUF-Version nicht unterstützt".into())}let _tensors=u64le(&mut r)?;let count=u64le(&mut r)?;if count>100_000{return Err("Zu viele GGUF-Metadaten".into())}
 let mut out=Map::new();for _ in 0..count {if r.stream_position().map_err(|_|"GGUF-Position unbekannt")?>size{return Err("GGUF-Metadaten unvollständig".into())}let key=string(&mut r,4096)?;if key.starts_with("tokenizer."){break}let ty=u32le(&mut r)?;let v=value(&mut r,ty)?;if let Some(v)=v {if matches!(key.as_str(),"general.name"|"general.basename"|"general.architecture"|"general.type"|"general.organization"|"general.base_model.0.organization"|"general.size_label"|"general.license"|"general.quantized_by")||key.ends_with(".context_length")||key.ends_with(".expert_count")||key.ends_with(".expert_used_count"){out.insert(key,v);}}}
 Ok(Value::Object(out))
}
#[tauri::command]
pub async fn model_metadata(model_file:String)->Result<Value,String>{
 tauri::async_runtime::spawn_blocking(move||{let path=Path::new(&model_file);let gguf=read_metadata(path)?;let source=crate::hub::local_info(path);Ok(json!({"gguf":gguf,"source":source}))}).await.map_err(|_|"Modelldaten konnten nicht gelesen werden".to_owned())?
}

#[cfg(test)] mod tests {use super::*;#[test] fn reads_gguf_metadata_without_loading_the_model(){let path=Path::new(r"D:\AI\Models\Qwen3.8-27B-GGUF\Qwen3.8-27B-UD-IQ3_S.gguf");if path.is_file(){let meta=read_metadata(path).unwrap();assert_eq!(meta["general.name"],"Qwen3.8-27B");assert_eq!(meta["general.architecture"],"qwen35");}}
#[test] #[ignore="reads metadata from the user's existing GGUF files without loading them"] fn reads_existing_models(){let files=crate::hub::scan_model_files(r"D:\AI\Models".into()).unwrap();for file in files{let path=file["path"].as_str().unwrap();let start=std::time::Instant::now();let meta=read_metadata(Path::new(path)).unwrap_or_else(|e|panic!("{path}: {e}"));println!("{} | {} | {:?}",meta["general.name"],meta["general.architecture"],start.elapsed());}}}
