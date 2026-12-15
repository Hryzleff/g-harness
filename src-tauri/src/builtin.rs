use std::collections::HashSet;

use crate::db::Db;
use crate::error::AppError;
use crate::models::BuiltinTool;

pub const ANALYZE_FILE: &str = "analyze_file";
pub const LIST_FILES: &str = "list_files";
pub const GREP_PROJECT: &str = "grep_project";
pub const SEARCH_SESSIONS: &str = "search_sessions";
pub const OFFICE_TOOLS: &str = "office_tools";
pub const REPO_MAP: &str = "repo_map";
/// Experimental QuickJS batching tool. Unlike the other switches it starts
/// disabled: it is opt-in per user or per project.
pub const CODEMODE: &str = "codemode";

struct ToolDef {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    default_enabled: bool,
    badge: Option<&'static str>,
}

const TOOLS: [ToolDef; 7] = [
    ToolDef {
        id: ANALYZE_FILE,
        name: "analyze_file",
        description: "Read-only CSV/TSV/Excel/PDF/DOCX/JSON/SQL/MD analysis before the model call",
        default_enabled: true,
        badge: None,
    },
    ToolDef {
        id: OFFICE_TOOLS,
        name: "office_tools",
        description: "Native .xlsx/.csv/.pdf/.docx reader, 500k-row table query engine, Excel formula writer & local DLP restore (no Python required)",
        default_enabled: true,
        badge: None,
    },
    ToolDef {
        id: LIST_FILES,
        name: "list_files",
        description: "Read-only file listing inside attached project folders",
        default_enabled: true,
        badge: None,
    },
    ToolDef {
        id: GREP_PROJECT,
        name: "grep_project",
        description: "Read-only content search inside attached project folders",
        default_enabled: true,
        badge: None,
    },
    ToolDef {
        id: SEARCH_SESSIONS,
        name: "search_sessions",
        description: "Search current and past session messages to restore context",
        default_enabled: true,
        badge: None,
    },
    ToolDef {
        id: REPO_MAP,
        name: "repo_map",
        description: "Compact symbol map of project source files injected at turn start to reduce blind discovery",
        default_enabled: true,
        badge: None,
    },
    ToolDef {
        id: CODEMODE,
        name: "codemode",
        description: "Experimental: run sandboxed QuickJS scripts to batch tool calls in parallel and return a concise summary. Disabled by default.",
        default_enabled: false,
        badge: Some("Experimental"),
    },
];

#[derive(Debug, Clone, Default)]
pub struct BuiltinPolicy {
    enabled: HashSet<String>,
}

impl BuiltinPolicy {
    /// Every built-in enabled, including the opt-in codemode switch. Tests use
    /// it for the full tool contour; the database default is four of five.
    #[allow(dead_code)]
    pub fn all_enabled() -> Self {
        Self {
            enabled: TOOLS.iter().map(|tool| tool.id.to_string()).collect(),
        }
    }

    pub fn enabled(&self, id: &str) -> bool {
        self.enabled.contains(id)
    }

    /// Test/support hook for policies that differ from the database defaults.
    #[allow(dead_code)]
    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        if enabled {
            if is_known(id) {
                self.enabled.insert(id.to_string());
            }
        } else {
            self.enabled.remove(id);
        }
    }

    /// Enabled tool ids in deterministic (sorted) order, for prompt snapshots
    /// and revision fingerprints.
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.enabled.iter().cloned().collect();
        ids.sort();
        ids
    }
}

pub fn is_known(id: &str) -> bool {
    TOOLS.iter().any(|tool| tool.id == id)
}

pub fn list(db: &Db) -> Result<Vec<BuiltinTool>, AppError> {
    let settings = db.settings_with_prefix("builtin_tool:")?;
    Ok(TOOLS
        .iter()
        .map(|tool| BuiltinTool {
            id: tool.id.to_string(),
            name: tool.name.to_string(),
            description: tool.description.to_string(),
            enabled: setting_enabled(&settings, tool.id, tool.default_enabled),
            badge: tool.badge.map(str::to_string),
        })
        .collect())
}

pub fn policy(db: &Db) -> Result<BuiltinPolicy, AppError> {
    let tools = list(db)?;
    Ok(BuiltinPolicy {
        enabled: tools
            .into_iter()
            .filter(|tool| tool.enabled)
            .map(|tool| tool.id)
            .collect(),
    })
}

