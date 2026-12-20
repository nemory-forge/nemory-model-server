use crate::{gguf_metadata, hub, model_package_recipe, profiles};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

#[derive(Default, Serialize)]
pub(crate) struct Plan {
    pub(crate) required: bool,
    pub(crate) tables: Vec<String>,
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn table_group(path: &str) -> String {
    let name = file_name(path)
        .to_ascii_lowercase()
        .replace("n-gram", "ngram");
    let parts: Vec<_> = name.split(['-', '_', '.']).collect();
    match parts
        .iter()
        .position(|part| matches!(*part, "ple" | "engram" | "ngram"))
    {
        Some(0) => parts[1..]
            .iter()
            .copied()
            .take_while(|part| {
                !matches!(*part, "bf16" | "f16" | "f32" | "gguf" | "gguf_file")
                    && !part
                        .strip_prefix("iq")
                        .or_else(|| part.strip_prefix('q'))
                        .is_some_and(|bits| bits.as_bytes().first().is_some_and(u8::is_ascii_digit))
            })
            .collect::<Vec<_>>()
            .join("-"),
        Some(position) => parts[..position].join("-"),
        None => String::new(),
    }
}

fn table_scope(path: &str) -> &str {
    let dir = parent(path);
    if matches!(
        file_name(dir).to_ascii_lowercase().as_str(),
        "ple" | "engram" | "ngram" | "n-gram"
    ) {
        parent(dir)
    } else {
        dir
    }
}

fn verified_size(entry: &Value) -> Option<u64> {
    entry
        .pointer("/lfs/oid")
        .and_then(Value::as_str)
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))?;
    entry["size"].as_u64().filter(|size| *size > 0)
}

