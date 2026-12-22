//! OS-level process confinement helpers for background tasks and tool subprocesses.
//!
//! Provides:
//! - Environment variable stripping (`STRIPPED_TASK_ENV_VARS`, `sanitize_task_env`)
//! - Working directory validation against `write_roots` and `deny_roots` (`validate_task_cwd`)
//! - Apple Seatbelt (SBPL) profile generation (`build_seatbelt_profile`)
//! - Windows Job Object process-tree lifecycle management (`ProcessJob`)

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::error::AppError;

/// Environment variable prefixes stripped from child task environments so
/// spawned processes never see internal runtime identity or harness IPC vars.
pub const STRIPPED_TASK_ENV_PREFIXES: &[&str] = &["PI_", "G_HARNESS_"];

/// Environment variables stripped from child task environments so spawned
/// processes never inherit internal harness secrets, IPC tokens, or API keys.
pub const STRIPPED_TASK_ENV_VARS: &[&str] = &[
    "G_HARNESS_DB",
    "G_HARNESS_BG_PORT",
    "G_HARNESS_BG_TOKEN",
    "G_HARNESS_SANDBOX_FILE",
    "PI_HARNESS_SANDBOX_FILE",
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "OPENROUTER_API_KEY",
    "GROQ_API_KEY",
    "MISTRAL_API_KEY",
    "XAI_API_KEY",
    "DEEPSEEK_API_KEY",
    "VOYAGE_API_KEY",
    "AZURE_OPENAI_API_KEY",
    "TOGETHER_API_KEY",
    "FIREWORKS_API_KEY",
    "COHERE_API_KEY",
    "CEREBRAS_API_KEY",
    "PERPLEXITY_API_KEY",
];

/// Returns a static label describing the active platform's OS confinement mechanism.
pub fn confinement_label() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "windows-job-object"
    }
    #[cfg(target_os = "macos")]
    {
        "macos-seatbelt"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "posix-process-isolation"
    }
}

/// Filters out any environment entry whose key starts with a stripped internal
/// prefix (`PI_`, `G_HARNESS_`) or matches `STRIPPED_TASK_ENV_VARS`
/// case-insensitively, and removes `.pi` segments from `PATH`.
pub fn sanitize_task_env(env: Vec<(String, String)>) -> Vec<(String, String)> {
    #[cfg(windows)]
    const PATH_SEP: char = ';';
    #[cfg(not(windows))]
    const PATH_SEP: char = ':';

    env.into_iter()
        .filter(|(key, _)| {
            let upper = key.to_ascii_uppercase();
            let has_stripped_prefix = STRIPPED_TASK_ENV_PREFIXES
                .iter()
                .any(|prefix| upper.starts_with(prefix));
            !has_stripped_prefix
                && !STRIPPED_TASK_ENV_VARS
                    .iter()
                    .any(|stripped| key.eq_ignore_ascii_case(stripped))
        })
        .map(|(key, value)| {
            if key.eq_ignore_ascii_case("PATH") {
                let cleaned = value
                    .split(PATH_SEP)
                    .filter(|entry| {
                        let unquoted = entry.trim().trim_matches('"');
                        !unquoted.is_empty()
                            && !unquoted
                                .split(['/', '\\'])
                                .any(|segment| segment.eq_ignore_ascii_case(".pi"))
                    })
                    .collect::<Vec<_>>()
                    .join(&PATH_SEP.to_string());
                (key, cleaned)
            } else {
                (key, value)
            }
        })
        .collect()
}

/// Canonicalizes `path` if it exists, or canonicalizes its deepest existing
/// ancestor and re-appends the remaining relative tail so non-existent deny
/// targets (e.g. `g-harness.db-wal` or uncreated `agent/`) still resolve cleanly.
pub(crate) fn canonicalize_best_effort(path: &Path) -> Option<PathBuf> {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return Some(canon);
    }

    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cursor = path;
    while let Some(name) = cursor.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            break;
        };
        if let Ok(mut base) = std::fs::canonicalize(parent) {
            for component in tail.into_iter().rev() {
                base.push(component);
            }
            return Some(base);
        }
        cursor = parent;
    }

    if path.is_absolute() {
        Some(path.to_path_buf())
    } else {
        None
    }
}

