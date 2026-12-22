use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use regex::Regex;
use serde::{Deserialize, Serialize};
use tokenizers::Tokenizer;

use crate::error::AppError;
use crate::masking::{self, DetectedSpan, MaskingPolicy, SessionVault};
use crate::models::{
    DlpModelInfo, DlpModelKind, DlpModelSource, DlpTestResult, DlpTestSpan, ImportLocalDlpRequest,
    SavePresidioEndpointRequest, SmartDlpStatus,
};

pub const DEFAULT_MODEL_ID: &str = "gliner-multi-pii-q8w";
pub const MODEL_NAME: &str = "gliner_multi_pii-v1-q8w";
const LEGACY_MODEL_DIR_NAME: &str = "gliner-multi-pii-q8w";
const MODELS_DIR_NAME: &str = "models";
const RUNTIME_DIR_NAME: &str = "runtime";
const ACTIVE_FILE_NAME: &str = "active.json";
const MANIFEST_FILE_NAME: &str = "dlp-model.json";
const ORT_VERSION: &str = "1.32.0";

const DEFAULT_MAX_WIDTH: usize = 12;
const DEFAULT_MAX_WORDS_PER_CHUNK: usize = 200;
const DEFAULT_THRESHOLD: f32 = 0.45;
const DEFAULT_HTTP_TIMEOUT_MS: u64 = 10_000;
const DEFAULT_TOKEN_CLASS_MAX_SEQ: usize = 480;

const DEFAULT_ENT_TOKEN_ID: i64 = 250_103;
const DEFAULT_SEP_TOKEN_ID: i64 = 250_104;
const DEFAULT_CLS_TOKEN_ID: i64 = 1;
const DEFAULT_EOS_TOKEN_ID: i64 = 2;

/// Seven non-overlapping labels proven highest-precision in Russian/English benchmarks.
/// Emails and phones are handled deterministically by regex before NER runs.
const DEFAULT_GLINER_LABELS: [(&str, &str); 7] = [
    ("person", "PERSON"),
    ("organization", "ORG"),
    ("brand", "BRAND"),
    ("location", "LOC"),
    ("money", "MONEY"),
    ("contract number", "CONTRACT"),
    ("tax identification number", "TAX_ID"),
];

struct PresetFile {
    stage: &'static str,
    remote_rel: &'static str,
    local_name: &'static str,
    percent: u8,
    timeout_secs: u64,
}

struct PresetSpec {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    kind: DlpModelKind,
    base_url: &'static str,
    approx_size_mb: u32,
    languages: &'static [&'static str],
    threshold: f32,
    onnx_file: &'static str,
    external_data_file: Option<&'static str>,
    tokenizer_file: &'static str,
    files: &'static [PresetFile],
    labels: &'static [(&'static str, &'static str)],
}

const PRESETS: &[PresetSpec] = &[
    PresetSpec {
        id: "gliner-multi-pii-q8w",
        name: "GLiNER Multi PII (q8w)",
        description: "Recommended balanced RU/EN/multi zero-shot PII detector (7 categories).",
        kind: DlpModelKind::GlinerSpan,
        base_url: "https://huggingface.co/blinzl/gliner_multi_pii-v1-q8w/resolve/main",
        approx_size_mb: 330,
        languages: &["ru", "en", "multi"],
        threshold: 0.45,
        onnx_file: "model_q8w.onnx",
        external_data_file: Some("model_q8w.onnx_data"),
        tokenizer_file: "tokenizer.json",
        files: &[
            PresetFile {
                stage: "tokenizer",
                remote_rel: "tokenizer.json",
                local_name: "tokenizer.json",
                percent: 25,
                timeout_secs: 180,
            },
            PresetFile {
                stage: "model",
                remote_rel: "onnx/model_q8w.onnx",
                local_name: "model_q8w.onnx",
                percent: 35,
                timeout_secs: 120,
            },
            PresetFile {
                stage: "weights",
                remote_rel: "onnx/model_q8w.onnx_data",
                local_name: "model_q8w.onnx_data",
                percent: 45,
                timeout_secs: 900,
            },
        ],
        labels: &DEFAULT_GLINER_LABELS,
    },
    PresetSpec {
        id: "rubert-tiny-ner-int8",
        name: "RuBERT Tiny NER (int8)",
        description: "Ultra-fast ~32 MB Russian BIO NER (persons, orgs, locations).",
        kind: DlpModelKind::TokenClassification,
        base_url: "https://huggingface.co/onnx-community/ner-rubert-tiny-news-ONNX/resolve/main",
        approx_size_mb: 32,
        languages: &["ru"],
        threshold: 0.55,
        onnx_file: "model_int8.onnx",
        external_data_file: None,
        tokenizer_file: "tokenizer.json",
        files: &[
            PresetFile {
                stage: "tokenizer",
                remote_rel: "tokenizer.json",
                local_name: "tokenizer.json",
                percent: 25,
                timeout_secs: 120,
            },
            PresetFile {
                stage: "model",
                remote_rel: "config.json",
                local_name: "config.json",
                percent: 35,
                timeout_secs: 60,
            },
            PresetFile {
                stage: "weights",
                remote_rel: "onnx/model_int8.onnx",
                local_name: "model_int8.onnx",
                percent: 50,
                timeout_secs: 300,
            },
        ],
        labels: &[
            ("PER", "PERSON"),
            ("ORG", "ORG"),
            ("LOC", "LOC"),
            ("GEOPOLIT", "LOC"),
            ("MEDIA", "ORG"),
        ],
    },
    PresetSpec {
        id: "gliner-multi-pii-fp16",
        name: "GLiNER Multi PII (fp16)",
        description: "Higher-precision FP16 multilingual PII detector (~580 MB).",
        kind: DlpModelKind::GlinerSpan,
        base_url: "https://huggingface.co/onnx-community/gliner_multi_pii-v1/resolve/main",
        approx_size_mb: 580,
        languages: &["ru", "en", "multi"],
        threshold: 0.45,
        onnx_file: "model_fp16.onnx",
        external_data_file: None,
        tokenizer_file: "tokenizer.json",
        files: &[
            PresetFile {
                stage: "tokenizer",
                remote_rel: "tokenizer.json",
                local_name: "tokenizer.json",
                percent: 25,
                timeout_secs: 180,
            },
            PresetFile {
                stage: "weights",
                remote_rel: "onnx/model_fp16.onnx",
                local_name: "model_fp16.onnx",
                percent: 45,
                timeout_secs: 1200,
            },
        ],
        labels: &DEFAULT_GLINER_LABELS,
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActiveSelection {
    active_model_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DlpModelManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub kind: DlpModelKind,
    pub source: DlpModelSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub onnx_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_data_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokenizer_file: Option<String>,
    #[serde(default = "default_threshold")]
    pub threshold: f32,
    #[serde(default = "default_max_words")]
    pub max_words_per_chunk: usize,
    #[serde(default = "default_max_width")]
    pub max_width: usize,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub id2label: BTreeMap<usize, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ent_token_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sep_token_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cls_token_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eos_token_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_header: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

fn default_threshold() -> f32 {
    DEFAULT_THRESHOLD
}
fn default_max_words() -> usize {
    DEFAULT_MAX_WORDS_PER_CHUNK
}
fn default_max_width() -> usize {
    DEFAULT_MAX_WIDTH
}

impl DlpModelManifest {
    fn from_preset(spec: &PresetSpec) -> Self {
        let mut labels = BTreeMap::new();
        for &(k, v) in spec.labels {
            labels.insert(k.to_string(), v.to_string());
        }
        Self {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            description: spec.description.to_string(),
            kind: spec.kind,
            source: DlpModelSource::Preset,
            onnx_file: Some(spec.onnx_file.to_string()),
            external_data_file: spec.external_data_file.map(ToString::to_string),
            tokenizer_file: Some(spec.tokenizer_file.to_string()),
            threshold: spec.threshold,
            max_words_per_chunk: DEFAULT_MAX_WORDS_PER_CHUNK,
            max_width: DEFAULT_MAX_WIDTH,
            languages: spec.languages.iter().map(|s| s.to_string()).collect(),
            labels,
            id2label: BTreeMap::new(),
            ent_token_id: None,
            sep_token_id: None,
            cls_token_id: None,
            eos_token_id: None,
            endpoint_url: None,
            auth_header: None,
            language: None,
            timeout_ms: None,
        }
    }
}

trait SpanDetector: Send {
    fn detect(&mut self, text: &str) -> Result<Vec<DetectedSpan>, AppError>;
}

struct GlinerSpanDetector {
    _env: Environment,
    session: Session,
    tokenizer: Tokenizer,
    label_tokens: Vec<(Vec<i64>, String)>,
    threshold: f32,
    max_words_per_chunk: usize,
    max_width: usize,
    ent_token_id: i64,
    sep_token_id: i64,
    cls_token_id: i64,
    eos_token_id: i64,
}

struct TokenClassificationDetector {
    _env: Environment,
    session: Session,
    tokenizer: Tokenizer,
    id2label: BTreeMap<usize, String>,
    label_map: BTreeMap<String, String>,
    threshold: f32,
    expects_token_type_ids: bool,
}

struct PresidioHttpDetector {
    endpoint_url: String,
    auth_header: Option<String>,
    language: String,
    threshold: f32,
    timeout_ms: u64,
    label_map: BTreeMap<String, String>,
}

struct EngineSlot {
    root_dir: PathBuf,
    model_id: String,
    detector: Box<dyn SpanDetector>,
}

static ENGINE: OnceLock<Mutex<Option<EngineSlot>>> = OnceLock::new();

fn engine_mutex() -> &'static Mutex<Option<EngineSlot>> {
    ENGINE.get_or_init(|| Mutex::new(None))
}

fn unload_engine() {
    if let Ok(mut guard) = engine_mutex().lock() {
        *guard = None;
    }
}

/// Root folder for local DLP runtime + model files.
/// Honors `G_HARNESS_DLP_DIR` when explicitly set (offline corporate deployments / tests).
pub fn dlp_root(config_dir: &Path) -> PathBuf {
    if let Ok(custom) = std::env::var("G_HARNESS_DLP_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    config_dir.join("dlp")
}

fn models_dir(root: &Path) -> PathBuf {
    root.join(MODELS_DIR_NAME)
}

fn model_dir_for(root: &Path, model_id: &str) -> PathBuf {
    models_dir(root).join(model_id)
}

fn runtime_dir(root: &Path) -> PathBuf {
    root.join(RUNTIME_DIR_NAME)
}

fn find_preset(model_id: &str) -> Option<&'static PresetSpec> {
    PRESETS.iter().find(|p| p.id == model_id)
}

fn sanitize_model_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if ch.is_whitespace() || ch == '.' || ch == '/' {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        format!("custom-{}", &uuid::Uuid::new_v4().to_string()[..8])
    } else {
        trimmed
    }
}

/// Migrate pre-BYOM `<root>/gliner-multi-pii-q8w/` into `<root>/models/gliner-multi-pii-q8w/`
/// without re-downloading weights.
fn migrate_legacy_layout_if_needed(root: &Path) {
    let legacy_dir = root.join(LEGACY_MODEL_DIR_NAME);
    let new_dir = model_dir_for(root, DEFAULT_MODEL_ID);
    if legacy_dir.is_dir()
        && !new_dir.exists()
        && std::fs::create_dir_all(models_dir(root)).is_ok()
        && std::fs::rename(&legacy_dir, &new_dir).is_ok()
    {
        if let Some(preset) = find_preset(DEFAULT_MODEL_ID) {
            let manifest = DlpModelManifest::from_preset(preset);
            let _ = write_manifest(&new_dir, &manifest);
        }
    }
}

fn resolve_model_dir(root: &Path, model_id: &str) -> PathBuf {
    let modern = model_dir_for(root, model_id);
    if modern.is_dir() {
        return modern;
    }
    if model_id == DEFAULT_MODEL_ID {
        let legacy = root.join(LEGACY_MODEL_DIR_NAME);
        if legacy.is_dir() {
            return legacy;
        }
    }
    modern
}

fn read_active_model_id(root: &Path) -> String {
    let path = root.join(ACTIVE_FILE_NAME);
    if let Ok(raw) = std::fs::read_to_string(&path) {
        if let Ok(sel) = serde_json::from_str::<ActiveSelection>(&raw) {
            let trimmed = sel.active_model_id.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    DEFAULT_MODEL_ID.to_string()
}

fn write_active_model_id(root: &Path, model_id: &str) -> Result<(), AppError> {
    std::fs::create_dir_all(root)?;
    let path = root.join(ACTIVE_FILE_NAME);
    let body = serde_json::to_string_pretty(&ActiveSelection {
        active_model_id: model_id.to_string(),
    })?;
    std::fs::write(path, body)?;
    Ok(())
}

fn write_manifest(dir: &Path, manifest: &DlpModelManifest) -> Result<(), AppError> {
    std::fs::create_dir_all(dir)?;
    let body = serde_json::to_string_pretty(manifest)?;
    std::fs::write(dir.join(MANIFEST_FILE_NAME), body)?;
    Ok(())
}

fn read_manifest(root: &Path, model_id: &str) -> Option<DlpModelManifest> {
    let dir = resolve_model_dir(root, model_id);
    let manifest_path = dir.join(MANIFEST_FILE_NAME);
    if let Ok(raw) = std::fs::read_to_string(&manifest_path) {
        if let Ok(mut parsed) = serde_json::from_str::<DlpModelManifest>(&raw) {
            if parsed.id2label.is_empty() && parsed.kind == DlpModelKind::TokenClassification {
                if let Some(id2l) = read_hf_id2label(&dir.join("config.json")) {
                    parsed.id2label = id2l;
                }
            }
            return Some(parsed);
        }
    }
    find_preset(model_id).map(|preset| {
        let mut m = DlpModelManifest::from_preset(preset);
        if m.kind == DlpModelKind::TokenClassification {
            if let Some(id2l) = read_hf_id2label(&dir.join("config.json")) {
                m.id2label = id2l;
            }
        }
        m
    })
}

fn runtime_lib_filename() -> Option<&'static str> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("onnxruntime.dll")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("libonnxruntime.dylib")
    } else if cfg!(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )) {
        Some("libonnxruntime.so")
    } else {
        None
    }
}

