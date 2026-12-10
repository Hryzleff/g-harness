use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use regex::Regex;
use tokenizers::Tokenizer;

use crate::error::AppError;
use crate::masking::DetectedSpan;
use crate::models::SmartDlpStatus;

pub const MODEL_NAME: &str = "gliner_multi_pii-v1-q8w";
const MODEL_DIR_NAME: &str = "gliner-multi-pii-q8w";
const RUNTIME_DIR_NAME: &str = "runtime";
const ORT_VERSION: &str = "1.32.0";
const MAX_WIDTH: usize = 12;
const MAX_WORDS_PER_CHUNK: usize = 200;
const SCORE_THRESHOLD: f32 = 0.45;

const ENT_TOKEN_ID: i64 = 250_103;
const SEP_TOKEN_ID: i64 = 250_104;
const CLS_TOKEN_ID: i64 = 1;
const EOS_TOKEN_ID: i64 = 2;

const MODEL_BASE_URL: &str = "https://huggingface.co/blinzl/gliner_multi_pii-v1-q8w/resolve/main";

/// Seven non-overlapping labels proven highest-precision in Russian/English benchmarks.
/// Emails and phones are handled deterministically by regex before NER runs.
const LABELS: [(&str, &str); 7] = [
    ("person", "PERSON"),
    ("organization", "ORG"),
    ("brand", "BRAND"),
    ("location", "LOC"),
    ("money", "MONEY"),
    ("contract number", "CONTRACT"),
    ("tax identification number", "TAX_ID"),
];

struct GlinerEngine {
    _env: Environment,
    session: Session,
    tokenizer: Tokenizer,
    label_tokens: Vec<Vec<i64>>,
}

struct EngineSlot {
    root_dir: PathBuf,
    engine: GlinerEngine,
}

static ENGINE: OnceLock<Mutex<Option<EngineSlot>>> = OnceLock::new();

fn engine_mutex() -> &'static Mutex<Option<EngineSlot>> {
    ENGINE.get_or_init(|| Mutex::new(None))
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

fn model_dir(root: &Path) -> PathBuf {
    root.join(MODEL_DIR_NAME)
}

