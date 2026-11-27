//! Read-only parser for llama.cpp request counters.
pub(crate) fn busy(text:&str)->Option<bool>{
 let mut processing=None;let mut deferred=None;
 for line in text.lines().map(str::trim).filter(|line|!line.starts_with('#')){
  let mut parts=line.split_whitespace();let Some(name)=parts.next() else{continue};
  let target=match name{"llamacpp:requests_processing"=>&mut processing,"llamacpp:requests_deferred"=>&mut deferred,_=>continue};
  if target.is_some(){return None}let value=parts.next()?.parse::<u64>().ok()?;if parts.next().is_some(){return None}*target=Some(value);
 }
 Some(processing? > 0 || deferred? > 0)
}
#[cfg(test)] mod tests {use super::*;#[test]fn reports_busy_only_from_both_valid_counters(){assert_eq!(busy("# help\nllamacpp:requests_processing 0\nllamacpp:requests_deferred 0\n"),Some(false));assert_eq!(busy("llamacpp:requests_processing 1\nllamacpp:requests_deferred 0\n"),Some(true));assert_eq!(busy("llamacpp:requests_processing 0\nllamacpp:requests_deferred 3\n"),Some(true));assert_eq!(busy("llamacpp:requests_processing 0\n"),None);assert_eq!(busy("llamacpp:requests_processing invalid\nllamacpp:requests_deferred 0\n"),None);}}