fn runtime_archive_url() -> Option<(&'static str, &'static str)> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some((
            "onnxruntime-win-x64-1.32.0.zip",
            "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/onnxruntime-win-x64-1.32.0.zip",
        ))
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some((
            "onnxruntime-osx-arm64-1.32.0.tgz",
            "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/onnxruntime-osx-arm64-1.32.0.tgz",
        ))
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some((
            "onnxruntime-linux-x64-1.32.0.tgz",
            "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/onnxruntime-linux-x64-1.32.0.tgz",
        ))
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some((
            "onnxruntime-linux-aarch64-1.32.0.tgz",
            "https://github.com/microsoft/onnxruntime/releases/download/v1.32.0/onnxruntime-linux-aarch64-1.32.0.tgz",
        ))
    } else {
        None
    }
}

fn runtime_installed(root: &Path) -> bool {
    runtime_lib_filename().is_some_and(|lib| runtime_dir(root).join(lib).is_file())
}

fn is_manifest_ready(root: &Path, manifest: &DlpModelManifest) -> bool {
    match manifest.kind {
        DlpModelKind::PresidioHttp => manifest
            .endpoint_url
            .as_deref()
            .is_some_and(|u| u.starts_with("http://") || u.starts_with("https://")),
        DlpModelKind::GlinerSpan | DlpModelKind::TokenClassification => {
            if !runtime_installed(root) {
                return false;
            }
            let dir = resolve_model_dir(root, &manifest.id);
            let Some(onnx) = manifest.onnx_file.as_deref() else {
                return false;
            };
            let Some(tok) = manifest.tokenizer_file.as_deref() else {
                return false;
            };
            if !dir.join(onnx).is_file() || !dir.join(tok).is_file() {
                return false;
            }
            if let Some(ext) = manifest.external_data_file.as_deref() {
                if !dir.join(ext).is_file() {
                    return false;
                }
            }
            true
        }
    }
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            total += dir_size(&p);
        } else if let Ok(meta) = entry.metadata() {
            total += meta.len();
        }
    }
    total
}

fn list_all_models(root: &Path, active_id: &str) -> Vec<DlpModelInfo> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // 1. Curated presets first (stable order).
    for preset in PRESETS {
        seen.insert(preset.id.to_string());
        let manifest =
            read_manifest(root, preset.id).unwrap_or_else(|| DlpModelManifest::from_preset(preset));
        let installed = is_manifest_ready(root, &manifest);
        let dir = resolve_model_dir(root, preset.id);
        let disk_bytes = if dir.is_dir() { dir_size(&dir) } else { 0 };
        out.push(DlpModelInfo {
            id: manifest.id,
            name: manifest.name,
            description: manifest.description,
            kind: manifest.kind,
            source: DlpModelSource::Preset,
            installed,
            active: preset.id == active_id,
            disk_bytes,
            approx_size_mb: Some(preset.approx_size_mb),
            languages: manifest.languages,
            threshold: manifest.threshold,
            labels: manifest.labels,
            endpoint_url: None,
            is_network: false,
        });
    }

    // 2. Custom local ONNX / Presidio HTTP models under `<root>/models/`.
    if let Ok(entries) = std::fs::read_dir(models_dir(root)) {
        let mut custom_dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        custom_dirs.sort();
        for dir in custom_dirs {
            let Some(id) = dir.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if seen.contains(id) {
                continue;
            }
            let Some(manifest) = read_manifest(root, id) else {
                continue;
            };
            let installed = is_manifest_ready(root, &manifest);
            let is_network = manifest.kind == DlpModelKind::PresidioHttp;
            out.push(DlpModelInfo {
                id: manifest.id.clone(),
                name: manifest.name,
                description: manifest.description,
                kind: manifest.kind,
                source: manifest.source,
                installed,
                active: manifest.id == active_id,
                disk_bytes: dir_size(&dir),
                approx_size_mb: None,
                languages: manifest.languages,
                threshold: manifest.threshold,
                labels: manifest.labels,
                endpoint_url: manifest.endpoint_url,
                is_network,
            });
        }
    }

    out
}

pub fn status(config_dir: &Path) -> SmartDlpStatus {
    let root = dlp_root(config_dir);
    migrate_legacy_layout_if_needed(&root);
    status_at(&root)
}

fn status_at(root: &Path) -> SmartDlpStatus {
    let supported_platform = runtime_lib_filename().is_some();
    let active_model_id = read_active_model_id(root);
    let models = list_all_models(root, &active_model_id);
    let active_info = models.iter().find(|m| m.id == active_model_id);
    let installed = active_info.is_some_and(|m| m.installed);
    let model_name = active_info
        .map(|m| {
            if m.id == DEFAULT_MODEL_ID {
                MODEL_NAME.to_string()
            } else {
                m.name.clone()
            }
        })
        .unwrap_or_else(|| MODEL_NAME.to_string());
    let loaded = engine_mutex()
        .lock()
        .map(|guard| {
            guard
                .as_ref()
                .is_some_and(|slot| slot.root_dir == root && slot.model_id == active_model_id)
        })
        .unwrap_or(false);
    let disk_bytes = if root.is_dir() { dir_size(root) } else { 0 };
    SmartDlpStatus {
        installed,
        loaded,
        model_name,
        active_model_id,
        disk_bytes,
        supported_platform,
        models,
        error: None,
    }
}