/// Strips the Windows `\\?\` / `\\?\UNC\` verbatim path prefix produced by
/// `std::fs::canonicalize` so child processes (e.g. `cmd.exe`) and UI diffs
/// see normal OS paths. Containment checks still run on canonical paths first.
pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let raw = path.to_string_lossy();
        if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = raw.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// Validates and canonicalizes a task working directory:
/// - `cwd` must exist and be a directory.
/// - `cwd` must not lie inside any `deny_root`, nor contain any `deny_root` as a
///   descendant (preventing exposure of `g-harness.db` or `agent/` via parent dirs).
/// - When `write_roots` is non-empty, `cwd` must fall inside at least one
///   canonicalized `write_root`.
pub fn validate_task_cwd(
    cwd: &Path,
    write_roots: &[PathBuf],
    deny_roots: &[PathBuf],
) -> Result<PathBuf, AppError> {
    let canon_cwd = std::fs::canonicalize(cwd).map_err(|err| {
        AppError::Denied(format!(
            "Task working directory '{}' is invalid or inaccessible: {err}",
            cwd.display()
        ))
    })?;
    if !canon_cwd.is_dir() {
        return Err(AppError::Denied(format!(
            "Task working directory '{}' is not a directory",
            cwd.display()
        )));
    }

    for deny in deny_roots {
        let Some(canon_deny) = canonicalize_best_effort(deny) else {
            continue;
        };
        if canon_cwd.starts_with(&canon_deny) || canon_deny.starts_with(&canon_cwd) {
            return Err(AppError::Denied(format!(
                "Task working directory '{}' overlaps restricted path '{}'",
                canon_cwd.display(),
                canon_deny.display()
            )));
        }
    }

    if !write_roots.is_empty() {
        let allowed = write_roots
            .iter()
            .filter_map(|root| std::fs::canonicalize(root).ok())
            .any(|canon_root| canon_cwd.starts_with(&canon_root));
        if !allowed {
            return Err(AppError::Denied(format!(
                "Task working directory '{}' is outside allowed write roots",
                canon_cwd.display()
            )));
        }
    }

    Ok(strip_verbatim_prefix(&canon_cwd))
}

#[allow(dead_code)]
fn escape_seatbelt_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut escaped = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// Builds an Apple Seatbelt (`sandbox-exec`) v1 profile restricting filesystem
/// writes to `write_roots`, `/tmp`, `/private/tmp`, and `/dev/null`, allowing
/// reads on `read_roots`, `write_roots`, and standard OS runtime locations,
/// explicitly denying `deny_roots`, and toggling `(allow network*)`.
#[allow(dead_code)]
pub fn build_seatbelt_profile(
    write_roots: &[PathBuf],
    read_roots: &[PathBuf],
    deny_roots: &[PathBuf],
    allow_network: bool,
) -> String {
    let mut lines = vec![
        "(version 1)".to_string(),
        "(deny default)".to_string(),
        "(allow process-exec process-fork signal sysctl-read mach-lookup)".to_string(),
        "(allow file-read-metadata)".to_string(),
        "(allow file-read*".to_string(),
        "  (subpath \"/usr\")".to_string(),
        "  (subpath \"/bin\")".to_string(),
        "  (subpath \"/sbin\")".to_string(),
        "  (subpath \"/System\")".to_string(),
        "  (subpath \"/Library\")".to_string(),
        "  (subpath \"/dev\")".to_string(),
        "  (subpath \"/private/etc\")".to_string(),
        "  (subpath \"/private/var/select\"))".to_string(),
        "(allow file-write*".to_string(),
        "  (subpath \"/tmp\")".to_string(),
        "  (subpath \"/private/tmp\")".to_string(),
        "  (literal \"/dev/null\"))".to_string(),
    ];

    let mut unique_write_roots = BTreeSet::new();
    for root in write_roots {
        unique_write_roots.insert(escape_seatbelt_path(root));
    }
    for root in &unique_write_roots {
        lines.push(format!("(allow file-write* (subpath \"{root}\"))"));
    }

    let mut unique_read_roots = BTreeSet::new();
    for root in read_roots.iter().chain(write_roots.iter()) {
        unique_read_roots.insert(escape_seatbelt_path(root));
    }
    for root in &unique_read_roots {
        lines.push(format!("(allow file-read* (subpath \"{root}\"))"));
    }

    if allow_network {
        lines.push("(allow network*)".to_string());
    }

    let mut unique_deny_roots = BTreeSet::new();
    for root in deny_roots {
        unique_deny_roots.insert(escape_seatbelt_path(root));
    }
    for root in &unique_deny_roots {
        lines.push(format!(
            "(deny file-read* file-write* (subpath \"{root}\"))"
        ));
    }

    lines.join("\n")
}

