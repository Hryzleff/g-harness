use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

pub const DEFAULT_MAX_CHARS: usize = 6_000;
const MAX_WALK_DEPTH: usize = 6;
const MAX_SCANNED_FILES: usize = 400;
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_SYMBOLS_PER_FILE: usize = 24;

const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".venv",
    "__pycache__",
    "vendor",
    ".g-harness",
];

#[derive(Clone, Copy)]
enum Lang {
    Rust,
    TsJs,
    Python,
    Go,
    CStyle,
}

fn lang_for(path: &Path) -> Option<Lang> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "rs" => Some(Lang::Rust),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" => Some(Lang::TsJs),
        "py" => Some(Lang::Python),
        "go" => Some(Lang::Go),
        "c" | "h" | "cpp" | "hpp" | "cc" | "java" | "cs" => Some(Lang::CStyle),
        _ => None,
    }
}

fn rust_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(?:struct|enum|trait|type|fn|impl|mod)\s+([A-Za-z_][A-Za-z0-9_:<>,\s]*)",
        )
        .expect("rust regex")
    })
}

fn ts_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?:export\s+(?:default\s+)?)?(?:declare\s+)?(?:async\s+)?(?:function\*?|class|interface|type|enum)\s+([A-Za-z_$][A-Za-z0-9_$]*)|^(?:export\s+)?const\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*(?:async\s*)?(?:\([^)]*\)|[A-Za-z_$][A-Za-z0-9_$]*)\s*=>",
        )
        .expect("ts regex")
    })
}

fn py_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(?:async\s+)?(?:def|class)\s+([A-Za-z_][A-Za-z0-9_]*)").expect("py regex")
    })
}

fn go_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?:type\s+[A-Za-z_][A-Za-z0-9_]*\s+(?:struct|interface)|func\s+(?:\([^)]+\)\s*)?[A-Za-z_][A-Za-z0-9_]*)",
        )
        .expect("go regex")
    })
}

fn cstyle_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?:public|private|protected|internal|static|final|abstract|sealed|export|\s)*\b(?:class|struct|interface|enum)\s+([A-Za-z_][A-Za-z0-9_]*)",
        )
        .expect("cstyle regex")
    })
}

fn is_denied(path: &Path, deny_roots: &[PathBuf]) -> bool {
    let canonical =
        crate::os_sandbox::canonicalize_best_effort(path).unwrap_or_else(|| path.to_path_buf());
    deny_roots.iter().any(|denied| {
        let canon_denied = crate::os_sandbox::canonicalize_best_effort(denied)
            .unwrap_or_else(|| denied.to_path_buf());
        canonical.starts_with(&canon_denied)
            || path.starts_with(&canon_denied)
            || path.starts_with(denied)
    })
}

fn is_ignored_dir(name: &str) -> bool {
    name.starts_with('.') || IGNORED_DIRS.contains(&name)
}

fn collect_files(
    root: &Path,
    dir: &Path,
    depth: usize,
    deny_roots: &[PathBuf],
    out: &mut Vec<(String, PathBuf, Lang)>,
) {
    if depth > MAX_WALK_DEPTH || out.len() >= MAX_SCANNED_FILES {
        return;
    }
    if is_denied(dir, deny_roots) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<_> = entries.filter_map(Result::ok).collect();
    children.sort_by_key(|e| e.file_name());

    for entry in children {
        if out.len() >= MAX_SCANNED_FILES {
            break;
        }
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if !is_ignored_dir(&name_str) {
                collect_files(root, &path, depth + 1, deny_roots, out);
            }
            continue;
        }
        if !file_type.is_file() || is_denied(&path, deny_roots) {
            continue;
        }
        let Some(lang) = lang_for(&path) else {
            continue;
        };
        if let Ok(meta) = entry.metadata() {
            if meta.len() > MAX_FILE_BYTES || meta.len() == 0 {
                continue;
            }
        }
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        out.push((rel, path, lang));
    }
}

fn clean_signature(raw: &str) -> String {
    let trimmed = raw
        .trim_end()
        .trim_end_matches('{')
        .trim_end_matches(':')
        .trim();
    let single_space: String = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    if single_space.chars().count() > 80 {
        let head: String = single_space.chars().take(77).collect();
        format!("{head}...")
    } else {
        single_space
    }
}

fn extract_symbols(path: &Path, lang: Lang) -> Vec<(usize, String)> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let probe = bytes.len().min(4096);
    if bytes[..probe].contains(&0) {
        return Vec::new();
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Vec::new();
    };

    let mut symbols = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if symbols.len() >= MAX_SYMBOLS_PER_FILE {
            break;
        }
        // Only top-level (zero-indentation) symbols keep the map compact and high-signal.
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with('#')
            || trimmed.starts_with("/*")
        {
            continue;
        }

        let matched = match lang {
            Lang::Rust => rust_regex()
                .find(trimmed)
                .map(|m| clean_signature(m.as_str())),
            Lang::TsJs => ts_regex().find(trimmed).map(|m| {
                let sig = clean_signature(m.as_str());
                sig.split('=').next().unwrap_or(&sig).trim().to_string()
            }),
            Lang::Python => py_regex()
                .find(trimmed)
                .map(|m| clean_signature(m.as_str())),
            Lang::Go => go_regex()
                .find(trimmed)
                .map(|m| clean_signature(m.as_str())),
            Lang::CStyle => cstyle_regex()
                .find(trimmed)
                .map(|m| clean_signature(m.as_str())),
        };

        if let Some(sig) = matched.filter(|s| !s.is_empty()) {
            symbols.push((idx + 1, sig));
        }
    }
    symbols
}