async fn ensure_onnx_runtime<F>(root: &Path, on_progress: &mut F) -> Result<(), AppError>
where
    F: FnMut(&str, u8) + Send,
{
    let Some((archive_name, archive_url)) = runtime_archive_url() else {
        return Err(AppError::Other(
            "Smart Entities ONNX runtime is not available for this CPU/OS platform".into(),
        ));
    };
    let lib_name = runtime_lib_filename()
        .ok_or_else(|| AppError::Other("Unsupported platform for ONNX runtime".into()))?;
    let rdir = runtime_dir(root);
    std::fs::create_dir_all(&rdir)?;
    let lib_dst = rdir.join(lib_name);
    if lib_dst.is_file() {
        return Ok(());
    }

    let curl = crate::mcp_registry::find_in_path("curl").ok_or_else(|| {
        AppError::Other("curl is required to download Smart Entities runtime".into())
    })?;

    on_progress("runtime", 5);
    let tmp_dir = root.join(".tmp-runtime");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir)?;
    let archive_path = tmp_dir.join(archive_name);
    curl_download(&curl, archive_url, &archive_path, 300).await?;
    on_progress("runtime", 18);

    let extract_dir = tmp_dir.join("extract");
    std::fs::create_dir_all(&extract_dir)?;
    extract_archive(&archive_path, &extract_dir).await?;

    let found = find_runtime_lib(&extract_dir, lib_name).ok_or_else(|| {
        AppError::Other(format!(
            "Could not locate {lib_name} inside onnxruntime {ORT_VERSION} archive"
        ))
    })?;
    std::fs::copy(&found, &lib_dst)?;
    if cfg!(target_os = "windows") {
        if let Some(parent) = found.parent() {
            let companion = parent.join("onnxruntime_providers_shared.dll");
            if companion.is_file() {
                let _ = std::fs::copy(&companion, rdir.join("onnxruntime_providers_shared.dll"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(())
}

/// Downloads ONNX Runtime (if missing) + the chosen preset model into `<config_dir>/dlp/models/<id>/`
/// and marks it as the active model.
pub async fn install_model<F>(
    config_dir: &Path,
    model_id: Option<&str>,
    mut on_progress: F,
) -> Result<SmartDlpStatus, AppError>
where
    F: FnMut(&str, u8) + Send,
{
    let target_id = model_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_MODEL_ID);
    let preset = find_preset(target_id)
        .ok_or_else(|| AppError::Other(format!("Unknown Smart DLP preset: {target_id}")))?;

    let root = dlp_root(config_dir);
    migrate_legacy_layout_if_needed(&root);
    let mdir = model_dir_for(&root, preset.id);
    std::fs::create_dir_all(&mdir)?;

    ensure_onnx_runtime(&root, &mut on_progress).await?;

    let curl = crate::mcp_registry::find_in_path("curl").ok_or_else(|| {
        AppError::Other("curl is required to download Smart Entities model".into())
    })?;

    for file in preset.files {
        let dst = mdir.join(file.local_name);
        if dst.is_file() {
            continue;
        }
        on_progress(file.stage, file.percent);
        let url = format!("{}/{}", preset.base_url, file.remote_rel);
        curl_download(&curl, &url, &dst, file.timeout_secs).await?;
    }

    let mut manifest = DlpModelManifest::from_preset(preset);
    if manifest.kind == DlpModelKind::TokenClassification {
        if let Some(id2l) = read_hf_id2label(&mdir.join("config.json")) {
            manifest.id2label = id2l;
        }
    }
    write_manifest(&mdir, &manifest)?;
    write_active_model_id(&root, preset.id)?;
    unload_engine();

    on_progress("done", 100);
    Ok(status(config_dir))
}

/// Switches the active Smart DLP model and unloads the cached engine so the next call loads it.
pub fn select_model(config_dir: &Path, model_id: &str) -> Result<SmartDlpStatus, AppError> {
    let root = dlp_root(config_dir);
    migrate_legacy_layout_if_needed(&root);
    let target_id = model_id.trim();
    let Some(manifest) = read_manifest(&root, target_id) else {
        return Err(AppError::Other(format!(
            "Smart DLP model not found: {target_id}"
        )));
    };
    if !is_manifest_ready(&root, &manifest) {
        return Err(AppError::Other(format!(
            "Smart DLP model '{target_id}' is not installed yet"
        )));
    }
    write_active_model_id(&root, &manifest.id)?;
    unload_engine();
    Ok(status(config_dir))
}

/// Unloads the cached engine and deletes either one specific model (keeping runtime if other ONNX
/// models remain) or the entire `<config_dir>/dlp/` directory when `model_id` is `None`.
pub fn remove_model(config_dir: &Path, model_id: Option<&str>) -> Result<SmartDlpStatus, AppError> {
    unload_engine();
    let root = dlp_root(config_dir);
    migrate_legacy_layout_if_needed(&root);

    match model_id.map(str::trim).filter(|s| !s.is_empty()) {
        None => {
            if root.exists() {
                std::fs::remove_dir_all(&root)?;
            }
        }
        Some(target_id) => {
            let dir = resolve_model_dir(&root, target_id);
            if dir.exists() {
                std::fs::remove_dir_all(&dir)?;
            }
            // If we removed the active model, switch to another installed model if any.
            let current_active = read_active_model_id(&root);
            if current_active == target_id {
                let remaining = list_all_models(&root, "");
                let next_id = remaining
                    .iter()
                    .find(|m| m.installed)
                    .map(|m| m.id.as_str())
                    .unwrap_or(DEFAULT_MODEL_ID);
                let _ = write_active_model_id(&root, next_id);
            }
            // Clean up shared ONNX runtime if no local ONNX models remain installed.
            let remaining = list_all_models(&root, &read_active_model_id(&root));
            let any_local_onnx = remaining.iter().any(|m| m.installed && !m.is_network);
            if !any_local_onnx {
                let rdir = runtime_dir(&root);
                if rdir.exists() {
                    let _ = std::fs::remove_dir_all(&rdir);
                }
            }
        }
    }

    Ok(status(config_dir))
}

/// Imports a local Hugging Face / Optimum ONNX model directory as a BYOM DLP model.
/// Ensures ONNX runtime is available (downloading it if needed) and activates the model.
pub async fn import_local_model<F>(
    config_dir: &Path,
    req: ImportLocalDlpRequest,
    mut on_progress: F,
) -> Result<SmartDlpStatus, AppError>
where
    F: FnMut(&str, u8) + Send,
{
    let src = PathBuf::from(req.source_dir.trim());
    if !src.is_dir() {
        return Err(AppError::Other(format!(
            "Model directory does not exist: {}",
            src.display()
        )));
    }

    let root = dlp_root(config_dir);
    migrate_legacy_layout_if_needed(&root);
    ensure_onnx_runtime(&root, &mut on_progress).await?;

    // Check if source already has `dlp-model.json`; otherwise auto-detect HF/Optimum layout.
    let existing_manifest = src.join(MANIFEST_FILE_NAME);
    let mut manifest = if existing_manifest.is_file() {
        let raw = std::fs::read_to_string(&existing_manifest)?;
        serde_json::from_str::<DlpModelManifest>(&raw)
            .map_err(|e| AppError::Other(format!("Invalid dlp-model.json in source folder: {e}")))?
    } else {
        autodetect_local_manifest(&src, &req)?
    };

    if let Some(id) = req.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        manifest.id = sanitize_model_id(id);
    } else {
        manifest.id = sanitize_model_id(&manifest.id);
    }
    if find_preset(&manifest.id).is_some() {
        manifest.id = format!("custom-{}", manifest.id);
    }
    if let Some(name) = req.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        manifest.name = name.to_string();
    }
    if let Some(kind) = req.kind {
        manifest.kind = kind;
    }
    if let Some(threshold) = req.threshold {
        manifest.threshold = threshold.clamp(0.05, 0.99);
    }
    if let Some(labels) = req.labels {
        if !labels.is_empty() {
            manifest.labels = labels;
        }
    }
    manifest.source = DlpModelSource::Local;

    let dst = model_dir_for(&root, &manifest.id);
    if dst.exists() {
        std::fs::remove_dir_all(&dst)?;
    }
    std::fs::create_dir_all(&dst)?;

    on_progress("model", 60);
    copy_model_files(&src, &dst, &manifest)?;

    if manifest.kind == DlpModelKind::TokenClassification && manifest.id2label.is_empty() {
        if let Some(id2l) = read_hf_id2label(&dst.join("config.json")) {
            manifest.id2label = id2l;
        }
        if manifest.id2label.is_empty() {
            return Err(AppError::Other(
                "Token-classification model requires id2label in config.json or dlp-model.json"
                    .into(),
            ));
        }
    }

    write_manifest(&dst, &manifest)?;
    write_active_model_id(&root, &manifest.id)?;
    unload_engine();
    on_progress("done", 100);
    Ok(status(config_dir))
}

/// Registers or updates a Microsoft Presidio-compatible HTTP `/analyze` endpoint as a BYOM model.
pub fn save_presidio_endpoint(
    config_dir: &Path,
    req: SavePresidioEndpointRequest,
) -> Result<SmartDlpStatus, AppError> {
    let url = req.endpoint_url.trim().to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(AppError::Other(
            "Presidio endpoint URL must start with http:// or https://".into(),
        ));
    }
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::Other("Endpoint name cannot be empty".into()));
    }

    let mut id = req
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(sanitize_model_id)
        .unwrap_or_else(|| sanitize_model_id(name));
    if find_preset(&id).is_some() {
        id = format!("http-{id}");
    }

    let labels = req.labels.unwrap_or_default();
    let language = req
        .language
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("ru")
        .to_string();
    let manifest = DlpModelManifest {
        id: id.clone(),
        name: name.to_string(),
        description: format!("Presidio HTTP endpoint ({url})"),
        kind: DlpModelKind::PresidioHttp,
        source: DlpModelSource::Http,
        onnx_file: None,
        external_data_file: None,
        tokenizer_file: None,
        threshold: req.threshold.unwrap_or(0.5).clamp(0.05, 0.99),
        max_words_per_chunk: DEFAULT_MAX_WORDS_PER_CHUNK,
        max_width: DEFAULT_MAX_WIDTH,
        languages: vec![language.clone()],
        labels,
        id2label: BTreeMap::new(),
        ent_token_id: None,
        sep_token_id: None,
        cls_token_id: None,
        eos_token_id: None,
        endpoint_url: Some(url),
        auth_header: req
            .auth_header
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty()),
        language: Some(language),
        timeout_ms: Some(
            req.timeout_ms
                .unwrap_or(DEFAULT_HTTP_TIMEOUT_MS)
                .clamp(500, 60_000),
        ),
    };

    let root = dlp_root(config_dir);
    migrate_legacy_layout_if_needed(&root);
    let dst = model_dir_for(&root, &id);
    write_manifest(&dst, &manifest)?;
    write_active_model_id(&root, &id)?;
    unload_engine();
    Ok(status(config_dir))
}

