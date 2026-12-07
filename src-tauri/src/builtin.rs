use std::collections::HashSet;

use crate::db::Db;
use crate::error::AppError;
use crate::models::BuiltinTool;

pub const ANALYZE_FILE: &str = "analyze_file";
pub const LIST_FILES: &str = "list_files";
pub const GREP_PROJECT: &str = "grep_project";
pub const SEARCH_SESSIONS: &str = "search_sessions";

const TOOLS: [(&str, &str, &str); 4] = [
    (
        ANALYZE_FILE,
        "analyze_file",
        "Read-only CSV/TSV/JSON/SQL/MD analysis before the model call",
    ),
    (
        LIST_FILES,
        "list_files",
        "Read-only file listing inside attached project folders",
    ),
    (
        GREP_PROJECT,
        "grep_project",
        "Read-only content search inside attached project folders",
    ),
    (
        SEARCH_SESSIONS,
        "search_sessions",
        "Search current and past session messages to restore context",
    ),
];

#[derive(Debug, Clone, Default)]
pub struct BuiltinPolicy {
    enabled: HashSet<String>,
}

impl BuiltinPolicy {
    pub fn enabled(&self, id: &str) -> bool {
        self.enabled.contains(id)
    }

    pub fn any_files(&self) -> bool {
        self.enabled(LIST_FILES) || self.enabled(GREP_PROJECT)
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
    TOOLS.iter().any(|(tool_id, _, _)| *tool_id == id)
}

pub fn list(db: &Db) -> Result<Vec<BuiltinTool>, AppError> {
    let settings = db.settings_with_prefix("builtin_tool:")?;
    Ok(TOOLS
        .iter()
        .map(|(id, name, description)| BuiltinTool {
            id: (*id).to_string(),
            name: (*name).to_string(),
            description: (*description).to_string(),
            enabled: setting_enabled(&settings, id),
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

pub fn enabled_tools(policy: &BuiltinPolicy) -> Vec<BuiltinTool> {
    TOOLS
        .iter()
        .filter(|(id, _, _)| policy.enabled(id))
        .map(|(id, name, description)| BuiltinTool {
            id: (*id).to_string(),
            name: (*name).to_string(),
            description: (*description).to_string(),
            enabled: true,
        })
        .collect()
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

fn setting_enabled(settings: &[(String, String)], id: &str) -> bool {
    settings
        .iter()
        .find(|(key, _)| key == &format!("builtin_tool:{id}"))
        .map(|(_, value)| value != "0")
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_enabled_by_default_and_toggle_persists() {
        let db = Db::open_in_memory().expect("db");
        let tools = list(&db).expect("tools");
        assert_eq!(tools.len(), 4);
        assert!(tools.iter().all(|tool| tool.enabled));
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
        assert_eq!(
            builtin_policy.ids(),
            vec![
                GREP_PROJECT.to_string(),
                LIST_FILES.to_string(),
                SEARCH_SESSIONS.to_string()
            ]
        );
        assert!(set_enabled(&db, "unknown", true).is_err());
    }
}
