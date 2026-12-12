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
 Ok(read_details(path, false)?.0)
}

pub(crate) fn template_capabilities(template: &str) -> Value {
 let mut identifiers = std::collections::HashSet::new();
 let mut renderable = String::new();
 let mut rest = template;
 while let Some(open) = rest.find('{') {
    renderable.push_str(&rest[..open]);
    rest = &rest[open + 1..];
    let end = match rest.as_bytes().first() {
        Some(b'%') => "%}", Some(b'{') => "}}", Some(b'#') => "#}", _ => continue,
    };
    let Some(close) = rest[1..].find(end).map(|pos| pos + 1) else { break; };
    if end != "#}" {
        renderable.push_str(&rest[1..close]);
        identifiers.extend(rest[1..close].split(|c: char| !c.is_ascii_alphanumeric() && c != '_'));
    }
    rest = &rest[close + end.len()..];
 }
 renderable.push_str(rest);
 let tools = identifiers.contains("tools") && identifiers.contains("tool_calls");
 let thinking_marker = ["<think>", "</think>", "<|think|>", "<|channel>thought"]
     .iter().any(|marker| renderable.contains(marker));
 let thinking = thinking_marker && (identifiers.contains("enable_thinking") || identifiers.contains("reasoning_content") ||
     (identifiers.contains("content") && identifiers.contains("split") && renderable.contains("</think>")));
 let harmony = identifiers.contains("reasoning_effort") && renderable.contains("<|channel|>") && renderable.contains("analysis");
 let vision = identifiers.contains("image") && identifiers.contains("content") &&
     ["<|image|>", "<|image_pad|>", "<start_of_image>", "<image>", "[IMG]", "<|image_"].iter().any(|marker|renderable.contains(marker));
 let audio_input = identifiers.contains("audio") && identifiers.contains("content") &&
     ["<|audio|>", "<|audio_pad|>", "<start_of_audio>", "<audio>", "<|AUDIO|>", "<|audio_"].iter().any(|marker|renderable.contains(marker));
 let mut hints = Map::new();
 if vision {hints.insert("vision".into(),json!(true));}
 if audio_input {hints.insert("audioInput".into(),json!(true));}
 if tools { hints.insert("tools".into(), json!(true)); }
 if thinking || harmony { hints.insert("reasoning".into(), json!(true)); }
 Value::Object(hints)
}

fn read_details(path: &Path, include_template: bool) -> Result<(Value, Value), String> {
 let file=File::open(path).map_err(|_|"Modelldatei nicht lesbar")?;let size=file.metadata().map_err(|_|"Modelldatei nicht lesbar")?.len();let mut r=BufReader::new(file);let mut magic=[0;4];r.read_exact(&mut magic).map_err(|_|"GGUF-Kopf unvollständig")?;if &magic!=b"GGUF"{return Err("Keine GGUF-Datei".into())}let version=u32le(&mut r)?;if !(2..=3).contains(&version){return Err("GGUF-Version nicht unterstützt".into())}let _tensors=u64le(&mut r)?;let count=u64le(&mut r)?;if count>100_000{return Err("Zu viele GGUF-Metadaten".into())}
 let mut out=Map::new();
 let mut capabilities = json!({});
 for _ in 0..count {
    if r.stream_position().map_err(|_|"GGUF-Position unbekannt")?>size{return Err("GGUF-Metadaten unvollständig".into())}
    let key=string(&mut r,4096)?;
    if !include_template && key.starts_with("tokenizer."){break}
    let ty=u32le(&mut r)?;
    let Some(v) = value(&mut r,ty)? else { continue };
    if key == "tokenizer.chat_template" {
        if let Some(template) = v.as_str() { capabilities = template_capabilities(template); }
    } else if matches!(key.as_str(),"general.name"|"general.basename"|"general.architecture"|"general.type"|"general.organization"|"general.base_model.0.organization"|"general.size_label"|"general.license"|"general.quantized_by")||key.ends_with(".context_length")||key.ends_with(".expert_count")||key.ends_with(".expert_used_count") {
        out.insert(key,v);
    }
 }
 Ok((Value::Object(out), capabilities))
}
#[tauri::command]
pub async fn model_metadata(model_file:String)->Result<Value,String>{
 tauri::async_runtime::spawn_blocking(move||{let path=Path::new(&model_file);let (gguf,template)=read_details(path,true).or_else(|_|read_metadata(path).map(|gguf|(gguf,json!({}))))?;let source=crate::hub::local_info(path);Ok(json!({"gguf":gguf,"source":source,"template":template}))}).await.map_err(|_|"Modelldaten konnten nicht gelesen werden".to_owned())?
}