fn autodetect_local_manifest(
    src: &Path,
    req: &ImportLocalDlpRequest,
) -> Result<DlpModelManifest, AppError> {
    let onnx_rel = find_onnx_file(src).ok_or_else(|| {
        AppError::Other(
            "No .onnx model file found in folder (checked root and onnx/ subfolder)".into(),
        )
    })?;
    let onnx_name = onnx_rel
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| AppError::Other("Invalid .onnx filename".into()))?
        .to_string();

    let ext_candidate = format!("{onnx_name}_data");
    let external_data_file = onnx_rel
        .parent()
        .map(|p| p.join(&ext_candidate))
        .filter(|p| p.is_file())
        .map(|_| ext_candidate);

    if !src.join("tokenizer.json").is_file() {
        return Err(AppError::Other(
            "Missing tokenizer.json in model folder".into(),
        ));
    }

    let hf_config_path = src.join("config.json");
    let id2label = read_hf_id2label(&hf_config_path).unwrap_or_default();
    let is_gliner = src.join("gliner_config.json").is_file()
        || (id2label.is_empty() && req.kind != Some(DlpModelKind::TokenClassification));

    let kind = req.kind.unwrap_or(if is_gliner {
        DlpModelKind::GlinerSpan
    } else {
        DlpModelKind::TokenClassification
    });

    let folder_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("custom-dlp");

    let mut labels = BTreeMap::new();
    match kind {
        DlpModelKind::GlinerSpan => {
            for &(k, v) in &DEFAULT_GLINER_LABELS {
                labels.insert(k.to_string(), v.to_string());
            }
        }
        DlpModelKind::TokenClassification => {
            for raw_tag in id2label.values() {
                if raw_tag == "O" {
                    continue;
                }
                let base = strip_bio_prefix(raw_tag);
                labels
                    .entry(base.to_string())
                    .or_insert_with(|| normalize_default_bio_label(base));
            }
        }
        DlpModelKind::PresidioHttp => {}
    }

    Ok(DlpModelManifest {
        id: sanitize_model_id(folder_name),
        name: folder_name.to_string(),
        description: format!("Local ONNX BYOM ({})", folder_name),
        kind,
        source: DlpModelSource::Local,
        onnx_file: Some(onnx_name),
        external_data_file,
        tokenizer_file: Some("tokenizer.json".to_string()),
        threshold: req.threshold.unwrap_or(DEFAULT_THRESHOLD),
        max_words_per_chunk: DEFAULT_MAX_WORDS_PER_CHUNK,
        max_width: DEFAULT_MAX_WIDTH,
        languages: vec!["custom".to_string()],
        labels,
        id2label,
        ent_token_id: None,
        sep_token_id: None,
        cls_token_id: None,
        eos_token_id: None,
        endpoint_url: None,
        auth_header: None,
        language: None,
        timeout_ms: None,
    })
}

fn find_onnx_file(dir: &Path) -> Option<PathBuf> {
    for candidate_dir in [dir.to_path_buf(), dir.join("onnx")] {
        if let Ok(entries) = std::fs::read_dir(&candidate_dir) {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("onnx"))
                .collect();
            files.sort();
            if let Some(first) = files.into_iter().next() {
                return Some(first);
            }
        }
    }
    None
}

fn copy_model_files(src: &Path, dst: &Path, manifest: &DlpModelManifest) -> Result<(), AppError> {
    let find_in_src = |name: &str| -> Option<PathBuf> {
        let direct = src.join(name);
        if direct.is_file() {
            return Some(direct);
        }
        let nested = src.join("onnx").join(name);
        if nested.is_file() {
            return Some(nested);
        }
        None
    };

    if let Some(onnx) = manifest.onnx_file.as_deref() {
        let from = find_in_src(onnx)
            .ok_or_else(|| AppError::Other(format!("ONNX file not found: {onnx}")))?;
        std::fs::copy(&from, dst.join(onnx))?;
    }
    if let Some(ext) = manifest.external_data_file.as_deref() {
        let from = find_in_src(ext)
            .ok_or_else(|| AppError::Other(format!("External weights file not found: {ext}")))?;
        std::fs::copy(&from, dst.join(ext))?;
    }
    if let Some(tok) = manifest.tokenizer_file.as_deref() {
        let from = find_in_src(tok)
            .ok_or_else(|| AppError::Other(format!("Tokenizer file not found: {tok}")))?;
        std::fs::copy(&from, dst.join(tok))?;
    }
    for optional in ["config.json", "gliner_config.json", "tokenizer_config.json"] {
        let from = src.join(optional);
        if from.is_file() {
            let _ = std::fs::copy(&from, dst.join(optional));
        }
    }
    Ok(())
}

fn read_hf_id2label(path: &Path) -> Option<BTreeMap<usize, String>> {
    let raw = std::fs::read_to_string(path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let obj = json.get("id2label")?.as_object()?;
    let mut map = BTreeMap::new();
    for (k, v) in obj {
        if let (Ok(idx), Some(label)) = (k.parse::<usize>(), v.as_str()) {
            map.insert(idx, label.to_string());
        }
    }
    if map.is_empty() {
        None
    } else {
        Some(map)
    }
}

fn strip_bio_prefix(tag: &str) -> &str {
    tag.strip_prefix("B-")
        .or_else(|| tag.strip_prefix("I-"))
        .or_else(|| tag.strip_prefix("S-"))
        .or_else(|| tag.strip_prefix("E-"))
        .unwrap_or(tag)
}

fn normalize_default_bio_label(base: &str) -> String {
    match base.to_ascii_uppercase().as_str() {
        "PER" | "PERSON" => "PERSON".to_string(),
        "ORG" | "ORGANIZATION" | "MEDIA" => "ORG".to_string(),
        "LOC" | "LOCATION" | "GPE" | "GEOPOLIT" => "LOC".to_string(),
        other => other.to_string(),
    }
}

fn hide_console(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    #[cfg(not(windows))]
    let _ = cmd;
}

fn hide_console_std(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

async fn curl_download(
    curl: &Path,
    url: &str,
    dst: &Path,
    timeout_secs: u64,
) -> Result<(), AppError> {
    let part = dst.with_extension(format!(
        "{}.part",
        dst.extension().and_then(|e| e.to_str()).unwrap_or("bin")
    ));
    let mut cmd = tokio::process::Command::new(curl);
    hide_console(&mut cmd);
    cmd.args([
        "-fSL",
        "-C",
        "-",
        "--retry",
        "2",
        "--connect-timeout",
        "20",
        "--max-time",
        &timeout_secs.to_string(),
        "-o",
    ])
    .arg(&part)
    .arg(url);
    let output = cmd
        .output()
        .await
        .map_err(|err| AppError::Other(format!("Failed to launch curl for {url}: {err}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Other(format!(
            "Download failed ({url}): {}",
            stderr.trim()
        )));
    }
    std::fs::rename(&part, dst)?;
    Ok(())
}

async fn extract_archive(archive: &Path, dest: &Path) -> Result<(), AppError> {
    let tar_bin = if cfg!(target_os = "windows") {
        PathBuf::from("tar.exe")
    } else {
        PathBuf::from("tar")
    };
    let mut cmd = tokio::process::Command::new(tar_bin);
    hide_console(&mut cmd);
    cmd.arg("-xf").arg(archive).arg("-C").arg(dest);
    let output = cmd
        .output()
        .await
        .map_err(|err| AppError::Other(format!("Failed to extract ONNX runtime archive: {err}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Other(format!(
            "Failed to unpack ONNX runtime archive: {}",
            stderr.trim()
        )));
    }
    Ok(())
}