/// The effective policy of one project: the global policy plus the project's
/// overrides. Unknown ids are ignored at resolution time; `true` adds a tool and
/// `false` removes one.
pub fn policy_for(
    db: &Db,
    overrides: &std::collections::BTreeMap<String, bool>,
) -> Result<BuiltinPolicy, AppError> {
    let mut policy = policy(db)?;
    for (id, enabled) in overrides {
        if !is_known(id) {
            continue;
        }
        if *enabled {
            policy.enabled.insert(id.clone());
        } else {
            policy.enabled.remove(id);
        }
    }
    Ok(policy)
}

pub fn set_enabled(db: &Db, id: &str, enabled: bool) -> Result<(), AppError> {
    if !is_known(id) {
        return Err(AppError::denied(format!("Unknown built-in tool: {id}")));
    }
    db.set_setting(
        &format!("builtin_tool:{id}"),
        if enabled { "1" } else { "0" },
    )
}

fn setting_enabled(settings: &[(String, String)], id: &str, default_enabled: bool) -> bool {
    settings
        .iter()
        .find(|(key, _)| key == &format!("builtin_tool:{id}"))
        .map(|(_, value)| value != "0")
        .unwrap_or(default_enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_enabled_by_default_and_toggle_persists() {
        let db = Db::open_in_memory().expect("db");
        let tools = list(&db).expect("tools");
        assert_eq!(tools.len(), 7);
        assert_eq!(tools.iter().filter(|tool| tool.enabled).count(), 6);
        let codemode = tools
            .iter()
            .find(|tool| tool.id == CODEMODE)
            .expect("codemode tool");
        assert!(!codemode.enabled, "codemode is opt-in");
        assert_eq!(codemode.badge.as_deref(), Some("Experimental"));

        set_enabled(&db, ANALYZE_FILE, false).expect("disable");
        let tools = list(&db).expect("tools");
        assert!(
            !tools
                .iter()
                .find(|tool| tool.id == ANALYZE_FILE)
                .expect("tool")
                .enabled
        );
        let builtin_policy = policy(&db).expect("policy");
        assert!(builtin_policy.enabled(SEARCH_SESSIONS));
        assert!(!builtin_policy.enabled(CODEMODE));
        assert_eq!(
            builtin_policy.ids(),
            vec![
                GREP_PROJECT.to_string(),
                LIST_FILES.to_string(),
                OFFICE_TOOLS.to_string(),
                REPO_MAP.to_string(),
                SEARCH_SESSIONS.to_string()
            ]
        );

        set_enabled(&db, CODEMODE, true).expect("enable codemode");
        let enabled = policy(&db).expect("policy");
        assert!(enabled.enabled(CODEMODE));
        assert_eq!(
            enabled.ids(),
            vec![
                CODEMODE.to_string(),
                GREP_PROJECT.to_string(),
                LIST_FILES.to_string(),
                OFFICE_TOOLS.to_string(),
                REPO_MAP.to_string(),
                SEARCH_SESSIONS.to_string()
            ]
        );
        assert!(set_enabled(&db, "unknown", true).is_err());
    }

    #[test]
    fn project_overrides_apply_after_the_global_policy_and_ignore_unknown_ids() {
        let db = Db::open_in_memory().expect("db");
        set_enabled(&db, ANALYZE_FILE, false).expect("disable analyze");
        let mut overrides = std::collections::BTreeMap::new();
        overrides.insert(SEARCH_SESSIONS.to_string(), false);
        overrides.insert(ANALYZE_FILE.to_string(), true);
        overrides.insert(CODEMODE.to_string(), true);
        overrides.insert("unknown_tool".to_string(), true);

        let policy = policy_for(&db, &overrides).expect("policy");
        assert!(!policy.enabled(SEARCH_SESSIONS));
        assert!(policy.enabled(ANALYZE_FILE));
        assert!(policy.enabled(LIST_FILES));
        assert!(policy.enabled(CODEMODE));
        assert_eq!(
            policy.ids(),
            vec![
                ANALYZE_FILE.to_string(),
                CODEMODE.to_string(),
                GREP_PROJECT.to_string(),
                LIST_FILES.to_string(),
                OFFICE_TOOLS.to_string(),
                REPO_MAP.to_string()
            ]
        );

        let mut only_unknown = std::collections::BTreeMap::new();
        only_unknown.insert("unknown_tool".to_string(), true);
        assert_eq!(
            policy_for(&db, &only_unknown).expect("policy").ids(),
            super::policy(&db).expect("base").ids(),
            "unknown keys never change the policy"
        );
    }
}