#[cfg(test)] mod tests {use super::*;#[test] fn reads_gguf_metadata_without_loading_the_model(){let Some(path)=std::env::var_os("NMS_TEST_GGUF_METADATA").map(std::path::PathBuf::from) else {return};if path.is_file(){let meta=read_metadata(&path).unwrap();assert_eq!(meta["general.name"],"Qwen3.8-27B");assert_eq!(meta["general.architecture"],"qwen35");}}
#[test] #[ignore="reads metadata from the user's existing GGUF files without loading them"] fn reads_existing_models(){let files=crate::hub::scan_model_files(crate::test_paths::MODELS.as_str().into()).unwrap();for file in files{let path=file["path"].as_str().unwrap();let start=std::time::Instant::now();let meta=read_metadata(Path::new(path)).unwrap_or_else(|e|panic!("{path}: {e}"));println!("{} | {} | {:?}",meta["general.name"],meta["general.architecture"],start.elapsed());}}}

#[cfg(test)]
mod capability_tests {
    use super::*;

    #[test]
    fn distinguishes_text_tools_thinking_images_and_audio_in_templates() {
        let cases = [
            ("{{ message.content }}",json!({})),
            ("{# <think> [IMG] <audio> #}{% if enable_thinking or image or audio %}{{ message.content }}{% endif %}",json!({})),
            ("{% if tools %}{{ tools }}{{ message.tool_calls }}{% endif %}",json!({"tools":true})),
            ("{% if reasoning_effort %}<|channel|>analysis{% endif %}",json!({"reasoning":true})),
            ("{% if '</think>' in content %}{{ content.split('</think>')[-1] }}{% endif %}",json!({"reasoning":true})),
            ("{% if content.type == 'image' %}<|image_pad|>{% endif %}",json!({"vision":true})),
            ("{% if content.type == 'audio' %}<|audio_pad|>{% endif %}",json!({"audioInput":true})),
        ];
        for (text,expected) in cases { assert_eq!(template_capabilities(text),expected,"{text}"); }
    }

    #[test]
    fn reads_capabilities_after_tokenizer_metadata_without_opening_a_worker() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("nms-gguf-{}-{stamp}.gguf", std::process::id()));
        let string = |bytes: &mut Vec<u8>, value: &str| {
            bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
            bytes.extend_from_slice(value.as_bytes());
        };
        let mut bytes = b"GGUF".to_vec();
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&0u64.to_le_bytes());
        bytes.extend_from_slice(&2u64.to_le_bytes());
        string(&mut bytes, "tokenizer.ggml.tokens");
        bytes.extend_from_slice(&9u32.to_le_bytes());
        bytes.extend_from_slice(&8u32.to_le_bytes());
        bytes.extend_from_slice(&1u64.to_le_bytes());
        string(&mut bytes, "test");
        string(&mut bytes, "tokenizer.chat_template");
        bytes.extend_from_slice(&8u32.to_le_bytes());
        string(&mut bytes, "{% if tools %}{{ tools }}{% endif %}{{ message.tool_calls }}{% if enable_thinking %}<think>{% endif %}");
        std::fs::write(&path, bytes).unwrap();
        let read = read_details(&path, true);
        std::fs::remove_file(path).unwrap();
        let (_, hints) = read.unwrap();
        assert_eq!(hints, json!({"tools":true,"reasoning":true}));
        assert_eq!(template_capabilities("{# tools tool_calls enable_thinking <think> #}{{ message.content }}"), json!({}));
        assert_eq!(template_capabilities("{%}{{ message.content }}"), json!({}));
    }
}