fn find_runtime_lib(dir: &Path, expected_name: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_runtime_lib(&path, expected_name) {
                return Some(found);
            }
        } else if path.is_file() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name == expected_name
                || (expected_name == "libonnxruntime.dylib"
                    && name.starts_with("libonnxruntime.")
                    && name.ends_with(".dylib"))
                || (expected_name == "libonnxruntime.so" && name.starts_with("libonnxruntime.so."))
            {
                return Some(path);
            }
        }
    }
    None
}

fn build_detector(
    root: &Path,
    manifest: &DlpModelManifest,
) -> Result<Box<dyn SpanDetector>, AppError> {
    match manifest.kind {
        DlpModelKind::PresidioHttp => {
            let endpoint_url = manifest
                .endpoint_url
                .clone()
                .ok_or_else(|| AppError::Other("Presidio endpoint URL is missing".into()))?;
            Ok(Box::new(PresidioHttpDetector {
                endpoint_url,
                auth_header: manifest.auth_header.clone(),
                language: manifest
                    .language
                    .clone()
                    .unwrap_or_else(|| "ru".to_string()),
                threshold: manifest.threshold,
                timeout_ms: manifest.timeout_ms.unwrap_or(DEFAULT_HTTP_TIMEOUT_MS),
                label_map: manifest.labels.clone(),
            }))
        }
        DlpModelKind::GlinerSpan => {
            let lib_name = runtime_lib_filename()
                .ok_or_else(|| AppError::Other("Unsupported platform for ONNX runtime".into()))?;
            let lib_path = runtime_dir(root).join(lib_name);
            let dir = resolve_model_dir(root, &manifest.id);
            let onnx_path = dir.join(
                manifest
                    .onnx_file
                    .as_deref()
                    .ok_or_else(|| AppError::Other("Missing onnxFile in manifest".into()))?,
            );
            let tok_path = dir.join(
                manifest
                    .tokenizer_file
                    .as_deref()
                    .ok_or_else(|| AppError::Other("Missing tokenizerFile in manifest".into()))?,
            );

            let env = ort::init_from(&lib_path)
                .map_err(|e| AppError::Other(format!("Failed to load ONNX runtime: {e}")))?
                .build()
                .map_err(|e| AppError::Other(format!("Failed to initialize ONNX runtime: {e}")))?;
            let session = Session::builder(&env)
                .map_err(|e| AppError::Other(format!("ONNX session builder failed: {e}")))?
                .commit_from_file(&onnx_path)
                .map_err(|e| AppError::Other(format!("Failed to load GLiNER ONNX model: {e}")))?;
            let tokenizer = Tokenizer::from_file(&tok_path)
                .map_err(|e| AppError::Other(format!("Failed to load GLiNER tokenizer: {e}")))?;

            let ent_token_id = manifest
                .ent_token_id
                .or_else(|| tokenizer.token_to_id("<<ENT>>").map(i64::from))
                .unwrap_or(DEFAULT_ENT_TOKEN_ID);
            let sep_token_id = manifest
                .sep_token_id
                .or_else(|| tokenizer.token_to_id("<<SEP>>").map(i64::from))
                .unwrap_or(DEFAULT_SEP_TOKEN_ID);
            let cls_token_id = manifest
                .cls_token_id
                .or_else(|| {
                    tokenizer
                        .token_to_id("[CLS]")
                        .or_else(|| tokenizer.token_to_id("<s>"))
                        .map(i64::from)
                })
                .unwrap_or(DEFAULT_CLS_TOKEN_ID);
            let eos_token_id = manifest
                .eos_token_id
                .or_else(|| {
                    tokenizer
                        .token_to_id("[SEP]")
                        .or_else(|| tokenizer.token_to_id("</s>"))
                        .map(i64::from)
                })
                .unwrap_or(DEFAULT_EOS_TOKEN_ID);

            let mut label_tokens = Vec::with_capacity(manifest.labels.len());
            for (label_text, category) in &manifest.labels {
                let enc = tokenizer
                    .encode(label_text.as_str(), false)
                    .map_err(|e| AppError::Other(format!("Tokenizer encode label failed: {e}")))?;
                label_tokens.push((
                    enc.get_ids().iter().map(|&id| id as i64).collect(),
                    category.clone(),
                ));
            }

            Ok(Box::new(GlinerSpanDetector {
                _env: env,
                session,
                tokenizer,
                label_tokens,
                threshold: manifest.threshold,
                max_words_per_chunk: manifest.max_words_per_chunk.max(16),
                max_width: manifest.max_width.max(1),
                ent_token_id,
                sep_token_id,
                cls_token_id,
                eos_token_id,
            }))
        }
        DlpModelKind::TokenClassification => {
            let lib_name = runtime_lib_filename()
                .ok_or_else(|| AppError::Other("Unsupported platform for ONNX runtime".into()))?;
            let lib_path = runtime_dir(root).join(lib_name);
            let dir = resolve_model_dir(root, &manifest.id);
            let onnx_path = dir.join(
                manifest
                    .onnx_file
                    .as_deref()
                    .ok_or_else(|| AppError::Other("Missing onnxFile in manifest".into()))?,
            );
            let tok_path = dir.join(
                manifest
                    .tokenizer_file
                    .as_deref()
                    .ok_or_else(|| AppError::Other("Missing tokenizerFile in manifest".into()))?,
            );

            let env = ort::init_from(&lib_path)
                .map_err(|e| AppError::Other(format!("Failed to load ONNX runtime: {e}")))?
                .build()
                .map_err(|e| AppError::Other(format!("Failed to initialize ONNX runtime: {e}")))?;
            let session = Session::builder(&env)
                .map_err(|e| AppError::Other(format!("ONNX session builder failed: {e}")))?
                .commit_from_file(&onnx_path)
                .map_err(|e| {
                    AppError::Other(format!("Failed to load token-classification ONNX: {e}"))
                })?;
            let expects_token_type_ids = session
                .inputs()
                .iter()
                .any(|inp| inp.name() == "token_type_ids");
            let tokenizer = Tokenizer::from_file(&tok_path)
                .map_err(|e| AppError::Other(format!("Failed to load tokenizer: {e}")))?;

            let id2label = if !manifest.id2label.is_empty() {
                manifest.id2label.clone()
            } else {
                read_hf_id2label(&dir.join("config.json")).ok_or_else(|| {
                    AppError::Other(
                        "Missing id2label mapping for token-classification model".into(),
                    )
                })?
            };

            Ok(Box::new(TokenClassificationDetector {
                _env: env,
                session,
                tokenizer,
                id2label,
                label_map: manifest.labels.clone(),
                threshold: manifest.threshold,
                expects_token_type_ids,
            }))
        }
    }
}

fn ensure_loaded(config_dir: &Path) -> Result<bool, AppError> {
    let root = dlp_root(config_dir);
    migrate_legacy_layout_if_needed(&root);
    let active_id = read_active_model_id(&root);
    let Some(manifest) = read_manifest(&root, &active_id) else {
        return Ok(false);
    };
    if !is_manifest_ready(&root, &manifest) {
        return Ok(false);
    }

    let mut guard = engine_mutex()
        .lock()
        .map_err(|_| AppError::Other("Smart DLP engine mutex poisoned".into()))?;
    if guard
        .as_ref()
        .is_some_and(|slot| slot.root_dir == root && slot.model_id == active_id)
    {
        return Ok(true);
    }

    let detector = build_detector(&root, &manifest)?;
    *guard = Some(EngineSlot {
        root_dir: root,
        model_id: active_id,
        detector,
    });
    Ok(true)
}

/// Runs the active Smart DLP detector on a prose slice if installed.
/// Returns byte spans relative to `text`. Never panics; returns an empty vec
/// if the active model is not installed.
pub fn detect_entities(config_dir: &Path, text: &str) -> Result<Vec<DetectedSpan>, AppError> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    if !ensure_loaded(config_dir)? {
        return Ok(Vec::new());
    }

    let mut guard = engine_mutex()
        .lock()
        .map_err(|_| AppError::Other("Smart DLP engine mutex poisoned".into()))?;
    let Some(slot) = guard.as_mut() else {
        return Ok(Vec::new());
    };
    slot.detector.detect(text)
}

/// Dry-runs a specific (or active) Smart DLP model on sample text and returns
/// masked preview + detected spans + latency.
pub fn test_model(
    config_dir: &Path,
    model_id: Option<&str>,
    sample_text: &str,
) -> Result<DlpTestResult, AppError> {
    let root = dlp_root(config_dir);
    migrate_legacy_layout_if_needed(&root);
    let target_id = model_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| read_active_model_id(&root));
    let Some(manifest) = read_manifest(&root, &target_id) else {
        return Err(AppError::Other(format!(
            "Smart DLP model not found: {target_id}"
        )));
    };
    if !is_manifest_ready(&root, &manifest) {
        return Err(AppError::Other(format!(
            "Smart DLP model '{target_id}' is not installed"
        )));
    }

    let started = Instant::now();
    let active_id = read_active_model_id(&root);
    let raw_spans = if target_id == active_id {
        detect_entities(config_dir, sample_text)?
    } else {
        let mut detector = build_detector(&root, &manifest)?;
        detector.detect(sample_text)?
    };
    let elapsed_ms = started.elapsed().as_millis() as u64;

    let mut vault = SessionVault::from_entries("dlp-test", &[]);
    let policy = MaskingPolicy {
        reversible: true,
        smart_entities: true,
        ..MaskingPolicy::default()
    };
    let cloned_spans = raw_spans.clone();
    let outcome = masking::mask_with_vault(
        sample_text,
        &policy,
        &mut vault,
        Some(move |slice: &str| {
            if slice == sample_text {
                cloned_spans.clone()
            } else {
                // Re-index spans that fall inside this prose slice.
                let Some(offset) = sample_text.find(slice) else {
                    return Vec::new();
                };
                cloned_spans
                    .iter()
                    .filter(|s| s.start >= offset && s.end <= offset + slice.len())
                    .map(|s| DetectedSpan {
                        start: s.start - offset,
                        end: s.end - offset,
                        category: s.category.clone(),
                        source: s.source,
                    })
                    .collect()
            }
        }),
    );

    let spans = raw_spans
        .into_iter()
        .filter(|s| {
            s.start < s.end
                && s.end <= sample_text.len()
                && sample_text.is_char_boundary(s.start)
                && sample_text.is_char_boundary(s.end)
        })
        .map(|s| DlpTestSpan {
            start: s.start,
            end: s.end,
            text: sample_text[s.start..s.end].to_string(),
            category: s.category,
        })
        .collect();

    Ok(DlpTestResult {
        model_id: target_id,
        masked_text: outcome.text,
        spans,
        elapsed_ms,
    })
}

