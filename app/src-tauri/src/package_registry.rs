use crate::{hub, model_package_recipe::FileRole};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, OnceLock},
    time::Duration,
};

const OFFICIAL_URL: &str = "https://raw.githubusercontent.com/nemory-forge/nemory-model-server/package-registry/package-registry.json";
const LIMIT: usize = 8 * 1024 * 1024;
const DOMAIN: &str = "nemory-model-server/package-registry/v1";
const INVALID: &str =
    "Paketregister ist ungültig oder wird von dieser App-Version nicht unterstützt.";
const INVALID_SIGNATURE: &str = "Die Signatur des Paketregisters ist ungültig.";
static CACHE_PATH: OnceLock<PathBuf> = OnceLock::new();
static SEED: LazyLock<Arc<Registry>> = LazyLock::new(|| {
    Arc::new(
        serde_json::from_str(include_str!("../../../registry/packages.json"))
            .expect("valid bundled package register"),
    )
});
static REGISTRY: LazyLock<Mutex<Option<Arc<Registry>>>> = LazyLock::new(|| Mutex::new(None));

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Asset {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) revision: Option<String>,
    pub(crate) path: String,
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Runtime {
    Llama,
    Strata,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Companion {
    Projector,
    Ple,
    Draft,
    Auxiliary,
    Mtp,
    Loop,
    StrataVision,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Options {
    pub(crate) role: Companion,
    pub(crate) required: bool,
    pub(crate) files: Vec<Asset>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Layout {
    pub(crate) runtime: Runtime,
    #[serde(default)]
    pub(crate) parts: Vec<Asset>,
    #[serde(default)]
    pub(crate) options: Vec<Options>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Variant {
    pub(crate) repo: String,
    pub(crate) revision: String,
    pub(crate) label: String,
    pub(crate) main: Asset,
    pub(crate) layouts: Vec<Layout>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Registry {
    domain: String,
    sequence: u64,
    pub(crate) variants: Vec<Variant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature: String,
}

fn hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

impl Asset {
    pub(crate) fn source<'a>(&'a self, variant: &'a Variant) -> (&'a str, &'a str) {
        (
            self.repo.as_deref().unwrap_or(&variant.repo),
            self.revision.as_deref().unwrap_or(&variant.revision),
        )
    }
}
fn safe_registry_path(path: &str) -> bool {
    hub::safe_path(path).is_ok_and(|parts| {
        parts.into_iter().all(|part| {
            let stem = part.split('.').next().unwrap_or("").to_ascii_lowercase();
            !matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
                && !["com", "lpt"].iter().any(|prefix| {
                    stem.strip_prefix(prefix).is_some_and(|tail| {
                        matches!(
                            tail,
                            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                        )
                    })
                })
        })
    })
}
fn valid_asset(asset: &Asset) -> bool {
    let source_valid = match (&asset.repo, &asset.revision) {
        (Some(repo), Some(revision)) => {
            hub::repository(repo).is_ok() && safe_registry_path(repo) && hex(revision, 40)
        }
        (None, None) => true,
        _ => false,
    };
    source_valid
        && asset.size > 0
        && hex(&asset.sha256, 64)
        && safe_registry_path(&asset.path)
        && !asset.path.contains([',', ';', '#'])
        && (asset.path.to_ascii_lowercase().ends_with(".gguf")
            || crate::profiles::external_gguf_file(&asset.path)
            || crate::model_package_recipe::native_strata(&asset.path)
            || asset.path.to_ascii_lowercase().ends_with(".safetensors"))
}

fn unique<T: Eq + std::hash::Hash>(entries: impl IntoIterator<Item = T>) -> bool {
    let mut keys = HashSet::new();
    entries.into_iter().all(|key| keys.insert(key))
}

fn valid_variant(variant: &Variant) -> bool {
    let native = crate::model_package_recipe::native_strata(&variant.main.path);
    hub::repository(&variant.repo).is_ok()
        && safe_registry_path(&variant.repo)
        && hex(&variant.revision, 40)
        && valid_asset(&variant.main)
        && variant.main.repo.is_none()
        && (native || variant.main.path.to_ascii_lowercase().ends_with(".gguf"))
        && !variant.label.trim().is_empty()
        && variant.label.len() <= 120
        && !variant.label.chars().any(char::is_control)
        && !variant.layouts.is_empty()
        && unique(variant.layouts.iter().map(|layout| layout.runtime))
        && variant.layouts.iter().all(|layout| {
            let files = layout
                .parts
                .iter()
                .chain(layout.options.iter().flat_map(|group| &group.files));
            (!native || layout.runtime == Runtime::Strata)
                && layout.parts.len() <= 255
                && (layout.runtime != Runtime::Strata || layout.parts.is_empty())
                && unique(layout.options.iter().map(|group| group.role))
                && unique(
                    std::iter::once(&variant.main)
                        .chain(files.clone())
                        .map(|file| file.path.to_ascii_lowercase()),
                )
                && files.clone().all(valid_asset)
                && layout
                    .parts
                    .iter()
                    .all(|file| file.path.to_ascii_lowercase().ends_with(".gguf"))
                && layout.options.iter().all(|group| {
                    !group.files.is_empty()
                        && group.files.len() <= 32
                        && group.files.iter().all(|asset| {
                            let name = asset.path.to_ascii_lowercase();
                            if group.role == Companion::Loop {
                                name.ends_with(".safetensors")
                            } else {
                                !name.ends_with(".safetensors")
                            }
                        })
                        && (!matches!(
                            group.role,
                            Companion::Auxiliary
                                | Companion::Mtp
                                | Companion::Loop
                                | Companion::StrataVision
                        ) || layout.runtime == Runtime::Strata)
                })
        })
}

fn verify(bytes: &[u8], key: &[u8]) -> Result<Registry, String> {
    if bytes.len() > LIMIT {
        return Err(INVALID.into());
    }
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    let payload = STANDARD.decode(envelope.payload).map_err(|_| INVALID)?;
    let signature = STANDARD
        .decode(envelope.signature)
        .map_err(|_| INVALID_SIGNATURE)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(&payload, &signature)
        .map_err(|_| INVALID_SIGNATURE)?;
    let registry: Registry = serde_json::from_slice(&payload).map_err(|_| INVALID)?;
    if registry.domain != DOMAIN
        || registry.sequence == 0
        || registry.sequence > 9_007_199_254_740_991
        || registry.variants.len() > 4000
        || !unique(registry.variants.iter().map(|variant| {
            (
                variant.repo.to_ascii_lowercase(),
                variant.main.path.to_ascii_lowercase(),
            )
        }))
        || !registry.variants.iter().all(valid_variant)
    {
        return Err(INVALID.into());
    }
    // A file shared by variants must keep one identity in a Hub revision.
    let mut identities = std::collections::HashMap::new();
    for variant in &registry.variants {
        let files =
            std::iter::once(&variant.main).chain(variant.layouts.iter().flat_map(|layout| {
                layout
                    .parts
                    .iter()
                    .chain(layout.options.iter().flat_map(|group| &group.files))
            }));
        for file in files {
            let (repo, revision) = file.source(variant);
            let key = (
                repo.to_ascii_lowercase(),
                revision,
                file.path.to_ascii_lowercase(),
            );
            let identity = (&file.path, file.size, &file.sha256);
            if identities
                .insert(key, identity)
                .is_some_and(|previous| previous != identity)
            {
                return Err(INVALID.into());
            }
        }
    }
    Ok(registry)
}

fn trusted_key() -> Result<Vec<u8>, String> {
    let key = option_env!("NMS_REGISTRY_PUBLIC_KEY")
        .ok_or("Für diesen Build ist kein Paketregister-Prüfschlüssel eingerichtet.")?;
    let bytes = STANDARD.decode(key.trim()).map_err(|_| INVALID_SIGNATURE)?;
    if bytes.len() != 32 {
        return Err(INVALID_SIGNATURE.into());
    }
    Ok(bytes)
}

pub(crate) fn initialize(directory: &Path) {
    #[cfg(feature = "package-registry-test")]
    let isolated = std::env::var_os("NMS_REGISTRY_TEST_CACHE")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());
    #[cfg(feature = "package-registry-test")]
    let directory = isolated.as_deref().unwrap_or(directory);
    let path = directory.join("package-registry.json");
    let _ = CACHE_PATH.set(path.clone());
    let signed = trusted_key().ok().and_then(|key| load_signed(&path, &key));
    if let Some(registry) = signed
        && let Ok(mut current) = REGISTRY.lock()
    {
        *current = Some(Arc::new(registry));
    }
}

pub(crate) fn active() -> Option<Arc<Registry>> {
    Some(
        REGISTRY
            .lock()
            .ok()?
            .clone()
            .unwrap_or_else(|| SEED.clone()),
    )
}

pub(crate) fn find(repo: &str, revision: &str, main: &str) -> Option<Variant> {
    active()?
        .variants
        .iter()
        .find(|variant| {
            variant.repo.eq_ignore_ascii_case(repo)
                && variant.revision == revision
                && variant.main.path == main
        })
        .cloned()
}

pub(crate) fn catalog(repo: &str, canonical_repo: &str) -> (Option<u64>, Vec<Variant>) {
    let Some(register) = active() else {
        return (None, vec![]);
    };
    let variants = register
        .variants
        .iter()
        .filter(|variant| {
            variant.repo.eq_ignore_ascii_case(canonical_repo)
                || variant.repo.eq_ignore_ascii_case(repo)
        })
        .cloned()
        .collect();
    (Some(register.sequence), variants)
}

pub(crate) fn find_at(sequence: u64, repo: &str, revision: &str, main: &str) -> Option<Variant> {
    let register = match active() {
        Some(current) if current.sequence == sequence => current,
        _ if sequence == SEED.sequence => SEED.clone(),
        _ => Arc::new(load_signed(
            &history_path(CACHE_PATH.get()?, sequence),
            &trusted_key().ok()?,
        )?),
    };
    (register.sequence == sequence).then_some(())?;
    register
        .variants
        .iter()
        .find(|variant| {
            variant.repo.eq_ignore_ascii_case(repo)
                && variant.revision == revision
                && variant.main.path == main
        })
        .cloned()
}

fn history_path(cache: &Path, sequence: u64) -> PathBuf {
    cache.with_file_name(format!("package-registry-{sequence}.json"))
}

fn load_signed(path: &Path, key: &[u8]) -> Option<Registry> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    verify(&bytes, key).ok()
}

impl Companion {
    pub(crate) fn file_role(self) -> FileRole {
        match self {
            Self::Projector => FileRole::Projector,
            Self::Ple => FileRole::Ple,
            Self::Draft | Self::Mtp => FileRole::Draft,
            Self::StrataVision => FileRole::Projector,
            Self::Auxiliary | Self::Loop => FileRole::Auxiliary,
        }
    }
}

pub(crate) fn catalog_role(
    variants: &[Variant],
    repo: &str,
    revision: &str,
    path: &str,
) -> Option<FileRole> {
    if variants.iter().any(|variant| {
        variant.main.path == path
            && variant.repo.eq_ignore_ascii_case(repo)
            && variant.revision == revision
    }) {
        return Some(FileRole::Main);
    }
    let mut roles = variants
        .iter()
        .flat_map(|variant| variant.layouts.iter().map(move |layout| (variant, layout)))
        .filter_map(|(variant, layout)| {
            let matches = |file: &Asset| {
                let (asset_repo, asset_revision) = file.source(variant);
                file.path == path
                    && asset_repo.eq_ignore_ascii_case(repo)
                    && asset_revision == revision
            };
            if layout.parts.iter().any(matches) {
                return Some(FileRole::SplitPart);
            }
            layout
                .options
                .iter()
                .find(|group| group.files.iter().any(matches))
                .map(|group| group.role.file_role())
        });
    let role = roles.next()?;
    Some(if roles.all(|other| other == role) {
        role
    } else {
        FileRole::Auxiliary
    })
}

pub(crate) struct LocalIndex(std::collections::HashMap<u64, Vec<(String, FileRole)>>);
impl LocalIndex {
    pub(crate) fn new() -> Self {
        let mut files = std::collections::HashMap::<u64, Vec<(String, FileRole)>>::new();
        if let Some(register) = active() {
            let mut add = |file: &Asset, role| {
                files
                    .entry(file.size)
                    .or_default()
                    .push((file.sha256.clone(), role))
            };
            for variant in &register.variants {
                add(&variant.main, FileRole::Main);
                for layout in &variant.layouts {
                    for file in &layout.parts {
                        add(file, FileRole::SplitPart);
                    }
                    for group in &layout.options {
                        for file in &group.files {
                            add(file, group.role.file_role());
                        }
                    }
                }
            }
        }
        Self(files)
    }
    pub(crate) fn role(&self, path: &Path, size: u64, digest: Option<&str>) -> Option<FileRole> {
        let candidates = self.0.get(&size)?;
        let computed;
        let digest = if let Some(digest) = digest {
            digest
        } else {
            computed = crate::model_store::scanned_hash(path).ok()?;
            &computed
        };
        let mut roles = candidates
            .iter()
            .filter(|(sha, _)| sha.eq_ignore_ascii_case(digest))
            .map(|(_, role)| *role);
        let role = roles.next()?;
        // A byte-identical file can legitimately be a primary model in one
        // package and a dependency in another.
        if role == FileRole::Main {
            return Some(role);
        }
        let rest = roles.collect::<Vec<_>>();
        Some(if rest.contains(&FileRole::Main) {
            FileRole::Main
        } else if rest.iter().all(|other| *other == role) {
            role
        } else {
            FileRole::Auxiliary
        })
    }
}

pub(crate) struct Plan {
    pub(crate) variant: Variant,
    pub(crate) runtime: Runtime,
    pub(crate) parts: Vec<Asset>,
    pub(crate) companions: Vec<(Companion, Asset)>,
}

impl Plan {
    pub(crate) fn assets(&self) -> impl Iterator<Item = &Asset> {
        std::iter::once(&self.variant.main)
            .chain(self.parts.iter())
            .chain(self.companions.iter().map(|(_, asset)| asset))
    }
}

pub(crate) fn resolve(
    variant: Variant,
    runtime: Runtime,
    selections: &[String],
) -> Result<Plan, String> {
    let layout = variant
        .layouts
        .iter()
        .find(|layout| layout.runtime == runtime)
        .ok_or("Das Paketregister unterstützt diese Variante für die gewählte Laufzeit nicht.")?;
    if !unique(selections)
        || selections.iter().any(|selection| {
            !layout
                .options
                .iter()
                .any(|group| group.files.iter().any(|file| file.path == *selection))
        })
    {
        return Err(
            "Diese Zusatzdatei ist für die gewählte Paketvariante nicht zugelassen.".into(),
        );
    }
    let mut companions = Vec::new();
    for group in &layout.options {
        let mut selected = group
            .files
            .iter()
            .filter(|file| selections.contains(&file.path));
        if let Some(file) = selected.next() {
            if selected.next().is_some() {
                return Err("Bitte pro Zusatzdatei nur eine Alternative auswählen.".into());
            }
            companions.push((group.role, file.clone()));
        } else if group.required {
            companions.push((group.role, group.files[0].clone()));
        }
    }
    let parts = layout.parts.clone();
    Ok(Plan {
        variant,
        runtime,
        parts,
        companions,
    })
}

pub(crate) fn check_hub(file: &Asset, entries: &[Value]) -> Result<(), String> {
    if !entries.iter().any(|entry| {
        entry["type"] == "file"
            && entry["path"] == file.path
            && entry["size"].as_u64() == Some(file.size)
            && entry.pointer("/lfs/oid").and_then(Value::as_str) == Some(&file.sha256)
    }) {
        return Err(format!(
            "Hub-Datei stimmt nicht mit dem Paketregister überein: {}",
            file.path
        ));
    }
    Ok(())
}

pub(crate) fn checked_local(root: &Path, path: &Path, asset: &Asset) -> Result<PathBuf, String> {
    let file = dunce::canonicalize(path).map_err(|_| {
        format!(
            "Für die Einrichtung fehlt eine lokale Paketdatei: {}",
            asset.path
        )
    })?;
    if !file.starts_with(root)
        || !fs::symlink_metadata(path).is_ok_and(|stat| stat.is_file() && stat.len() == asset.size)
        || hub::verify_checksum(&file, &asset.sha256).is_err()
    {
        return Err(format!(
            "Lokale Datei stimmt nicht mit dem Paketregister überein: {}",
            asset.path
        ));
    }
    Ok(file)
}

pub(crate) async fn register_paths(
    server_root: String,
    model_root: String,
    plan: Plan,
    paths: Vec<PathBuf>,
    stop: Option<Arc<std::sync::atomic::AtomicBool>>,
) -> Result<String, String> {
    let root = dunce::canonicalize(&model_root).map_err(|_| INVALID)?;
    if paths.len() != plan.assets().count() || paths.iter().any(|file| !file.starts_with(&root)) {
        return Err(INVALID.into());
    }
    let main = paths[0].clone();
    let companions = plan
        .companions
        .iter()
        .zip(paths.iter().skip(1 + plan.parts.len()))
        .collect::<Vec<_>>();
    let matching = |role| {
        companions
            .iter()
            .find(|((kind, _), _)| *kind == role)
            .map(|(_, path)| path.to_path_buf())
    };
    let projector = matching(Companion::Projector);
    let ple = matching(Companion::Ple);
    let draft = matching(Companion::Draft);
    if plan.runtime == Runtime::Strata {
        let extras = companions
            .into_iter()
            .filter(|((role, _), _)| {
                matches!(
                    role,
                    Companion::Draft
                        | Companion::Auxiliary
                        | Companion::Mtp
                        | Companion::Loop
                        | Companion::StrataVision
                )
            })
            .map(|(_, path)| path.clone())
            .collect();
        return crate::strata_import::prepare(
            server_root,
            model_root,
            main.to_string_lossy().into_owned(),
            Some(crate::strata_import::PackageAssets {
                projector,
                ple,
                companions: extras,
            }),
            stop,
        )
        .await;
    }
    let _registration = hub::PROFILE_REGISTRATION.lock().await;
    if !plan.parts.is_empty() {
        let count = (plan.parts.len() + 1) as u64;
        let mut total_tensors = None;
        for (number, file) in paths.iter().take(count as usize).enumerate() {
            let [index, parts, tensors] = crate::gguf_metadata::split_identity(file)?
                .ok_or("Im GGUF-Modellteil fehlt die Teilidentität.")?;
            if index != number as u64
                || parts != count
                || total_tensors.is_some_and(|expected| expected != tensors)
            {
                return Err("Teilnummer oder Tensorzahl stimmt nicht mit dem registrierten GGUF-Paket überein.".into());
            }
            total_tensors = Some(tensors);
        }
    }
    let named_parts = crate::model_package_recipe::split_parts(
        Path::new(&plan.variant.main.path)
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(INVALID)?,
    )?;
    let table_is_shard = plan.parts.is_empty()
        && named_parts.as_ref().is_some_and(|parts| parts.len() == 2)
        && ple.is_some();
    let (primary, ple) = if table_is_shard && !crate::model_package_recipe::ista_local(&main) {
        let table = ple.as_ref().ok_or(INVALID)?;
        let main_layout =
            crate::gguf_metadata::qwen4_ple(&main)?.ok_or("PLE-Geometrie der Hauptdatei fehlt.")?;
        let table_layout = crate::gguf_metadata::qwen4_ple(table)?
            .ok_or("PLE-Geometrie der Zusatzdatei fehlt.")?;
        if !main_layout.accepts_second_part(&table_layout) {
            return Err("Die ausgewählte Datei ist kein passender zweiter PLE-Modellteil.".into());
        }
        let table_asset = &plan
            .companions
            .iter()
            .find(|(role, _)| *role == Companion::Ple)
            .ok_or(INVALID)?
            .1;
        let entries = [(&plan.variant.main, &main), (table_asset, table)];
        (
            normalized_layout(&root, &plan.variant, entries.into_iter())?,
            None,
        )
    } else if plan.parts.is_empty() {
        (main, ple)
    } else {
        let assets = std::iter::once(&plan.variant.main)
            .chain(&plan.parts)
            .collect::<Vec<_>>();
        let already = dunce::canonicalize(&main)
            .ok()
            .zip(
                crate::model_package_recipe::split_parts(
                    main.file_name()
                        .and_then(|name| name.to_str())
                        .ok_or(INVALID)?,
                )
                .ok()
                .flatten(),
            )
            .is_some_and(|(path, names)| {
                names.len() == assets.len()
                    && names
                        .iter()
                        .zip(&paths)
                        .all(|(name, source)| path.with_file_name(name) == *source)
            });
        let primary = if already {
            main
        } else {
            normalized_layout(&root, &plan.variant, assets.into_iter().zip(&paths))?
        };
        (primary, ple)
    };
    crate::profiles::create_registry_profile(server_root, primary, projector, ple, draft).await
}

fn normalized_layout<'a>(
    root: &Path,
    variant: &Variant,
    entries: impl Iterator<Item = (&'a Asset, &'a PathBuf)>,
) -> Result<PathBuf, String> {
    let entries = entries.collect::<Vec<_>>();
    let material = serde_json::to_vec(&(
        &variant.repo,
        &variant.revision,
        entries.iter().map(|(asset, _)| *asset).collect::<Vec<_>>(),
    ))
    .map_err(|_| INVALID)?;
    let key = Sha256::digest(material)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let directory = crate::model_store::layout_directory(root, &key)?;
    let count = entries.len();
    let stem = crate::profiles::profile_base(&variant.main.path);
    let mut first = None;
    for (index, (asset, path)) in entries.into_iter().enumerate() {
        let alias = directory.join(format!("{stem}-{:05}-of-{count:05}.gguf", index + 1));
        crate::model_store::link_layout_file(path, &alias, &asset.sha256, asset.size)?;
        if index == 0 {
            first = Some(alias);
        }
    }
    first.ok_or(INVALID.into())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalInspection {
    variants: Vec<Variant>,
    sequence: Option<u64>,
}

#[tauri::command]
pub async fn inspect_registered_model(
    model_root: String,
    model_file: String,
) -> Result<LocalInspection, String> {
    let current = active();
    tauri::async_runtime::spawn_blocking(move || {
        let root = dunce::canonicalize(model_root).map_err(|_| INVALID)?;
        let main = dunce::canonicalize(model_file).map_err(|_| INVALID)?;
        if !main.starts_with(&root) || !main.is_file() {
            return Err(INVALID.into());
        }
        let Some(register) = current else {
            return Ok(LocalInspection {
                variants: vec![],
                sequence: None,
            });
        };
        let size = main.metadata().map_err(|_| INVALID)?.len();
        let candidates = register
            .variants
            .iter()
            .filter(|variant| variant.main.size == size)
            .collect::<Vec<_>>();
        let variants = if candidates.is_empty() {
            vec![]
        } else {
            let hash = crate::model_store::scanned_hash(&main)?;
            candidates
                .into_iter()
                .filter(|variant| variant.main.sha256 == hash)
                .cloned()
                .collect()
        };
        Ok(LocalInspection {
            variants,
            sequence: Some(register.sequence),
        })
    })
    .await
    .map_err(|_| INVALID)?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalRequest {
    repo: String,
    revision: String,
    main: String,
    runtime: Runtime,
    #[serde(default)]
    selections: Vec<String>,
}

#[tauri::command]
pub async fn add_registered_model(
    server_root: String,
    model_root: String,
    model_file: String,
    request: LocalRequest,
) -> Result<String, String> {
    let variant = find(&request.repo, &request.revision, &request.main)
        .ok_or("Die Paketvariante ist im aktiven Register nicht mehr vorhanden.")?;
    let plan = resolve(variant, request.runtime, &request.selections)?;
    let local_root = model_root.clone();
    let (plan, paths) = tauri::async_runtime::spawn_blocking(move || {
        let root = dunce::canonicalize(local_root).map_err(|_| INVALID)?;
        let main = checked_local(&root, Path::new(&model_file), &plan.variant.main)?;
        let parent = main.parent().ok_or(INVALID)?;
        let possible = hub::model_files(&root)?;
        let mut files = vec![main.clone()];
        let mut digests = std::collections::HashMap::new();
        for asset in plan.assets().skip(1) {
            let repo_path = root.join(asset.source(&plan.variant).0).join(&asset.path);
            let nearby = parent.join(Path::new(&asset.path).file_name().ok_or(INVALID)?);
            let candidates = std::iter::once(&repo_path)
                .chain(std::iter::once(&nearby))
                .chain(&possible);
            let mut result = None;
            for path in candidates {
                if !fs::symlink_metadata(path)
                    .is_ok_and(|stat| stat.is_file() && stat.len() == asset.size)
                {
                    continue;
                }
                let Ok(path) = dunce::canonicalize(path) else {
                    continue;
                };
                if !path.starts_with(&root) {
                    continue;
                }
                if !digests.contains_key(&path) {
                    if let Ok(hash) = hub::file_sha256(&path, |_| Ok(())) {
                        digests.insert(path.clone(), hash);
                    }
                }
                if digests.get(&path) == Some(&asset.sha256) {
                    result = Some(path);
                    break;
                }
            }
            files.push(result.ok_or_else(|| {
                format!(
                    "Für die Einrichtung fehlt eine lokale Paketdatei: {}",
                    asset.path
                )
            })?);
        }
        for (file, asset) in files.iter().zip(plan.assets()) {
            crate::model_store::remember_verified(&root, file, &asset.sha256);
        }
        Ok::<_, String>((plan, files))
    })
    .await
    .map_err(|_| INVALID)??;
    register_paths(server_root, model_root, plan, paths, None).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub(crate) sequence: Option<u64>,
    variants: usize,
    configured: bool,
}

#[tauri::command]
pub fn package_registry_status() -> Status {
    let current = active();
    Status {
        sequence: current.as_ref().map(|register| register.sequence),
        variants: current.map_or(0, |register| register.variants.len()),
        configured: trusted_key().is_ok(),
    }
}

fn persist_snapshot(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temporary = path.with_extension(format!("tmp-{}", hub::new_job_id()));
    let result = (|| {
        use std::io::Write;
        let mut pending = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        pending.write_all(bytes)?;
        pending.sync_all()?;
        drop(pending);
        fs::rename(&temporary, path)
    })();
    let _ = fs::remove_file(temporary);
    result.map_err(|_| "Das Paketregister konnte nicht gespeichert werden.".into())
}
fn activate(bytes: &[u8], key: &[u8], path: &Path) -> Result<(), String> {
    let next = verify(bytes, key)?;
    let mut current = REGISTRY.lock().map_err(|_| INVALID)?;
    let saved = load_signed(path, key);
    let mut previous = current.as_deref().unwrap_or(&SEED);
    if let Some(saved) = saved
        .as_ref()
        .filter(|saved| saved.sequence > previous.sequence)
    {
        previous = saved;
    }
    {
        if next.sequence < previous.sequence
            || next.sequence == previous.sequence && &next != previous
        {
            return Err(
                "Das Paketregister ist älter als der aktive Stand oder widerspricht ihm.".into(),
            );
        }
        if &next == previous {
            *current = Some(Arc::new(next));
            return Ok(());
        }
    }
    fs::create_dir_all(path.parent().ok_or(INVALID)?).map_err(|_| INVALID)?;
    let history = history_path(path, next.sequence);
    if let Some(recorded) = load_signed(&history, key)
        && next != recorded
    {
        return Err(
            "Diese Paketregister-Version ist bereits mit anderen Daten gespeichert.".into(),
        );
    }
    persist_snapshot(&history, bytes)?;
    persist_snapshot(path, bytes)?;
    *current = Some(Arc::new(next));
    Ok(())
}

#[tauri::command]
pub async fn refresh_package_registry() -> Result<Status, String> {
    let key = trusted_key()?;
    let path = CACHE_PATH.get().ok_or(INVALID)?;
    let endpoint = registry_url()?;
    let mut response = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|_| INVALID)?
        .get(endpoint)
        .send()
        .await
        .map_err(|_| "Das Paketregister ist nicht erreichbar.")?
        .error_for_status()
        .map_err(|_| "Das Paketregister ist nicht erreichbar.")?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Das Paketregister ist nicht erreichbar.")?
    {
        if bytes.len().saturating_add(chunk.len()) > LIMIT {
            return Err(INVALID.into());
        }
        bytes.extend(chunk);
    }
    activate(&bytes, &key, path)?;
    Ok(package_registry_status())
}

fn registry_url() -> Result<reqwest::Url, String> {
    #[cfg(feature = "package-registry-test")]
    if let Some(endpoint) = std::env::var_os("NMS_REGISTRY_TEST_URL") {
        let url = reqwest::Url::parse(&endpoint.to_string_lossy()).map_err(|_| INVALID)?;
        if url.scheme() != "http"
            || url.host_str() != Some("127.0.0.1")
            || url.port().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(INVALID.into());
        }
        return Ok(url);
    }
    reqwest::Url::parse(OFFICIAL_URL).map_err(|_| INVALID.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::json;

    fn signed(record: &Registry, key: &Ed25519KeyPair) -> Vec<u8> {
        let payload = serde_json::to_vec(record).unwrap();
        serde_json::to_vec(&json!({
            "payload": STANDARD.encode(&payload),
            "signature": STANDARD.encode(key.sign(&payload))
        }))
        .unwrap()
    }

    #[test]
    fn seed_and_external_runtime_specific_files_have_consistent_identities() {
        let generated = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(generated.as_ref()).unwrap();
        assert_eq!(
            verify(&signed(&SEED, &key), key.public_key().as_ref()).unwrap(),
            **SEED
        );
        let mut variant = SEED
            .variants
            .iter()
            .find(|variant| variant.layouts.len() > 1)
            .unwrap()
            .clone();
        let external = &mut variant.layouts[0].options[0].files[0];
        external.repo = Some("test-publisher/compatible-weights".into());
        external.revision = Some("f".repeat(40));
        let path = external.path.clone();
        let mut record = Registry {
            domain: DOMAIN.into(),
            sequence: 2,
            variants: vec![variant.clone()],
        };
        assert!(verify(&signed(&record, &key), key.public_key().as_ref()).is_ok());
        let plan = resolve(variant, Runtime::Llama, std::slice::from_ref(&path)).unwrap();
        let companion = &plan.companions[0].1;
        assert_eq!(
            companion.source(&plan.variant),
            (
                "test-publisher/compatible-weights",
                "ffffffffffffffffffffffffffffffffffffffff"
            )
        );
        let listing =
            |size| json!({"type":"file","path":path,"size":size,"lfs":{"oid":companion.sha256}});
        assert!(check_hub(companion, &[listing(companion.size)]).is_ok());
        assert!(check_hub(companion, &[listing(companion.size - 1)]).is_err());
        record.variants[0].layouts[0].options[0].files[0].path = "CON.gguf".into();
        assert!(verify(&signed(&record, &key), key.public_key().as_ref()).is_err());
        assert_eq!(
            verify(&signed(&SEED, &key), &[0; 32]).unwrap_err(),
            INVALID_SIGNATURE
        );
    }

    #[test]
    fn role_selection_rejects_other_runtime_options_and_duplicate_choices() {
        let variant = SEED
            .variants
            .iter()
            .find(|variant| variant.layouts.len() > 1)
            .unwrap()
            .clone();
        let files = &variant.layouts[0].options[0].files;
        let both = files
            .iter()
            .map(|file| file.path.clone())
            .collect::<Vec<_>>();
        assert!(both.len() > 1);
        assert!(resolve(variant.clone(), Runtime::Llama, &both).is_err());
        assert!(
            resolve(
                variant.clone(),
                Runtime::Llama,
                &["not-in-the-register.gguf".into()]
            )
            .is_err()
        );
        assert_eq!(
            resolve(variant, Runtime::Llama, &[])
                .unwrap()
                .companions
                .len(),
            1
        );
    }
}