#[cfg(target_os = "windows")]
mod platform_job {
    use std::ffi::c_void;

    use crate::error::AppError;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const PROCESS_SET_QUOTA: u32 = 0x0100;
    const PROCESS_TERMINATE: u32 = 0x0001;

    #[repr(C)]
    #[derive(Default)]
    pub(super) struct JobObjectBasicLimitInformation {
        pub per_process_user_time_limit: i64,
        pub per_job_user_time_limit: i64,
        pub limit_flags: u32,
        pub minimum_working_set_size: usize,
        pub maximum_working_set_size: usize,
        pub active_process_limit: u32,
        pub affinity: usize,
        pub priority_class: u32,
        pub scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    pub(super) struct IoCounters {
        pub read_operation_count: u64,
        pub write_operation_count: u64,
        pub other_operation_count: u64,
        pub read_transfer_count: u64,
        pub write_transfer_count: u64,
        pub other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    pub(super) struct JobObjectExtendedLimitInformation {
        pub basic_limit_information: JobObjectBasicLimitInformation,
        pub io_info: IoCounters,
        pub process_memory_limit: usize,
        pub job_memory_limit: usize,
        pub peak_process_memory_used: usize,
        pub peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(lpJobAttributes: *const c_void, lpName: *const u16) -> isize;
        fn SetInformationJobObject(
            hJob: isize,
            JobObjectInformationClass: u32,
            lpJobObjectInformation: *const c_void,
            cbJobObjectInformationLength: u32,
        ) -> i32;
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
        fn AssignProcessToJobObject(hJob: isize, hProcess: isize) -> i32;
        fn TerminateJobObject(hJob: isize, uExitCode: u32) -> i32;
        fn CloseHandle(hObject: isize) -> i32;
    }

    /// Windows Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`
    /// so assigned subprocess trees terminate when the job is terminated or dropped.
    #[derive(Debug)]
    pub struct ProcessJob {
        handle: isize,
    }

    impl ProcessJob {
        /// Creates a new anonymous Windows Job Object with kill-on-close semantics.
        pub fn new() -> Result<Self, AppError> {
            // Safety: passing null pointers creates an unnamed job with default security.
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle == 0 {
                return Err(AppError::Io(std::io::Error::last_os_error()));
            }

            let job = Self { handle };
            let mut info = JobObjectExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

            // Safety: `info` is stack-pinned and matches the expected Win32 struct size.
            let ok = unsafe {
                SetInformationJobObject(
                    job.handle,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                    (&info as *const JobObjectExtendedLimitInformation).cast(),
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                )
            };
            if ok == 0 {
                return Err(AppError::Io(std::io::Error::last_os_error()));
            }

            Ok(job)
        }

        /// Assigns an existing process by PID to this Job Object.
        pub fn assign_pid(&self, pid: u32) -> Result<(), AppError> {
            // Safety: Win32 OpenProcess returns 0 on failure or a valid handle to close.
            let proc_handle = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
            if proc_handle == 0 {
                return Err(AppError::Io(std::io::Error::last_os_error()));
            }

            // Safety: `self.handle` and `proc_handle` are valid kernel handles.
            let assigned = unsafe { AssignProcessToJobObject(self.handle, proc_handle) };
            let err = if assigned == 0 {
                Some(std::io::Error::last_os_error())
            } else {
                None
            };
            // Safety: always close the temporary process handle before returning.
            unsafe {
                CloseHandle(proc_handle);
            }

            match err {
                Some(e) => Err(AppError::Io(e)),
                None => Ok(()),
            }
        }

        /// Terminates every process currently assigned to this Job Object.
        pub fn terminate(&self) {
            if self.handle != 0 {
                // Safety: `self.handle` is a valid job handle owned by `self`.
                unsafe {
                    TerminateJobObject(self.handle, 1);
                }
            }
        }
    }

    impl Drop for ProcessJob {
        fn drop(&mut self) {
            if self.handle != 0 {
                // Safety: `self.handle` is uniquely owned and non-zero.
                unsafe {
                    CloseHandle(self.handle);
                }
                self.handle = 0;
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod platform_job {
    use crate::error::AppError;

    /// Non-Windows placeholder matching the `ProcessJob` interface.
    #[derive(Debug, Default)]
    pub struct ProcessJob;

    impl ProcessJob {
        pub fn new() -> Result<Self, AppError> {
            Ok(Self)
        }

        pub fn assign_pid(&self, _pid: u32) -> Result<(), AppError> {
            Ok(())
        }

        pub fn terminate(&self) {}
    }
}

pub use platform_job::ProcessJob;

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gh-os-sandbox-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn confinement_label_matches_platform() {
        #[cfg(target_os = "windows")]
        assert_eq!(confinement_label(), "windows-job-object");
        #[cfg(target_os = "macos")]
        assert_eq!(confinement_label(), "macos-seatbelt");
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        assert_eq!(confinement_label(), "posix-process-isolation");
    }

    #[test]
    fn sanitize_task_env_strips_harness_and_api_keys_case_insensitively() {
        #[cfg(windows)]
        let raw_path = "C:\\Users\\demo\\.pi\\agent\\bin;/usr/bin".to_string();
        #[cfg(not(windows))]
        let raw_path = "/home/demo/.pi/agent/bin:/usr/bin".to_string();
        let input = vec![
            ("PATH".to_string(), raw_path),
            ("HOME".to_string(), "/home/user".to_string()),
            ("LANG".to_string(), "en_US.UTF-8".to_string()),
            ("g_harness_db".to_string(), "/secret/db".to_string()),
            ("G_HARNESS_BG_PORT".to_string(), "4321".to_string()),
            ("g_harness_bg_token".to_string(), "tok".to_string()),
            ("G_HARNESS_SANDBOX_FILE".to_string(), "sb.json".to_string()),
            ("G_HARNESS_SUBAGENT_DEPTH".to_string(), "1".to_string()),
            ("G_HARNESS_CONFIG_DIR".to_string(), "/cfg".to_string()),
            ("pi_harness_sandbox_file".to_string(), "pi.json".to_string()),
            ("PI_CODING_AGENT".to_string(), "true".to_string()),
            ("PI_CODING_AGENT_DIR".to_string(), "/rt/agent".to_string()),
            ("PI_SESSION_ID".to_string(), "ses-1".to_string()),
            ("PI_LLM_API_KEY".to_string(), "sk-live".to_string()),
            ("pi_model_id".to_string(), "gpt-5".to_string()),
            ("OpenAI_Api_Key".to_string(), "sk-1".to_string()),
            ("ANTHROPIC_API_KEY".to_string(), "sk-ant".to_string()),
            ("gemini_api_key".to_string(), "gem".to_string()),
            ("OPENROUTER_API_KEY".to_string(), "or".to_string()),
            ("groq_api_key".to_string(), "gq".to_string()),
            ("MISTRAL_API_KEY".to_string(), "ms".to_string()),
            ("xai_api_key".to_string(), "xai".to_string()),
            ("DEEPSEEK_API_KEY".to_string(), "ds".to_string()),
        ];

        let sanitized = sanitize_task_env(input);
        assert_eq!(
            sanitized,
            vec![
                ("PATH".to_string(), "/usr/bin".to_string()),
                ("HOME".to_string(), "/home/user".to_string()),
                ("LANG".to_string(), "en_US.UTF-8".to_string()),
            ]
        );
    }

    #[test]
    fn validate_task_cwd_enforces_write_and_deny_roots() {
        let base = temp_dir("cwd");
        let write_root = base.join("project");
        let sub_dir = write_root.join("src");
        let outside_dir = base.join("outside");
        let config_dir = base.join("config");
        let agent_dir = config_dir.join("agent");
        let db_file = config_dir.join("g-harness.db");

        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::create_dir_all(&agent_dir).unwrap();

        let write_roots = vec![write_root.clone()];
        let deny_roots = vec![agent_dir.clone(), db_file];

        let valid = validate_task_cwd(&sub_dir, &write_roots, &deny_roots).unwrap();
        assert_eq!(
            valid,
            strip_verbatim_prefix(&std::fs::canonicalize(&sub_dir).unwrap())
        );
        assert!(
            !valid.to_string_lossy().starts_with(r"\\?\"),
            "verbatim prefix leaked: {}",
            valid.display()
        );

        assert!(matches!(
            validate_task_cwd(&outside_dir, &write_roots, &deny_roots),
            Err(AppError::Denied(_))
        ));

        assert!(matches!(
            validate_task_cwd(&agent_dir, &[], &deny_roots),
            Err(AppError::Denied(_))
        ));

        // Parent directory containing a deny_root (including uncreated g-harness.db) must fail.
        assert!(matches!(
            validate_task_cwd(&config_dir, &[], &deny_roots),
            Err(AppError::Denied(_))
        ));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn build_seatbelt_profile_formats_rules_and_toggles_network() {
        let write_roots = vec![PathBuf::from("/tmp/work\"quote\\slash")];
        let read_roots = vec![PathBuf::from("/opt/skills")];
        let deny_roots = vec![PathBuf::from("/Users/test/g-harness.db")];

        let offline = build_seatbelt_profile(&write_roots, &read_roots, &deny_roots, false);
        assert!(offline.starts_with("(version 1)\n(deny default)"));
        assert!(offline.contains("(allow file-write* (subpath \"/tmp/work\\\"quote\\\\slash\"))"));
        assert!(offline.contains("(allow file-read* (subpath \"/opt/skills\"))"));
        assert!(offline.contains("(allow file-read* (subpath \"/tmp/work\\\"quote\\\\slash\"))"));
        assert!(offline
            .contains("(deny file-read* file-write* (subpath \"/Users/test/g-harness.db\"))"));
        assert!(!offline.contains("(allow network*)"));

        let online = build_seatbelt_profile(&write_roots, &read_roots, &deny_roots, true);
        assert!(online.contains("(allow network*)"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_job_object_layout_and_termination() {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        use std::time::{Duration, Instant};

        #[cfg(target_arch = "x86_64")]
        assert_eq!(
            std::mem::size_of::<platform_job::JobObjectExtendedLimitInformation>(),
            144
        );

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let job = ProcessJob::new().expect("create job object");

        let mut child = Command::new("cmd")
            .args(["/C", "ping -n 6 127.0.0.1 > NUL"])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .expect("spawn child process");

        job.assign_pid(child.id()).expect("assign child pid to job");

        let started = Instant::now();
        job.terminate();

        let status = loop {
            if let Some(status) = child.try_wait().expect("poll child exit") {
                break status;
            }
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "child did not exit promptly after TerminateJobObject"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(!status.success());
    }
}