/// Dry-runs the full active DLP profile (built-in + corporate + project packs,
/// plus active Smart DLP NER if installed and enabled) on sample text.
/// Works even when no local ONNX NER model is installed.
pub fn test_profile(
    config_dir: &Path,
    policy: &MaskingPolicy,
    project_folders: &[String],
    sample_text: &str,
) -> Result<DlpTestResult, AppError> {
    let started = Instant::now();
    let profile =
        crate::dlp_packs::compile_for_context(config_dir, &policy.enabled_packs, project_folders);
    let st = status(config_dir);
    let run_ner = policy.smart_entities && st.installed;
    let model_id = if run_ner && !st.active_model_id.is_empty() {
        st.active_model_id
    } else {
        "dlp-packs".to_string()
    };

    let mut test_policy = policy.clone();
    test_policy.reversible = true;

    let mut preview_spans: Vec<DlpTestSpan> = Vec::new();
    for hit in profile.find_rule_matches(sample_text) {
        if hit.start < hit.end
            && hit.end <= sample_text.len()
            && sample_text.is_char_boundary(hit.start)
            && sample_text.is_char_boundary(hit.end)
        {
            preview_spans.push(DlpTestSpan {
                start: hit.start,
                end: hit.end,
                text: sample_text[hit.start..hit.end].to_string(),
                category: hit.category,
            });
        }
    }

    let raw_ner = if run_ner {
        detect_entities(config_dir, sample_text)?
    } else {
        Vec::new()
    };
    let processed_prose = profile.postprocess_ner_spans(sample_text, raw_ner.clone());
    for s in &processed_prose {
        if s.start < s.end
            && s.end <= sample_text.len()
            && sample_text.is_char_boundary(s.start)
            && sample_text.is_char_boundary(s.end)
            && !preview_spans
                .iter()
                .any(|p| !(s.end <= p.start || s.start >= p.end))
        {
            preview_spans.push(DlpTestSpan {
                start: s.start,
                end: s.end,
                text: sample_text[s.start..s.end].to_string(),
                category: s.category.clone(),
            });
        }
    }
    preview_spans.sort_by_key(|s| s.start);

    let mut vault = SessionVault::from_entries("dlp-profile-test", &[]);
    let outcome = if run_ner {
        let cloned_ner = raw_ner;
        masking::mask_with_vault_profile(
            sample_text,
            &test_policy,
            &mut vault,
            &profile,
            Some(move |slice: &str| {
                if slice == sample_text {
                    cloned_ner.clone()
                } else {
                    let Some(offset) = sample_text.find(slice) else {
                        return Vec::new();
                    };
                    cloned_ner
                        .iter()
                        .filter(|s| s.start >= offset && s.end <= offset + slice.len())
                        .map(|s| DetectedSpan {
                            start: s.start - offset,
                            end: s.end - offset,
                            category: s.category.clone(),
                            source: s.source,
                        })
                        .collect()
                }
            }),
        )
    } else {
        masking::mask_with_vault_profile::<fn(&str) -> Vec<DetectedSpan>>(
            sample_text,
            &test_policy,
            &mut vault,
            &profile,
            None,
        )
    };

    Ok(DlpTestResult {
        model_id,
        masked_text: outcome.text,
        spans: preview_spans,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

struct WordSlice<'a> {
    text: &'a str,
    start: usize,
    end: usize,
}

fn word_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"[\p{L}\p{N}]+(?:[-_][\p{L}\p{N}]+)*|\S").expect("word splitter regex")
    })
}

fn split_words(text: &str) -> Vec<WordSlice<'_>> {
    word_regex()
        .find_iter(text)
        .map(|m| WordSlice {
            text: m.as_str(),
            start: m.start(),
            end: m.end(),
        })
        .collect()
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

impl SpanDetector for GlinerSpanDetector {
    fn detect(&mut self, text: &str) -> Result<Vec<DetectedSpan>, AppError> {
        let words = split_words(text);
        if words.is_empty() || self.label_tokens.is_empty() {
            return Ok(Vec::new());
        }
        let mut all_spans = Vec::new();
        let mut start_word = 0usize;
        while start_word < words.len() {
            let end_word = (start_word + self.max_words_per_chunk).min(words.len());
            let chunk = &words[start_word..end_word];
            let mut chunk_spans = self.run_chunk(chunk)?;
            all_spans.append(&mut chunk_spans);
            start_word = end_word;
        }
        Ok(all_spans)
    }
}

impl GlinerSpanDetector {
    fn run_chunk(&mut self, words: &[WordSlice<'_>]) -> Result<Vec<DetectedSpan>, AppError> {
        let mut input_ids: Vec<i64> = Vec::with_capacity(words.len() * 2 + 32);
        let mut words_mask: Vec<i64> = Vec::with_capacity(words.len() * 2 + 32);

        input_ids.push(self.cls_token_id);
        words_mask.push(0);

        for (tokens, _) in &self.label_tokens {
            input_ids.push(self.ent_token_id);
            words_mask.push(0);
            for &id in tokens {
                input_ids.push(id);
                words_mask.push(0);
            }
        }
        input_ids.push(self.sep_token_id);
        words_mask.push(0);

        for (idx, word) in words.iter().enumerate() {
            let enc = self
                .tokenizer
                .encode(word.text, false)
                .map_err(|e| AppError::Other(format!("Tokenizer failed: {e}")))?;
            let ids = enc.get_ids();
            for (j, &id) in ids.iter().enumerate() {
                input_ids.push(id as i64);
                words_mask.push(if j == 0 { (idx + 1) as i64 } else { 0 });
            }
        }
        input_ids.push(self.eos_token_id);
        words_mask.push(0);

        let seq_len = input_ids.len();
        let num_words = words.len();
        let num_spans = num_words * self.max_width;

        let mut span_idx = vec![0i64; num_spans * 2];
        let mut span_mask = vec![false; num_spans];
        for i in 0..num_words {
            for w in 0..self.max_width {
                let flat = i * self.max_width + w;
                if i + w < num_words {
                    span_idx[flat * 2] = i as i64;
                    span_idx[flat * 2 + 1] = (i + w) as i64;
                    span_mask[flat] = true;
                }
            }
        }

        let attention_mask = vec![1i64; seq_len];

        let t_input_ids = Tensor::from_array(([1usize, seq_len], input_ids))
            .map_err(|e| AppError::Other(format!("ONNX tensor input_ids: {e}")))?;
        let t_attention = Tensor::from_array(([1usize, seq_len], attention_mask))
            .map_err(|e| AppError::Other(format!("ONNX tensor attention_mask: {e}")))?;
        let t_words_mask = Tensor::from_array(([1usize, seq_len], words_mask))
            .map_err(|e| AppError::Other(format!("ONNX tensor words_mask: {e}")))?;
        let t_lengths = Tensor::from_array(([1usize, 1usize], vec![num_words as i64]))
            .map_err(|e| AppError::Other(format!("ONNX tensor text_lengths: {e}")))?;
        let t_span_idx = Tensor::from_array(([1usize, num_spans, 2usize], span_idx))
            .map_err(|e| AppError::Other(format!("ONNX tensor span_idx: {e}")))?;
        let t_span_mask = Tensor::from_array(([1usize, num_spans], span_mask))
            .map_err(|e| AppError::Other(format!("ONNX tensor span_mask: {e}")))?;

        let outputs = self
            .session
            .run(ort::inputs![
                "input_ids" => t_input_ids,
                "attention_mask" => t_attention,
                "words_mask" => t_words_mask,
                "text_lengths" => t_lengths,
                "span_idx" => t_span_idx,
                "span_mask" => t_span_mask,
            ])
            .map_err(|e| AppError::Other(format!("GLiNER inference failed: {e}")))?;

        let (shape, data) = outputs["logits"]
            .try_extract_tensor::<f32>()
            .map_err(|e| AppError::Other(format!("Failed to extract GLiNER logits: {e}")))?;

        if shape.len() != 4 {
            return Err(AppError::Other(format!(
                "Unexpected GLiNER logits rank: {}",
                shape.len()
            )));
        }
        let dim_w = shape[1] as usize;
        let dim_span = shape[2] as usize;
        let dim_cls = shape[3] as usize;

        struct Candidate {
            start: usize,
            end: usize,
            category: String,
            score: f32,
        }

        let mut candidates: Vec<Candidate> = Vec::new();
        for i in 0..dim_w.min(num_words) {
            for w in 0..dim_span {
                if i + w >= num_words {
                    continue;
                }
                for (c, (_, category)) in self
                    .label_tokens
                    .iter()
                    .enumerate()
                    .take(dim_cls.min(self.label_tokens.len()))
                {
                    let offset = (i * dim_span + w) * dim_cls + c;
                    let score = sigmoid(data[offset]);
                    if score >= self.threshold {
                        candidates.push(Candidate {
                            start: words[i].start,
                            end: words[i + w].end,
                            category: category.clone(),
                            score,
                        });
                    }
                }
            }
        }

        candidates.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| (b.end - b.start).cmp(&(a.end - a.start)))
        });

        let mut selected: Vec<DetectedSpan> = Vec::new();
        for cand in candidates {
            let overlaps = selected
                .iter()
                .any(|s| !(cand.end <= s.start || cand.start >= s.end));
            if !overlaps {
                selected.push(DetectedSpan {
                    start: cand.start,
                    end: cand.end,
                    category: cand.category,
                    source: "ner",
                });
            }
        }
        selected.sort_by_key(|s| s.start);
        Ok(selected)
    }
}