fn runtime_dir(root: &Path) -> PathBuf {
    root.join(RUNTIME_DIR_NAME)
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

fn required_files(root: &Path) -> Option<(PathBuf, PathBuf, PathBuf, PathBuf)> {
    let lib_name = runtime_lib_filename()?;
    let mdir = model_dir(root);
    Some((
        runtime_dir(root).join(lib_name),
        mdir.join("model_q8w.onnx"),
        mdir.join("model_q8w.onnx_data"),
        mdir.join("tokenizer.json"),
    ))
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

pub fn status(config_dir: &Path) -> SmartDlpStatus {
    status_at(&dlp_root(config_dir))
}

fn status_at(root: &Path) -> SmartDlpStatus {
    let supported_platform = runtime_lib_filename().is_some();
    let installed = required_files(root).is_some_and(|(lib, onnx, data, tok)| {
        lib.is_file() && onnx.is_file() && data.is_file() && tok.is_file()
    });
    let loaded = engine_mutex()
        .lock()
        .map(|guard| guard.as_ref().is_some_and(|slot| slot.root_dir == root))
        .unwrap_or(false);
    let disk_bytes = if root.is_dir() { dir_size(root) } else { 0 };
    SmartDlpStatus {
        installed,
        loaded,
        model_name: MODEL_NAME.to_string(),
        disk_bytes,
        supported_platform,
        error: None,
    }
}

/// Unloads the cached engine and deletes local runtime + model files.
pub fn remove_model(config_dir: &Path) -> Result<SmartDlpStatus, AppError> {
    if let Ok(mut guard) = engine_mutex().lock() {
        *guard = None;
    }
    let root = dlp_root(config_dir);
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    Ok(status(config_dir))
}

/// Downloads ONNX Runtime shared library + `blinzl/gliner_multi_pii-v1-q8w` into `<config_dir>/dlp/`.
pub async fn install_model<F>(
    config_dir: &Path,
    mut on_progress: F,
) -> Result<SmartDlpStatus, AppError>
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

    let root = dlp_root(config_dir);
    let mdir = model_dir(&root);
    let rdir = runtime_dir(&root);
    std::fs::create_dir_all(&mdir)?;
    std::fs::create_dir_all(&rdir)?;

    let curl = crate::mcp_registry::find_in_path("curl").ok_or_else(|| {
        AppError::Other("curl is required to download Smart Entities model".into())
    })?;

    // 1. Download + extract ONNX Runtime shared library if missing.
    let lib_dst = rdir.join(lib_name);
    if !lib_dst.is_file() {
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
        // On Windows, copy companion providers DLL if present next to onnxruntime.dll.
        if cfg!(target_os = "windows") {
            if let Some(parent) = found.parent() {
                let companion = parent.join("onnxruntime_providers_shared.dll");
                if companion.is_file() {
                    let _ =
                        std::fs::copy(&companion, rdir.join("onnxruntime_providers_shared.dll"));
                }
            }
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    // 2. Download tokenizer + model graph + weights with resume support.
    let files: [(&str, &str, &str, u8, u64); 3] = [
        ("tokenizer", "tokenizer.json", "tokenizer.json", 25, 180),
        ("model", "onnx/model_q8w.onnx", "model_q8w.onnx", 35, 120),
        (
            "weights",
            "onnx/model_q8w.onnx_data",
            "model_q8w.onnx_data",
            45,
            900,
        ),
    ];
    for (stage, remote_rel, local_name, pct, timeout_secs) in files {
        let dst = mdir.join(local_name);
        if dst.is_file() {
            continue;
        }
        on_progress(stage, pct);
        let url = format!("{MODEL_BASE_URL}/{remote_rel}");
        curl_download(&curl, &url, &dst, timeout_secs).await?;
    }

    on_progress("done", 100);
    Ok(status(config_dir))
}

fn hide_console(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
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
            // Match exact `onnxruntime.dll`, or versioned `libonnxruntime.1.32.0.dylib` / `libonnxruntime.so.1.32.0`.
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

fn ensure_loaded(config_dir: &Path) -> Result<bool, AppError> {
    let root = dlp_root(config_dir);
    let Some((lib_path, onnx_path, data_path, tok_path)) = required_files(&root) else {
        return Ok(false);
    };
    if !(lib_path.is_file() && onnx_path.is_file() && data_path.is_file() && tok_path.is_file()) {
        return Ok(false);
    }

    let mut guard = engine_mutex()
        .lock()
        .map_err(|_| AppError::Other("Smart DLP engine mutex poisoned".into()))?;
    if guard.as_ref().is_some_and(|slot| slot.root_dir == root) {
        return Ok(true);
    }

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

    let mut label_tokens = Vec::with_capacity(LABELS.len());
    for (label_text, _) in LABELS {
        let enc = tokenizer
            .encode(label_text, false)
            .map_err(|e| AppError::Other(format!("Tokenizer encode label failed: {e}")))?;
        label_tokens.push(enc.get_ids().iter().map(|&id| id as i64).collect());
    }

    *guard = Some(EngineSlot {
        root_dir: root,
        engine: GlinerEngine {
            _env: env,
            session,
            tokenizer,
            label_tokens,
        },
    });
    Ok(true)
}

/// Runs local GLiNER NER on a prose slice if the model is installed.
/// Returns byte spans relative to `text`. Never panics; returns an empty vec
/// if the model is not installed.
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

    let words = split_words(text);
    if words.is_empty() {
        return Ok(Vec::new());
    }

    let mut all_spans = Vec::new();
    let mut start_word = 0usize;
    while start_word < words.len() {
        let end_word = (start_word + MAX_WORDS_PER_CHUNK).min(words.len());
        let chunk = &words[start_word..end_word];
        let mut chunk_spans = run_chunk(&mut slot.engine, chunk)?;
        all_spans.append(&mut chunk_spans);
        start_word = end_word;
    }

    Ok(all_spans)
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

fn run_chunk(
    engine: &mut GlinerEngine,
    words: &[WordSlice<'_>],
) -> Result<Vec<DetectedSpan>, AppError> {
    let mut input_ids: Vec<i64> = Vec::with_capacity(words.len() * 2 + 32);
    let mut words_mask: Vec<i64> = Vec::with_capacity(words.len() * 2 + 32);

    input_ids.push(CLS_TOKEN_ID);
    words_mask.push(0);

    for tokens in &engine.label_tokens {
        input_ids.push(ENT_TOKEN_ID);
        words_mask.push(0);
        for &id in tokens {
            input_ids.push(id);
            words_mask.push(0);
        }
    }
    input_ids.push(SEP_TOKEN_ID);
    words_mask.push(0);

    for (idx, word) in words.iter().enumerate() {
        let enc = engine
            .tokenizer
            .encode(word.text, false)
            .map_err(|e| AppError::Other(format!("Tokenizer failed: {e}")))?;
        let ids = enc.get_ids();
        for (j, &id) in ids.iter().enumerate() {
            input_ids.push(id as i64);
            words_mask.push(if j == 0 { (idx + 1) as i64 } else { 0 });
        }
    }
    input_ids.push(EOS_TOKEN_ID);
    words_mask.push(0);

    let seq_len = input_ids.len();
    let num_words = words.len();
    let num_spans = num_words * MAX_WIDTH;

    let mut span_idx = vec![0i64; num_spans * 2];
    let mut span_mask = vec![false; num_spans];
    for i in 0..num_words {
        for w in 0..MAX_WIDTH {
            let flat = i * MAX_WIDTH + w;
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

    let outputs = engine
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
        category: &'static str,
        score: f32,
    }

    let mut candidates: Vec<Candidate> = Vec::new();
    for i in 0..dim_w.min(num_words) {
        for w in 0..dim_span {
            if i + w >= num_words {
                continue;
            }
            for (c, &(_, category)) in LABELS.iter().enumerate().take(dim_cls.min(LABELS.len())) {
                let offset = (i * dim_span + w) * dim_cls + c;
                let score = sigmoid(data[offset]);
                if score >= SCORE_THRESHOLD {
                    candidates.push(Candidate {
                        start: words[i].start,
                        end: words[i + w].end,
                        category,
                        score,
                    });
                }
            }
        }
    }

    // Greedy flat NER: highest score first, longer span breaks ties, reject overlaps.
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn status_reports_not_installed_for_empty_dir() {
        let tmp =
            std::env::temp_dir().join(format!("g-harness-dlp-empty-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).expect("create tmp");
        let st = status_at(&tmp);
        assert!(!st.installed);
        assert!(!st.loaded);
        assert_eq!(st.model_name, MODEL_NAME);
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
}