async fn header(
    client: &reqwest::Client,
    repo: &str,
    revision: &str,
    file: &str,
    size: u64,
) -> Result<Option<gguf_metadata::Qwen4Ple>, String> {
    hub::safe_path(file)?;
    let url = hub::url(repo, "download", Some(revision), Some(file))?;
    // The full main header can include a tokenizer. The tiny table headers
    // usually fit in the first request. Never read tensor data beyond the limit.
    for limit in [64 * 1024, 16 * 1024 * 1024] {
        let length = size.min(limit);
        let end = length - 1;
        let mut response = client
            .get(url.clone())
            .timeout(Duration::from_secs(30))
            .header(reqwest::header::RANGE, format!("bytes=0-{end}"))
            .header(reqwest::header::ACCEPT_ENCODING, "identity")
            .send()
            .await
            .map_err(|_| "GGUF-Kopf konnte nicht abgerufen werden.")?;
        let range = format!("bytes 0-{end}/{size}");
        if response.status() != reqwest::StatusCode::PARTIAL_CONTENT
            || response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                != Some(range.as_str())
        {
            return Err("Hugging Face hat keinen passenden GGUF-Dateiausschnitt geliefert.".into());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "GGUF-Kopf konnte nicht gelesen werden.")?
        {
            if chunk.len() > (length as usize).saturating_sub(bytes.len()) {
                return Err("GGUF-Dateiausschnitt ist größer als angefordert.".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        if bytes.len() as u64 != length {
            return Err("GGUF-Dateiausschnitt ist unvollständig.".into());
        }
        match gguf_metadata::qwen4_ple_prefix(&bytes, size) {
            Ok(layout) => return Ok(layout),
            Err(error) if length == size || limit > 64 * 1024 => return Err(error),
            Err(_) => {}
        }
    }
    Err("GGUF-Kopf konnte nicht geprüft werden.".into())
}

pub(crate) async fn resolve(
    client: &reqwest::Client,
    repo: &str,
    revision: &str,
    entries: &[Value],
    main: &str,
) -> Result<Plan, String> {
    hub::safe_path(main)?;
    if model_package_recipe::native_strata(main)
        || profiles::auxiliary_gguf_file(main)
        || model_package_recipe::external_ple_recipe(repo, revision, main).is_some()
        || repo.eq_ignore_ascii_case(&model_package_recipe::RECIPE.repo)
            && model_package_recipe::model(main).is_some()
    {
        return Ok(Plan::default());
    }
    let scope = parent(main);
    let file_entries = entries
        .iter()
        .filter(|entry| entry["type"] == "file")
        .filter_map(|entry| Some((entry["path"].as_str()?, entry)));
    let candidates: Vec<_> = file_entries
        .clone()
        .filter(|(path, _)| {
            profiles::external_weight_file(path)
                && (table_scope(path) == scope || table_scope(path).is_empty())
                && (path.to_ascii_lowercase().ends_with(".gguf")
                    || profiles::external_gguf_file(path))
        })
        .collect();
    let named_external = profiles::requires_external_weights(main);
    if candidates.is_empty() && !named_external {
        return Ok(Plan::default());
    }
    let parts = model_package_recipe::split_parts(file_name(main))?;
    if let Some(parts) = &parts {
        let has_siblings = file_entries.clone().any(|(path, _)| {
            parent(path) == scope && parts[1..].iter().any(|name| name == file_name(path))
        });
        if parts.len() != 2 || has_siblings {
            return Ok(Plan::default());
        }
    }
    let size = file_entries
        .clone()
        .find(|(path, _)| *path == main)
        .and_then(|(_, entry)| verified_size(entry))
        .ok_or("Hauptdatei hat keine gültige Prüfsumme.")?;
    let Some(layout) = header(client, repo, revision, main, size).await? else {
        return Ok(Plan {
            required: named_external,
            ..Plan::default()
        });
    };
    if layout.has_table {
        return Ok(Plan::default());
    }

    let normalized = file_name(main)
        .to_ascii_lowercase()
        .replace(['_', '.'], "-");
    let mut groups = std::collections::BTreeMap::<(bool, usize, String), Vec<(&str, u64)>>::new();
    for (path, entry) in candidates {
        let group = table_group(path);
        let named = !group.is_empty()
            && normalized
                .strip_prefix(&group)
                .is_some_and(|tail| tail.starts_with('-'));
        if (table_scope(path) != scope && !named) || (!group.is_empty() && !named) {
            continue;
        }
        if let Some(size) = verified_size(entry) {
            groups
                .entry((table_scope(path) == scope, group.len(), group))
                .or_default()
                .push((path, size));
        }
    }
    let mut groups = groups.into_iter().rev();
    let Some(((local, specificity, _), candidates)) = groups.next() else {
        return Ok(Plan {
            required: true,
            tables: Vec::new(),
        });
    };
    if candidates.len() > 8
        || specificity == 0 && candidates.len() > 1
        || groups
            .next()
            .is_some_and(|((next_local, next_specificity, _), _)| {
                (local, specificity) == (next_local, next_specificity)
            })
    {
        return Err("Mehrere n-Gram-Dateigruppen passen. Prüfe die Modellkarte und importiere die Dateien manuell.".into());
    }
    let mut tables = Vec::new();
    let mut last_error = None;
    for (path, size) in candidates {
        match header(client, repo, revision, path, size).await {
            Ok(Some(table)) => {
                let matches = if parts.is_some() {
                    layout.accepts_second_part(&table)
                } else {
                    layout.accepts(&table)
                };
                if matches {
                    let preferred = file_name(path).to_ascii_lowercase().contains("q8_0");
                    tables.push((!preferred, size, path.to_owned()));
                }
            }
            Ok(None) => {}
            Err(error) => last_error = Some(error),
        }
    }
    if tables.is_empty()
        && let Some(error) = last_error
    {
        return Err(error);
    }
    tables.sort();
    Ok(Plan {
        required: true,
        tables: tables.into_iter().map(|(_, _, path)| path).collect(),
    })
}

#[tauri::command]
pub(crate) async fn inspect_hub_ple(
    repo: String,
    revision: String,
    model_file: String,
    hf_token: Option<String>,
) -> Result<Plan, String> {
    if revision.len() != 40 || !revision.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Ungültige Repository-Revision.".into());
    }
    let client = hub::client(hf_token.as_deref())?;
    let (entries, truncated) = hub::tree_files(&client, &repo, &revision).await?;
    if truncated {
        return Err("Die Dateiliste ist unvollständig; n-Gram-Dateien können nicht sicher zugeordnet werden.".into());
    }
    resolve(&client, &repo, &revision, &entries, &model_file).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_vendor_table_names_and_scopes_without_the_repository_name() {
        assert_eq!(
            table_group("ple/ple-Qwen4-35B-A3B-uncensored-Q8_0.gguf"),
            "qwen4-35b-a3b-uncensored"
        );
        assert_eq!(
            table_group("ngram/Qwen4-35B-A3B-ngram-BF16.gguf"),
            "qwen4-35b-a3b"
        );
        assert_eq!(table_scope("variant/engram/table.gguf"), "variant");
        assert_eq!(table_group("variant/engram/table.gguf"), "");
    }

    #[test]
    #[ignore = "reads bounded GGUF headers from public repositories without downloading model weights"]
    fn resolves_live_external_tables_for_two_non_pinned_repositories() {
        tauri::async_runtime::block_on(async {
            let client = hub::client(None).unwrap();
            for (repo, main, expected) in [
                (
                    "alesha-pro/Qwen4-35B-A3B-GSQ-RCO-Uncensored-GGUF",
                    "Qwen4-35B-A3B-GSQ-RCO-IQ3_XXS-00001-of-00002.gguf",
                    "ngram/Qwen4-35B-A3B-ngram-IQ4_NL.gguf",
                ),
                (
                    "benthecarman/Qwen4-35B-A3B-uncensored-GGUF",
                    "no-ple/Qwen4-35B-A3B-uncensored-IQ3_XXS-no-ple.gguf",
                    "ple/ple-Qwen4-35B-A3B-uncensored-Q8_0.gguf",
                ),
            ] {
                let info =
                    hub::response_json(&client, hub::url(repo, "metadata", None, None).unwrap())
                        .await
                        .unwrap();
                let revision = info["sha"].as_str().unwrap();
                let plan = inspect_hub_ple(repo.into(), revision.into(), main.into(), None)
                    .await
                    .unwrap();
                assert!(plan.required, "{repo}");
                assert_eq!(
                    plan.tables.first().map(String::as_str),
                    Some(expected),
                    "{repo}"
                );
            }
        });
    }
}
