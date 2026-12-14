use serde_json::{json, Map, Value};
use std::{collections::BTreeMap, fs::File, io::{BufReader, Read, Seek}, path::Path};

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

const PLE_TENSOR: &str = "per_layer_token_embd.weight";
const PLE_WIDTH: &str = "qwen4exp.embedding_length_per_layer_input";
const PLE_OFFSETS: &str = "qwen4exp.ple.head_offsets";
const PLE_VOCAB: &str = "qwen4exp.ple.head_vocab_sizes";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Qwen4Ple {
    geometry: BTreeMap<String, Vec<u64>>,
    pub(crate) has_table: bool,
    pub(crate) standalone_table: bool,
}

impl Qwen4Ple {
    pub(crate) fn accepts(&self, table: &Self) -> bool {
        !self.has_table && table.standalone_table && self.geometry == table.geometry
    }
}

fn ple_numbers(reader: &mut BufReader<File>, kind: u32) -> Result<Vec<u64>, String> {
    let (kind, count) = if kind == 9 { (u32le(reader)?, u64le(reader)?) } else { (kind, 1) };
    if count > 256 {
        return Err("GGUF-PLE-Metadaten sind zu groß.".into());
    }
    (0..count).map(|_| match kind {
        4 | 5 => u32le(reader).map(u64::from),
        10 | 11 => u64le(reader),
        _ => Err("GGUF-PLE-Metadaten haben einen ungültigen Typ.".into()),
    }).collect()
}

/// Read Qwen4 PLE metadata and the bounded GGUF tensor directory. Weight data
/// stays on disk. A matching layout is not an engine compatibility claim.
pub(crate) fn qwen4_ple(path: &Path) -> Result<Option<Qwen4Ple>, String> {
    if read_metadata(path)?["general.architecture"] != "qwen4exp" {
        return Ok(None);
    }
    let (mut reader, size, tensors, fields) = open_header(path)?;
    if tensors > 100_000 {
        return Err("Zu viele GGUF-Tensoren.".into());
    }
    let mut geometry = BTreeMap::new();
    let mut alignment = 32u64;
    for _ in 0..fields {
        let key = string(&mut reader, 4096)?;
        let kind = u32le(&mut reader)?;
        if matches!(key.as_str(), PLE_WIDTH | PLE_OFFSETS | PLE_VOCAB |
            "qwen4exp.block_count" | "qwen4exp.embedding_length" |
            "qwen4exp.ple.ngram_size" | "qwen4exp.ple.heads_per_ngram" |
            "qwen4exp.ple.layers" | "qwen4exp.ple.layer_multipliers" |
            "qwen4exp.ple.eos_token_id" | "qwen4exp.ple.image_token_id" |
            "qwen4exp.ple.conv_kernel") {
            let numbers = ple_numbers(&mut reader, kind)?;
            if geometry.insert(key, numbers).is_some() {
                return Err("GGUF-PLE-Metadaten sind mehrfach definiert.".into());
            }
        } else if key == "general.alignment" {
            alignment = value(&mut reader, kind)?.and_then(|v| v.as_u64())
                .filter(|n| n.is_power_of_two() && *n <= 4096)
                .ok_or("Ungültiges GGUF-Alignment.")?;
        } else {
            value(&mut reader, kind)?;
        }
    }
    let Some(width) = geometry.get(PLE_WIDTH).and_then(|values| values.first()).copied().filter(|n| *n > 0) else {
        return Ok(None);
    };
    let rows = geometry.get(PLE_OFFSETS).zip(geometry.get(PLE_VOCAB))
        .filter(|(offsets, vocab)| !offsets.is_empty() && offsets.len() == vocab.len())
        .and_then(|(offsets, vocab)| offsets.iter().zip(vocab).map(|(offset, count)| offset.checked_add(*count))
            .collect::<Option<Vec<_>>>())
        .and_then(|ends| ends.into_iter().max())
        .filter(|n| *n > 0)
        .ok_or("GGUF-PLE-Geometrie ist unvollständig.")?;
    let mut table = None;
    for _ in 0..tensors {
        let name = string(&mut reader, 4096)?;
        let dimensions = u32le(&mut reader)?;
        if !(1..=4).contains(&dimensions) {
            return Err("Ungültige GGUF-Tensordimension.".into());
        }
        let shape = (0..dimensions).map(|_| u64le(&mut reader)).collect::<Result<Vec<_>, _>>()?;
        let kind = u32le(&mut reader)?;
        let offset = u64le(&mut reader)?;
        if name == PLE_TENSOR && table.replace((shape, kind, offset)).is_some() {
            return Err("Die GGUF-Datei enthält mehrere PLE-Tabellen.".into());
        }
    }
    let mut standalone_table = false;
    if let Some((shape, kind, offset)) = &table
        && tensors == 1
    {
        let [columns, padded_rows] = shape.as_slice() else {
            return Err("Die PLE-Tabelle hat ungültige Dimensionen.".into());
        };
        // GGUF GGML types used by the supported PLE formats: F32, F16,
        // Q4_0, Q4_1, Q5_0, Q5_1, Q8_0, IQ4_NL and BF16.
        let (block, bytes) = match kind {
            0 => (1, 4), 1 | 30 => (1, 2), 2 | 20 => (32, 18), 3 => (32, 20),
            6 => (32, 22), 7 => (32, 24), 8 => (32, 34),
            _ => return Err("Das Datenformat der PLE-Tabelle wird nicht erkannt.".into()),
        };
        let position = reader.stream_position().map_err(|_| "GGUF-Position unbekannt.")?;
        let end = position.checked_next_multiple_of(alignment).and_then(|start| start.checked_add(*offset))
            .and_then(|start| columns.checked_div(block)?.checked_mul(*padded_rows)?.checked_mul(bytes)?.checked_add(start));
        if *columns != width || *padded_rows < rows || !columns.is_multiple_of(block)
            || !end.is_some_and(|end| end <= size)
        {
            return Err("Die PLE-Tabelle ist unvollständig oder hat eine unpassende Geometrie.".into());
        }
        standalone_table = true;
    }
    Ok(Some(Qwen4Ple { geometry, has_table: table.is_some(), standalone_table }))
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

fn open_header(path: &Path) -> Result<(BufReader<File>, u64, u64, u64), String> {
 let file=File::open(path).map_err(|_|"Modelldatei nicht lesbar")?;let size=file.metadata().map_err(|_|"Modelldatei nicht lesbar")?.len();let mut r=BufReader::new(file);let mut magic=[0;4];r.read_exact(&mut magic).map_err(|_|"GGUF-Kopf unvollständig")?;if &magic!=b"GGUF"{return Err("Keine GGUF-Datei".into())}let version=u32le(&mut r)?;if !(2..=3).contains(&version){return Err("GGUF-Version nicht unterstützt".into())}let tensors=u64le(&mut r)?;let count=u64le(&mut r)?;if count>100_000{return Err("Zu viele GGUF-Metadaten".into())}
 Ok((r,size,tensors,count))
}

fn read_details(path: &Path, include_template: bool) -> Result<(Value, Value), String> {
 let (mut r,size,_,count)=open_header(path)?;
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