impl SpanDetector for TokenClassificationDetector {
    fn detect(&mut self, text: &str) -> Result<Vec<DetectedSpan>, AppError> {
        let words = split_words(text);
        if words.is_empty() {
            return Ok(Vec::new());
        }
        // Chunk by word groups so long documents stay within BERT/RoBERTa sequence limits.
        let mut all_spans = Vec::new();
        let mut idx = 0usize;
        while idx < words.len() {
            let end_idx = (idx + DEFAULT_MAX_WORDS_PER_CHUNK).min(words.len());
            let byte_start = words[idx].start;
            let byte_end = words[end_idx - 1].end;
            let slice = &text[byte_start..byte_end];
            let mut spans = self.run_slice(slice, byte_start)?;
            all_spans.append(&mut spans);
            idx = end_idx;
        }
        Ok(all_spans)
    }
}

impl TokenClassificationDetector {
    fn run_slice(
        &mut self,
        slice: &str,
        base_offset: usize,
    ) -> Result<Vec<DetectedSpan>, AppError> {
        let enc = self
            .tokenizer
            .encode(slice, true)
            .map_err(|e| AppError::Other(format!("Tokenizer failed: {e}")))?;

        let raw_ids = enc.get_ids();
        let raw_mask = enc.get_attention_mask();
        let raw_offsets = enc.get_offsets();
        let seq_len = raw_ids.len().min(DEFAULT_TOKEN_CLASS_MAX_SEQ);
        if seq_len == 0 {
            return Ok(Vec::new());
        }

        let input_ids: Vec<i64> = raw_ids[..seq_len].iter().map(|&id| id as i64).collect();
        let attention_mask: Vec<i64> = raw_mask[..seq_len].iter().map(|&m| m as i64).collect();

        let t_input_ids = Tensor::from_array(([1usize, seq_len], input_ids))
            .map_err(|e| AppError::Other(format!("ONNX tensor input_ids: {e}")))?;
        let t_attention = Tensor::from_array(([1usize, seq_len], attention_mask))
            .map_err(|e| AppError::Other(format!("ONNX tensor attention_mask: {e}")))?;

        let outputs = if self.expects_token_type_ids {
            let t_type_ids = Tensor::from_array(([1usize, seq_len], vec![0i64; seq_len]))
                .map_err(|e| AppError::Other(format!("ONNX tensor token_type_ids: {e}")))?;
            self.session
                .run(ort::inputs![
                    "input_ids" => t_input_ids,
                    "attention_mask" => t_attention,
                    "token_type_ids" => t_type_ids,
                ])
                .map_err(|e| {
                    AppError::Other(format!("Token-classification inference failed: {e}"))
                })?
        } else {
            self.session
                .run(ort::inputs![
                    "input_ids" => t_input_ids,
                    "attention_mask" => t_attention,
                ])
                .map_err(|e| {
                    AppError::Other(format!("Token-classification inference failed: {e}"))
                })?
        };

        let (shape, data) = outputs["logits"]
            .try_extract_tensor::<f32>()
            .map_err(|e| AppError::Other(format!("Failed to extract NER logits: {e}")))?;

        if shape.len() != 3 {
            return Err(AppError::Other(format!(
                "Unexpected token-classification logits rank: {}",
                shape.len()
            )));
        }
        let dim_seq = (shape[1] as usize).min(seq_len);
        let dim_cls = shape[2] as usize;

        Ok(decode_bio_spans(
            data,
            dim_seq,
            dim_cls,
            &raw_offsets[..dim_seq],
            base_offset,
            &self.id2label,
            &self.label_map,
            self.threshold,
        ))
    }
}

/// Decodes BIO/IOB2 token-classification logits `[1, dim_seq, dim_cls]` into byte-offset spans.
#[allow(clippy::too_many_arguments)]
fn decode_bio_spans(
    logits: &[f32],
    dim_seq: usize,
    dim_cls: usize,
    offsets: &[(usize, usize)],
    base_offset: usize,
    id2label: &BTreeMap<usize, String>,
    label_map: &BTreeMap<String, String>,
    threshold: f32,
) -> Vec<DetectedSpan> {
    struct ActiveSpan {
        start: usize,
        end: usize,
        base_tag: String,
        score_sum: f32,
        token_count: usize,
    }

    let mut results = Vec::new();
    let mut current: Option<ActiveSpan> = None;

    let flush = |cur: &mut Option<ActiveSpan>, out: &mut Vec<DetectedSpan>| {
        if let Some(span) = cur.take() {
            let avg_score = span.score_sum / (span.token_count.max(1) as f32);
            if avg_score >= threshold && span.start < span.end {
                let mapped = if label_map.is_empty() {
                    Some(normalize_default_bio_label(&span.base_tag))
                } else {
                    label_map.get(&span.base_tag).cloned()
                };
                if let Some(category) = mapped {
                    out.push(DetectedSpan {
                        start: base_offset + span.start,
                        end: base_offset + span.end,
                        category,
                        source: "ner",
                    });
                }
            }
        }
    };

    for t in 0..dim_seq {
        let (tok_start, tok_end) = offsets[t];
        if tok_start >= tok_end {
            // Special token ([CLS], [SEP], pad) breaks any open entity.
            flush(&mut current, &mut results);
            continue;
        }
        let row = &logits[t * dim_cls..(t + 1) * dim_cls];
        let (best_cls, best_prob) = softmax_argmax(row);
        let raw_tag = id2label.get(&best_cls).map(String::as_str).unwrap_or("O");

        if raw_tag == "O" {
            flush(&mut current, &mut results);
            continue;
        }

        let is_begin = raw_tag.starts_with("B-") || raw_tag.starts_with("S-");
        let base_tag = strip_bio_prefix(raw_tag);

        let can_extend = !is_begin
            && current
                .as_ref()
                .is_some_and(|c| c.base_tag == base_tag && tok_start <= c.end + 2);

        if can_extend {
            if let Some(cur) = current.as_mut() {
                cur.end = cur.end.max(tok_end);
                cur.score_sum += best_prob;
                cur.token_count += 1;
            }
        } else {
            flush(&mut current, &mut results);
            current = Some(ActiveSpan {
                start: tok_start,
                end: tok_end,
                base_tag: base_tag.to_string(),
                score_sum: best_prob,
                token_count: 1,
            });
        }
    }
    flush(&mut current, &mut results);
    results
}

fn softmax_argmax(logits: &[f32]) -> (usize, f32) {
    if logits.is_empty() {
        return (0, 0.0);
    }
    let mut max_idx = 0usize;
    let mut max_val = f32::NEG_INFINITY;
    for (i, &v) in logits.iter().enumerate() {
        if v > max_val {
            max_val = v;
            max_idx = i;
        }
    }
    let mut denom = 0.0f32;
    for &v in logits {
        denom += (v - max_val).exp();
    }
    let prob = if denom > 0.0 { 1.0 / denom } else { 0.0 };
    (max_idx, prob)
}

#[derive(Debug, Deserialize)]
struct PresidioEntity {
    entity_type: String,
    start: usize,
    end: usize,
    score: f32,
}

impl SpanDetector for PresidioHttpDetector {
    fn detect(&mut self, text: &str) -> Result<Vec<DetectedSpan>, AppError> {
        let curl = crate::mcp_registry::find_in_path("curl").ok_or_else(|| {
            AppError::Other("curl is required for Presidio HTTP DLP endpoint".into())
        })?;

        let mut payload = serde_json::json!({
            "text": text,
            "language": self.language,
            "score_threshold": self.threshold,
        });
        if !self.label_map.is_empty() {
            let entities: Vec<&str> = self.label_map.keys().map(String::as_str).collect();
            payload["entities"] = serde_json::json!(entities);
        }
        let body = serde_json::to_vec(&payload)?;
        let timeout_secs = (self.timeout_ms as f64 / 1000.0).max(1.0);

        let mut cmd = Command::new(curl);
        hide_console_std(&mut cmd);
        cmd.args([
            "-sS",
            "--fail-with-body",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "--max-time",
            &format!("{timeout_secs:.1}"),
            "--data-binary",
            "@-",
        ]);
        if let Some(auth) = self.auth_header.as_deref() {
            cmd.args(["-H", auth]);
        }
        cmd.arg(&self.endpoint_url)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| AppError::Other(format!("Failed to call Presidio HTTP endpoint: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(&body)?;
        }
        let output = child.wait_with_output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(AppError::Other(format!(
                "Presidio endpoint error: {} {}",
                stderr.trim(),
                stdout.trim()
            )));
        }

        let entities: Vec<PresidioEntity> =
            serde_json::from_slice(&output.stdout).map_err(|e| {
                AppError::Other(format!("Invalid Presidio /analyze JSON response: {e}"))
            })?;

        Ok(convert_presidio_entities(
            text,
            entities,
            &self.label_map,
            self.threshold,
        ))
    }
}