/// Builds a compact multi-language repository symbol map across `roots`,
/// excluding `deny_roots` and honoring `max_chars`.
pub fn build(roots: &[String], deny_roots: &[PathBuf], max_chars: usize) -> Option<String> {
    if max_chars == 0 {
        return None;
    }

    let mut by_rel: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
    let multi_root = roots.len() > 1;

    for raw_root in roots {
        let root_path = Path::new(raw_root);
        let Ok(canonical_root) = std::fs::canonicalize(root_path) else {
            continue;
        };
        if !canonical_root.is_dir() || is_denied(&canonical_root, deny_roots) {
            continue;
        }
        let root_label = canonical_root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "root".to_string());

        let mut files = Vec::new();
        collect_files(&canonical_root, &canonical_root, 0, deny_roots, &mut files);
        for (rel, abs_path, lang) in files {
            let symbols = extract_symbols(&abs_path, lang);
            if symbols.is_empty() {
                continue;
            }
            let key = if multi_root {
                format!("{root_label}/{rel}")
            } else {
                rel
            };
            by_rel.entry(key).or_insert(symbols);
        }
    }

    if by_rel.is_empty() {
        return None;
    }

    let total_files = by_rel.len();
    let mut rendered = String::new();

    for (emitted_files, (rel, symbols)) in by_rel.iter().enumerate() {
        let mut block = format!("{rel}:\n");
        for (line, sig) in symbols {
            block.push_str(&format!("  L{line}: {sig}\n"));
        }
        if !rendered.is_empty() && rendered.len() + block.len() > max_chars {
            let remaining = total_files - emitted_files;
            rendered.push_str(&format!("... ({remaining} more files omitted)"));
            break;
        }
        if rendered.is_empty() && block.len() > max_chars {
            let truncated: String = block.chars().take(max_chars.saturating_sub(24)).collect();
            rendered.push_str(&truncated);
            if total_files > 1 {
                rendered.push_str(&format!("\n... ({} more files omitted)", total_files - 1));
            }
            break;
        }
        rendered.push_str(&block);
    }

    let trimmed = rendered.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gh-repomap-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(&dir).unwrap_or(dir)
    }

    #[test]
    fn builds_symbol_map_across_languages_and_skips_ignored_and_denied_dirs() {
        let root = temp_dir("langs");
        let src = root.join("src");
        let ignored = root.join("node_modules").join("pkg");
        let denied = root.join("secret_dir");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&ignored).unwrap();
        std::fs::create_dir_all(&denied).unwrap();

        std::fs::write(
            src.join("lib.rs"),
            "pub struct Engine {\n    x: i32,\n}\n\npub fn run_engine() {}\n",
        )
        .unwrap();
        std::fs::write(
            src.join("app.ts"),
            "export interface Config {\n  ok: boolean;\n}\nexport const helper = (a: number) => a + 1;\n",
        )
        .unwrap();
        std::fs::write(
            src.join("worker.py"),
            "class Worker:\n    def inner(self):\n        pass\n\nasync def start_worker():\n    pass\n",
        )
        .unwrap();
        std::fs::write(ignored.join("dep.ts"), "export function ignoredFn() {}\n").unwrap();
        std::fs::write(denied.join("leak.rs"), "pub fn secret_fn() {}\n").unwrap();

        let map =
            build(&[root.display().to_string()], &[denied], DEFAULT_MAX_CHARS).expect("repo map");

        assert!(map.contains("src/lib.rs:"), "{map}");
        assert!(map.contains("L1: pub struct Engine"), "{map}");
        assert!(map.contains("L5: pub fn run_engine"), "{map}");
        assert!(map.contains("src/app.ts:"), "{map}");
        assert!(map.contains("L1: export interface Config"), "{map}");
        assert!(map.contains("L4: export const helper"), "{map}");
        assert!(map.contains("src/worker.py:"), "{map}");
        assert!(map.contains("L1: class Worker"), "{map}");
        assert!(map.contains("L5: async def start_worker"), "{map}");
        assert!(!map.contains("ignoredFn"), "{map}");
        assert!(!map.contains("secret_fn"), "{map}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn truncates_cleanly_at_max_chars_budget() {
        let root = temp_dir("budget");
        for i in 0..10 {
            std::fs::write(
                root.join(format!("mod_{i}.rs")),
                format!("pub fn function_number_{i}_with_long_name() {{}}\n"),
            )
            .unwrap();
        }

        let map = build(&[root.display().to_string()], &[], 180).expect("truncated map");
        assert!(map.contains("more files omitted)"), "{map}");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn denies_non_canonical_deny_roots_even_when_root_is_canonicalized() {
        let root = temp_dir("non-canon-deny");
        let allowed = root.join("src");
        let denied = root.join("private");
        std::fs::create_dir_all(&allowed).unwrap();
        std::fs::create_dir_all(&denied).unwrap();
        std::fs::write(allowed.join("ok.rs"), "pub fn public_symbol() {}\n").unwrap();
        std::fs::write(denied.join("secret.rs"), "pub fn hidden_symbol() {}\n").unwrap();

        let stripped_denied = crate::os_sandbox::strip_verbatim_prefix(&denied);
        let map = build(
            &[root.display().to_string()],
            &[stripped_denied],
            DEFAULT_MAX_CHARS,
        )
        .expect("repo map");
        assert!(map.contains("public_symbol"), "{map}");
        assert!(!map.contains("hidden_symbol"), "{map}");

        let _ = std::fs::remove_dir_all(&root);
    }
}