/// Converts Presidio Unicode-char-indexed spans into validated UTF-8 byte-offset spans.
fn convert_presidio_entities(
    text: &str,
    entities: Vec<PresidioEntity>,
    label_map: &BTreeMap<String, String>,
    threshold: f32,
) -> Vec<DetectedSpan> {
    let char_to_byte: Vec<usize> = text
        .char_indices()
        .map(|(b, _)| b)
        .chain(std::iter::once(text.len()))
        .collect();

    let mut spans = Vec::new();
    for ent in entities {
        if ent.score < threshold || ent.start >= ent.end || ent.end >= char_to_byte.len() {
            continue;
        }
        let start = char_to_byte[ent.start];
        let end = char_to_byte[ent.end];
        let category = if label_map.is_empty() {
            ent.entity_type
        } else if let Some(mapped) = label_map.get(&ent.entity_type) {
            mapped.clone()
        } else {
            ent.entity_type
        };
        spans.push(DetectedSpan {
            start,
            end,
            category,
            source: "presidio",
        });
    }
    spans.sort_by_key(|s| s.start);
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

    #[test]
    fn word_splitter_keeps_cyrillic_hyphens_and_byte_offsets() {
        let text = "ООО «Волга-Трейд», г. Уссурийск!";
        let words = split_words(text);
        let texts: Vec<&str> = words.iter().map(|w| w.text).collect();
        assert_eq!(
            texts,
            vec![
                "ООО",
                "«",
                "Волга-Трейд",
                "»",
                ",",
                "г",
                ".",
                "Уссурийск",
                "!"
            ]
        );
        for w in &words {
            assert_eq!(&text[w.start..w.end], w.text);
        }
    }

    #[test]
    fn status_reports_not_installed_and_lists_presets_for_empty_dir() {
        let tmp =
            std::env::temp_dir().join(format!("g-harness-dlp-empty-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).expect("create tmp");
        let st = status_at(&tmp);
        assert!(!st.installed);
        assert!(!st.loaded);
        assert_eq!(st.model_name, MODEL_NAME);
        assert_eq!(st.active_model_id, DEFAULT_MODEL_ID);
        assert_eq!(st.models.len(), PRESETS.len());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn bio_decoder_merges_subwords_and_maps_custom_labels() {
        let text = "Иван Петров из ООО Альфа";
        // Simulate 6 tokens: [CLS], "Иван", "Петров", "из", "ООО", "Альфа"
        let offsets = vec![
            (0, 0),
            (0, "Иван".len()),
            ("Иван ".len(), "Иван Петров".len()),
            ("Иван Петров ".len(), "Иван Петров из".len()),
            ("Иван Петров из ".len(), "Иван Петров из ООО".len()),
            ("Иван Петров из ООО ".len(), text.len()),
        ];
        // Classes: 0=O, 1=B-PER, 2=I-PER, 3=B-ORG, 4=I-ORG
        let mut id2label = BTreeMap::new();
        id2label.insert(0, "O".to_string());
        id2label.insert(1, "B-PER".to_string());
        id2label.insert(2, "I-PER".to_string());
        id2label.insert(3, "B-ORG".to_string());
        id2label.insert(4, "I-ORG".to_string());

        let mut label_map = BTreeMap::new();
        label_map.insert("PER".to_string(), "PERSON".to_string());
        label_map.insert("ORG".to_string(), "CORP_CLIENT".to_string());

        let logits: Vec<f32> = vec![
            5.0, 0.0, 0.0, 0.0, 0.0, // [CLS]
            0.0, 6.0, 0.0, 0.0, 0.0, // B-PER "Иван"
            0.0, 0.0, 6.0, 0.0, 0.0, // I-PER "Петров"
            6.0, 0.0, 0.0, 0.0, 0.0, // O "из"
            0.0, 0.0, 0.0, 6.0, 0.0, // B-ORG "ООО"
            0.0, 0.0, 0.0, 0.0, 6.0, // I-ORG "Альфа"
        ];

        let spans = decode_bio_spans(&logits, 6, 5, &offsets, 0, &id2label, &label_map, 0.5);
        assert_eq!(spans.len(), 2);
        assert_eq!(&text[spans[0].start..spans[0].end], "Иван Петров");
        assert_eq!(spans[0].category, "PERSON");
        assert_eq!(&text[spans[1].start..spans[1].end], "ООО Альфа");
        assert_eq!(spans[1].category, "CORP_CLIENT");
    }

    #[test]
    fn presidio_http_converts_cyrillic_char_offsets_against_loopback_mock() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().expect("addr").port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut content_len = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("read header");
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    content_len = rest.trim().parse().unwrap_or(0);
                }
            }
            let mut body_buf = vec![0u8; content_len];
            reader.read_exact(&mut body_buf).expect("read body");
            let req: serde_json::Value = serde_json::from_slice(&body_buf).expect("json req");
            assert_eq!(req["language"], "ru");

            // "Клиент Анна Соколова" -> "Анна Соколова" is chars 7..20
            let resp_body = r#"[{"entity_type":"PERSON","start":7,"end":20,"score":0.94}]"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            stream.write_all(resp.as_bytes()).expect("write resp");
        });

        let mut detector = PresidioHttpDetector {
            endpoint_url: format!("http://127.0.0.1:{port}/analyze"),
            auth_header: None,
            language: "ru".to_string(),
            threshold: 0.5,
            timeout_ms: 5000,
            label_map: BTreeMap::new(),
        };
        let text = "Клиент Анна Соколова подписала договор.";
        let spans = detector.detect(text).expect("presidio detect");
        handle.join().expect("server thread");

        assert_eq!(spans.len(), 1);
        assert_eq!(&text[spans[0].start..spans[0].end], "Анна Соколова");
        assert_eq!(spans[0].category, "PERSON");
    }

    #[test]
    fn save_presidio_endpoint_persists_and_activates() {
        let tmp = std::env::temp_dir().join(format!("g-harness-dlp-http-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).expect("create tmp");

        let st = save_presidio_endpoint(
            &tmp,
            SavePresidioEndpointRequest {
                id: Some("corp-presidio".to_string()),
                name: "Corp Presidio".to_string(),
                endpoint_url: "http://127.0.0.1:5002/analyze".to_string(),
                auth_header: None,
                language: Some("ru".to_string()),
                threshold: Some(0.6),
                timeout_ms: Some(4000),
                labels: None,
            },
        )
        .expect("save presidio");

        assert!(st.installed);
        assert_eq!(st.active_model_id, "corp-presidio");
        assert!(st
            .models
            .iter()
            .any(|m| m.id == "corp-presidio" && m.is_network && m.active));

        let removed = remove_model(&tmp, Some("corp-presidio")).expect("remove presidio");
        assert!(!removed.models.iter().any(|m| m.id == "corp-presidio"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn live_gliner_inference_when_model_dir_provided() {
        if std::env::var("G_HARNESS_DLP_DIR").is_err() {
            return;
        }
        let dummy = PathBuf::from(".");
        let st = status(&dummy);
        assert!(
            st.installed,
            "G_HARNESS_DLP_DIR is set but files are missing"
        );
        let text = "Договор № 48/2026-ДП с ООО «Волга-Трейд» на 1 540 000 руб. Контакт: Анна Соколова, Самара.";
        let spans = detect_entities(&dummy, text).expect("inference");
        let found: Vec<&str> = spans.iter().map(|s| &text[s.start..s.end]).collect();
        assert!(
            found.iter().any(|s| s.contains("Анна Соколова")),
            "expected Анна Соколова in {found:?}"
        );
        assert!(
            found.iter().any(|s| s.contains("Волга-Трейд")),
            "expected Волга-Трейд in {found:?}"
        );
    }

    #[test]
    fn test_profile_runs_active_packs_without_installed_onnx_model() {
        let tmp = std::env::temp_dir().join(format!("g-harness-dlp-prof-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let policy = MaskingPolicy {
            reversible: true,
            smart_entities: false,
            enabled_packs: vec!["universal-financial".into(), "ru-152fz".into()],
            ..MaskingPolicy::default()
        };
        let sample =
            "ИНН 7707083893, IBAN DE89 3704 0044 0532 0130 00, ООО «Волга-Трейд» и ИП Соколов А.В.";
        let res = test_profile(&tmp, &policy, &[], sample).expect("test_profile without ONNX");
        assert_eq!(res.model_id, "dlp-packs");
        assert!(res.masked_text.contains("{{INN_1}}"), "{}", res.masked_text);
        assert!(
            res.masked_text.contains("{{IBAN_1}}"),
            "{}",
            res.masked_text
        );
        assert!(res.masked_text.contains("{{ORG_1}}"), "{}", res.masked_text);
        assert!(
            res.masked_text.contains("ИП {{PERSON_1}}"),
            "{}",
            res.masked_text
        );
        assert!(
            res.spans
                .iter()
                .any(|s| s.category == "INN" && s.text == "7707083893"),
            "{:?}",
            res.spans
        );
        assert!(
            res.spans
                .iter()
                .any(|s| s.category == "ORG" && s.text == "ООО «Волга-Трейд»"),
            "{:?}",
            res.spans
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
