use std::path::{Path, PathBuf};

use crate::db::Db;
use crate::error::AppError;
use crate::limits;
use crate::models::{BreakdownItem, BudgetBar, McpServer, Project, ProjectContextBreakdown, Skill};

pub struct ProjectContextSnapshot {
    pub breakdown: ProjectContextBreakdown,
    pub system_prompt: String,
    pub working_dir: Option<PathBuf>,
    /// The enabled skills of this profile. Their `SKILL.md` directories join the
    /// read allowlist so a skill outside the project folders stays readable.
    pub active_skills: Vec<Skill>,
}

struct DiscoveredFile {
    path: PathBuf,
    kind: &'static str,
    content: String,
    tokens: u32,
}

pub fn build(db: &Db, project_id: &str) -> Result<ProjectContextSnapshot, AppError> {
    let project = db.project(project_id)?;
    build_session(db, Some(&project), &project.mcp_ids)
}

/// The single context path: a project chat gets that profile, a chat without a
/// project gets the global profile (global rules plus globally enabled skills).
/// `mcp_ids` are the effective IDs the spawned process will expose, so the
/// prompt and the breakdown name exactly those servers and nothing else.
pub fn build_session(
    db: &Db,
    project: Option<&Project>,
    mcp_ids: &[String],
) -> Result<ProjectContextSnapshot, AppError> {
    match project {
        Some(project) => build_project(db, project, mcp_ids),
        None => build_global(db, mcp_ids),
    }
}

pub fn build_global(db: &Db, mcp_ids: &[String]) -> Result<ProjectContextSnapshot, AppError> {
    let global_rules = db.global_rules_markdown()?;
    let enabled = db.global_enabled_skill_ids()?;
    let mut skills = crate::skills::discover(db.config_dir(), None);
    for skill in &mut skills {
        skill.enabled = enabled.iter().any(|id| id == &skill.id);
    }
    let reversible = db.project_masking(None)?.reversible;
    build_from(
        None,
        global_rules,
        skills,
        crate::mcp_registry::active_servers(db, mcp_ids)?,
        reversible,
    )
}

fn build_project(
    db: &Db,
    project: &Project,
    mcp_ids: &[String],
) -> Result<ProjectContextSnapshot, AppError> {
    let global_rules = db.global_rules_markdown()?;
    let skills = crate::skills::discover(db.config_dir(), Some(project));
    let reversible = db.project_masking(Some(project.id.as_str()))?.reversible;
    build_from(
        Some(project),
        global_rules,
        skills,
        crate::mcp_registry::active_servers(db, mcp_ids)?,
        reversible,
    )
}

fn build_from(
    project: Option<&Project>,
    global_rules: String,
    all_skills: Vec<Skill>,
    all_servers: Vec<McpServer>,
    reversible_masking: bool,
) -> Result<ProjectContextSnapshot, AppError> {
    let active_skills: Vec<Skill> = all_skills
        .iter()
        .filter(|skill| skill.enabled)
        .filter(|skill| match project {
            Some(project) => {
                skill.scope == "global" || skill.project_id.as_deref() == Some(project.id.as_str())
            }
            None => true,
        })
        .cloned()
        .collect();

    let mut discovered = project
        .map(|project| scan_folders(&project.folders))
        .unwrap_or_default();
    if let Some(project) = project {
        discovered.retain(|file| !is_rule_file_disabled(&file.path, &project.disabled_rule_files));
    }
    let discovered_files: Vec<String> = discovered
        .iter()
        .map(|file| file.path.display().to_string())
        .collect();

    let mut rule_items: Vec<BreakdownItem> = Vec::new();
    match project {
        Some(project) => {
            if !project.rules_markdown.trim().is_empty() {
                rule_items.push(BreakdownItem {
                    label: "Project rules".into(),
                    source: "project-rules".into(),
                    tokens: estimate(&project.rules_markdown),
                    path: None,
                    demoted: false,
                    note: Some("Edited in project settings".into()),
                });
            }
            for file in discovered.iter() {
                rule_items.push(rule_item(file));
            }
            if project.inherit_global_rules && !global_rules.trim().is_empty() {
                rule_items.push(global_rules_item(&global_rules));
            }
        }
        None => {
            if !global_rules.trim().is_empty() {
                rule_items.push(global_rules_item(&global_rules));
            }
        }
    }

    let rules_budget = project
        .map(|project| project.rules_token_budget)
        .unwrap_or(GLOBAL_TOKEN_BUDGET);
    let customizations_budget = project
        .map(|project| project.customizations_token_budget)
        .unwrap_or(GLOBAL_TOKEN_BUDGET);

    let mut rules_used: u32 = rule_items.iter().map(|item| item.tokens).sum();
    let mut warning = None;
    if rules_used > rules_budget {
        // Replace large rule files with path pointers until the budget fits.
        let mut file_indexes: Vec<usize> = rule_items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.path.is_some() && !item.demoted)
            .map(|(index, _)| index)
            .collect();
        file_indexes.sort_by_key(|index| std::cmp::Reverse(rule_items[*index].tokens));
        for index in file_indexes {
            if rules_used <= rules_budget {
                break;
            }
            let pointer_tokens = estimate(&format!(
                "[path pointer] {}",
                rule_items[index].path.clone().unwrap_or_default()
            ));
            rules_used = rules_used.saturating_sub(rule_items[index].tokens) + pointer_tokens;
            rule_items[index].tokens = pointer_tokens;
            rule_items[index].demoted = true;
            rule_items[index].note =
                Some("File demoted to a path pointer because of the budget".into());
        }
        warning = Some(format!(
            "Rules budget exceeded: {} of {} tokens. Large files were replaced with path pointers.",
            rules_used, rules_budget
        ));
    }

    let skill_items: Vec<BreakdownItem> = active_skills
        .iter()
        .map(|skill| BreakdownItem {
            label: skill.name.clone(),
            source: "skill".into(),
            tokens: estimate(&format!("{} {}", skill.name, skill.description)),
            path: skill.path.as_ref().map(|path| path.display().to_string()),
            demoted: false,
            note: Some(format!(
                "{} · {}",
                if skill.scope == "global" {
                    "Global"
                } else {
                    "Project"
                },
                skill.description
            )),
        })
        .collect();
    let skills_used: u32 = skill_items.iter().map(|item| item.tokens).sum();

    // The caller already resolved the effective selection through
    // `mcp_registry::active_servers`: enabled servers whose ids the session (or
    // its project) selected. Listing the raw catalog here would name servers
    // the spawned process does not expose.
    let project_servers: Vec<&McpServer> = all_servers.iter().collect();
    let mcp_items: Vec<BreakdownItem> = project_servers
        .iter()
        .map(|server| BreakdownItem {
            label: server.name.clone(),
            source: "mcp".into(),
            tokens: estimate(&format!(
                "{} {} {}",
                server.name,
                server.description,
                server.tools.join(" ")
            )),
            path: None,
            demoted: false,
            note: Some(server.tools.join(", ")),
        })
        .collect();
    let mcp_used: u32 = mcp_items.iter().map(|item| item.tokens).sum();

    let other_used = skills_used + mcp_used;
    let rules_bar = bar(rules_used, rules_budget, rule_items.clone());
    let skills_bar = bar(skills_used, customizations_budget, skill_items.clone());
    let mcp_bar = bar(mcp_used, customizations_budget, mcp_items.clone());
    let other_bar = bar(
        other_used,
        customizations_budget,
        skill_items.into_iter().chain(mcp_items).collect(),
    );

    let folders = project
        .map(|project| project.folders.clone())
        .unwrap_or_default();
    let working_dir = folders.iter().map(PathBuf::from).find(|path| path.is_dir());

    let mut system_prompt = compose_system_prompt(
        project,
        &global_rules,
        &rule_items,
        &discovered,
        &active_skills,
        &project_servers,
        working_dir.as_deref(),
    );
    if reversible_masking {
        if !system_prompt.is_empty() {
            system_prompt.push_str("\n\n");
        }
        system_prompt.push_str(crate::masking::REVERSIBLE_PROMPT_NOTE);
    }

    Ok(ProjectContextSnapshot {
        breakdown: ProjectContextBreakdown {
            project_id: project
                .map(|project| project.id.clone())
                .unwrap_or_else(|| "global".into()),
            folders,
            rules: rules_bar,
            skills: skills_bar,
            mcp_tools: mcp_bar,
            other: other_bar,
            discovered_files,
            warning,
        },
        system_prompt,
        working_dir,
        active_skills: active_skills.clone(),
    })
}

const GLOBAL_TOKEN_BUDGET: u32 = 20_000;

fn rule_item(file: &DiscoveredFile) -> BreakdownItem {
    BreakdownItem {
        label: file
            .path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| file.path.display().to_string()),
        source: file.kind.into(),
        tokens: file.tokens,
        path: Some(file.path.display().to_string()),
        demoted: false,
        note: None,
    }
}

fn global_rules_item(markdown: &str) -> BreakdownItem {
    BreakdownItem {
        label: "Global rules".into(),
        source: "global-rules".into(),
        tokens: estimate(markdown),
        path: None,
        demoted: false,
        note: Some("Set in Settings > Rules".into()),
    }
}

fn bar(used: u32, budget: u32, items: Vec<BreakdownItem>) -> BudgetBar {
    let percent = if budget == 0 {
        0.0
    } else {
        (used as f64 / budget as f64) * 100.0
    };
    BudgetBar {
        used,
        budget,
        percent,
        items,
    }
}

fn compose_system_prompt(
    project: Option<&Project>,
    global_rules: &str,
    rules: &[BreakdownItem],
    discovered: &[DiscoveredFile],
    skills: &[Skill],
    servers: &[&McpServer],
    working_dir: Option<&Path>,
) -> String {
    let mut prompt = String::new();
    prompt.push_str("\n\n## Project\n");
    match project {
        Some(project) => {
            prompt.push_str(&format!("Name: {}\n", project.name));
            if !project.description.trim().is_empty() {
                prompt.push_str(&format!("Description: {}\n", project.description));
            }
            if let Some(dir) = working_dir {
                prompt.push_str(&format!("Working directory: {}\n", dir.display()));
            }
            if project.folders.is_empty() {
                prompt.push_str("No project folders attached.\n");
            } else {
                prompt.push_str(&format!(
                    "Project folders: {}\n",
                    project.folders.join(", ")
                ));
            }
        }
        None => {
            prompt.push_str("Name: Global profile\n");
            prompt.push_str("No project folders attached.\n");
        }
    }

    prompt.push_str("\n## Rules\n");
    // The marker is part of the model-visible rules text on purpose: toggling
    // inheritance must change the prompt even when both Markdown texts are empty.
    prompt.push_str(match project {
        Some(project) if project.inherit_global_rules => "Global rules: inherited.\n",
        Some(_) => "Global rules: not inherited.\n",
        None => "Global rules: global profile.\n",
    });
    for item in rules {
        match item.source.as_str() {
            "project-rules" => {
                let markdown = project
                    .map(|project| project.rules_markdown.as_str())
                    .unwrap_or_default();
                prompt.push_str(&format!("### {}\n{}\n", item.label, markdown));
            }
            "global-rules" => {
                prompt.push_str(&format!("### {}\n{}\n", item.label, global_rules));
            }
            _ => {
                let file = discovered.iter().find(|file| {
                    item.path.as_deref() == Some(file.path.to_string_lossy().as_ref())
                });
                let Some(file) = file else { continue };
                if item.demoted {
                    prompt.push_str(&format!(
                        "### {} (path pointer)\nFull text was not loaded because of the budget. Path: {}\n",
                        item.label,
                        file.path.display()
                    ));
                } else {
                    prompt.push_str(&format!(
                        "### {} ({})\n{}\n",
                        item.label,
                        file.path.display(),
                        file.content
                    ));
                }
            }
        }
    }

    prompt.push_str("\n## Skills\n");
    let skill_block = crate::skills::prompt_block(skills);
    if skill_block.is_empty() {
        prompt.push_str("No active skills.\n");
    } else {
        prompt.push_str(
            "Only metadata is loaded (progressive loading). Apply a skill when its description matches the task.\n",
        );
        prompt.push_str(&skill_block);
        prompt.push('\n');
    }

    if project.is_some() {
        prompt.push_str("\n## Project MCP connectors\n");
    } else {
        prompt.push_str("\n## MCP connectors\n");
    }
    if servers.is_empty() {
        prompt.push_str("No external MCP is configured.\n");
    } else {
        for server in servers {
            prompt.push_str(&format!(
                "- **{}**: {}. Tools: {}\n",
                server.name,
                server.description,
                server.tools.join(", ")
            ));
        }
    }

    // Rights and roots are not repeated here: `## Execution mode` and
    // `## Sandbox` are built from the live policy in the bridge and are the only
    // description of what the agent may do. A stale "bash is disabled" line next
    // to a working sandbox list is a contradiction the model cannot resolve.
    prompt
}

/// `disabled_rule_files` stores absolute paths; a stored path matches when the
/// raw text or the canonical path is the same as the scanned file.
fn is_rule_file_disabled(path: &Path, disabled: &[String]) -> bool {
    if disabled.is_empty() {
        return false;
    }
    let path_text = path.display().to_string();
    let canonical = std::fs::canonicalize(path).ok();
    disabled.iter().any(|stored| {
        if stored == &path_text {
            return true;
        }
        match (&canonical, std::fs::canonicalize(stored).ok()) {
            (Some(left), Some(right)) => left == &right,
            _ => false,
        }
    })
}

/// Only `<folder>/.g-harness/rules/*.md` is a rule file. Foreign harness
/// files (`AGENTS.md`, `CLAUDE.md`, `.pi/rules`) are never read.
fn scan_folders(folders: &[String]) -> Vec<DiscoveredFile> {
    let mut result = Vec::new();
    for folder in folders {
        let root = Path::new(folder);
        if !root.is_dir() {
            continue;
        }
        collect_dir(
            &root.join(".g-harness").join("rules"),
            "rules-file",
            &mut result,
        );
    }
    result.sort_by(|a, b| a.path.cmp(&b.path));
    result.dedup_by(|a, b| a.path == b.path);
    result
}

fn collect_dir(dir: &Path, kind: &'static str, result: &mut Vec<DiscoveredFile>) {
    let Ok(root) = std::fs::canonicalize(dir) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if crate::security::canonical_within(&root, &path).is_none() {
            continue;
        }
        if path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("md") {
            if let Some(file) = read_rule(&path, kind) {
                result.push(file);
            }
        }
    }
}

fn read_rule(path: &Path, kind: &'static str) -> Option<DiscoveredFile> {
    let content = read_limited(path)?;
    Some(DiscoveredFile {
        path: path.to_path_buf(),
        kind,
        tokens: estimate(&content),
        content,
    })
}

fn read_limited(path: &Path) -> Option<String> {
    let metadata = std::fs::metadata(path).ok()?;
    if metadata.len() > limits::MAX_FILE_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn estimate(text: &str) -> u32 {
    (text.chars().count() / 4).max(1) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CreateProjectInput, UpdateProjectInput};

    #[test]
    fn hermetic_rule_scan_reads_only_owned_rules() {
        let root = std::env::temp_dir().join(format!("g-harness-project-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join(".pi").join("rules")).unwrap();
        std::fs::create_dir_all(root.join(".g-harness").join("rules")).unwrap();
        std::fs::write(root.join("AGENTS.md"), "Leaked agent rules").unwrap();
        std::fs::write(root.join("CLAUDE.md"), "Leaked claude rules").unwrap();
        std::fs::write(
            root.join(".pi").join("rules").join("leak.md"),
            "Leaked pi rule",
        )
        .unwrap();
        let owned = root.join(".g-harness").join("rules").join("owned.md");
        std::fs::write(&owned, "Owned rule").unwrap();

        let db = Db::open_in_memory().expect("db");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Test project".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project");
        db.add_project_folder(&project.id, &root.display().to_string())
            .expect("folder");
        let context = build(&db, &project.id).expect("context");

        assert!(context.system_prompt.contains("owned.md"));
        assert!(context.system_prompt.contains("Owned rule"));
        assert!(!context.system_prompt.contains("AGENTS"));
        assert!(!context.system_prompt.contains("CLAUDE"));
        assert!(!context.system_prompt.contains("leak.md"));
        assert!(!context.system_prompt.contains("Leaked"));
        assert_eq!(
            context.breakdown.discovered_files,
            vec![owned.display().to_string()]
        );
        assert!(context
            .breakdown
            .rules
            .items
            .iter()
            .any(|item| item.source == "rules-file"));

        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn hermetic_rule_scan_skips_symlinks_that_escape_the_owned_root() {
        use std::os::unix::fs::symlink;

        let root = std::env::temp_dir().join(format!("g-harness-project-{}", uuid::Uuid::new_v4()));
        let outside =
            std::env::temp_dir().join(format!("g-harness-outside-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join(".g-harness").join("rules")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.md"), "Secret rule").unwrap();
        symlink(
            outside.join("secret.md"),
            root.join(".g-harness").join("rules").join("leak.md"),
        )
        .unwrap();
        std::fs::write(
            root.join(".g-harness").join("rules").join("owned.md"),
            "Owned rule",
        )
        .unwrap();

        let db = Db::open_in_memory().expect("db");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Test project".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project");
        db.add_project_folder(&project.id, &root.display().to_string())
            .expect("folder");
        let context = build(&db, &project.id).expect("context");

        assert!(context.system_prompt.contains("Owned rule"));
        assert!(!context.system_prompt.contains("Secret rule"));
        assert_eq!(
            context.breakdown.discovered_files,
            vec![root
                .join(".g-harness")
                .join("rules")
                .join("owned.md")
                .display()
                .to_string()]
        );

        let _ = std::fs::remove_dir_all(outside);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn large_owned_rule_files_are_demoted_to_path_pointers() {
        let root = std::env::temp_dir().join(format!("g-harness-project-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join(".g-harness").join("rules")).unwrap();
        std::fs::write(
            root.join(".g-harness").join("rules").join("huge.md"),
            "# Rules\n\n".to_string() + &"Long rule. ".repeat(4000),
        )
        .unwrap();

        let db = Db::open_in_memory().expect("db");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Test project".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project");
        db.add_project_folder(&project.id, &root.display().to_string())
            .expect("folder");
        let context = build(&db, &project.id).expect("context");
        assert!(context.breakdown.warning.is_none());

        db.update_project(
            &project.id,
            &UpdateProjectInput {
                name: None,
                description: None,
                rules_markdown: None,
                rules_token_budget: Some(100),
                customizations_token_budget: None,
                mcp_ids: None,
                sort_order: None,
                inherit_global_rules: None,
                disabled_rule_files: None,
                default_connection_id: None,
                default_model_id: None,
                default_thinking_level: None,
                default_execution_mode: None,
                builtin_overrides: None,
            },
        )
        .expect("budget");
        let context = build(&db, &project.id).expect("context");
        assert!(context.breakdown.warning.is_some());
        assert!(context.breakdown.rules.items.iter().any(|item| item
            .path
            .as_ref()
            .is_some_and(|path| path.ends_with("huge.md"))
            && item.demoted));

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_prompt_never_claims_that_bash_and_writing_are_disabled() {
        // The customizations addendum used to end with a `## Sandbox limits`
        // block that contradicted the live execution mode and the real sandbox
        // roots the bridge appends after it.
        let root = std::env::temp_dir().join(format!("gh-prompt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("root");
        let project = project_in(&root);

        let snapshot = build_from(Some(&project), String::new(), Vec::new(), Vec::new(), false)
            .expect("context");

        assert!(!snapshot.system_prompt.contains("## Sandbox limits"));
        assert!(!snapshot
            .system_prompt
            .contains("Writing, deletion, and arbitrary bash are disabled"));
        // The sections that do describe the run are still there: the MCP catalog
        // is the last thing the addendum writes.
        assert!(snapshot.system_prompt.contains("## Project MCP connectors"));
        assert!(snapshot
            .system_prompt
            .trim_end()
            .ends_with("No external MCP is configured."));

        let _ = std::fs::remove_dir_all(root);
    }

    fn project_in(root: &Path) -> Project {
        Project {
            id: "prj-prompt".into(),
            name: "Prompt".into(),
            description: String::new(),
            folders: vec![root.display().to_string()],
            mcp_ids: Vec::new(),
            enabled_skill_ids: Vec::new(),
            rules_markdown: String::new(),
            rules_token_budget: 20000,
            customizations_token_budget: 20000,
            inherit_global_rules: true,
            disabled_rule_files: Vec::new(),
            default_connection_id: None,
            default_model_id: None,
            default_thinking_level: None,
            default_execution_mode: None,
            builtin_overrides: std::collections::BTreeMap::new(),
            sort_order: 0,
            chat_count: 0,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn write_skill(root: &Path, slug: &str, description: &str) -> PathBuf {
        let dir = root.join(".g-harness").join("skills").join(slug);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("SKILL.md");
        std::fs::write(
            &path,
            format!("---\nname: {slug}\ndescription: {description}\n---\nUse it.\n"),
        )
        .unwrap();
        dir
    }

    fn empty_update() -> UpdateProjectInput {
        UpdateProjectInput {
            name: None,
            description: None,
            rules_markdown: None,
            rules_token_budget: None,
            customizations_token_budget: None,
            mcp_ids: None,
            sort_order: None,
            inherit_global_rules: None,
            disabled_rule_files: None,
            default_connection_id: None,
            default_model_id: None,
            default_thinking_level: None,
            default_execution_mode: None,
            builtin_overrides: None,
        }
    }

    #[test]
    fn project_profile_controls_global_rules_and_the_prompt_marker() {
        let db = Db::open_in_memory().expect("db");
        db.set_global_rules("GLOBAL-RULE-TEXT").expect("global");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Inherit".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project");
        db.update_project(
            &project.id,
            &UpdateProjectInput {
                rules_markdown: Some("PROJECT-RULE-TEXT".into()),
                ..empty_update()
            },
        )
        .expect("rules");

        db.set_project_inherit_global_rules(&project.id, false)
            .expect("detach");
        let project = db.project(&project.id).expect("project");
        let without = build_session(&db, Some(&project), &project.mcp_ids).expect("context");
        assert!(without.system_prompt.contains("PROJECT-RULE-TEXT"));
        assert!(!without.system_prompt.contains("GLOBAL-RULE-TEXT"));
        assert!(without.system_prompt.contains("not inherited"));

        db.set_project_inherit_global_rules(&project.id, true)
            .expect("inherit");
        let project = db.project(&project.id).expect("project");
        let with = build_session(&db, Some(&project), &project.mcp_ids).expect("context");
        assert!(with.system_prompt.contains("PROJECT-RULE-TEXT"));
        assert!(with.system_prompt.contains("GLOBAL-RULE-TEXT"));
        assert!(with.system_prompt.contains("inherited"));
        assert_ne!(
            without.system_prompt, with.system_prompt,
            "toggling inheritance must change the model-visible rules text"
        );

        // Even with both rule texts empty the marker keeps the toggle visible.
        db.set_global_rules("").expect("clear global");
        db.update_project(
            &project.id,
            &UpdateProjectInput {
                rules_markdown: Some(String::new()),
                ..empty_update()
            },
        )
        .expect("clear project");
        let project = db.project(&project.id).expect("project");
        let empty_inherit = build_session(&db, Some(&project), &project.mcp_ids).expect("context");
        db.set_project_inherit_global_rules(&project.id, false)
            .expect("detach");
        let empty_detached =
            build_session(&db, Some(&db.project(&project.id).expect("project")), &[])
                .expect("context");
        assert_ne!(empty_inherit.system_prompt, empty_detached.system_prompt);
    }

    #[test]
    fn disabled_rule_files_are_removed_from_breakdown_and_prompt() {
        let root = std::env::temp_dir().join(format!("gh-disabled-{}", uuid::Uuid::new_v4()));
        let rules = root.join(".g-harness").join("rules");
        std::fs::create_dir_all(&rules).expect("rules dir");
        let keep = rules.join("keep.md");
        let drop = rules.join("drop.md");
        std::fs::write(&keep, "KEPT-RULE").expect("keep");
        std::fs::write(&drop, "DROPPED-RULE").expect("drop");

        let db = Db::open_in_memory().expect("db");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Rules".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project");
        db.add_project_folder(&project.id, &root.display().to_string())
            .expect("folder");
        db.set_project_rule_file_disabled(&project.id, &drop.display().to_string(), true)
            .expect("disable");
        let project = db.project(&project.id).expect("project");
        let context = build_session(&db, Some(&project), &project.mcp_ids).expect("context");
        assert!(context.system_prompt.contains("KEPT-RULE"));
        assert!(!context.system_prompt.contains("DROPPED-RULE"));
        assert_eq!(
            context.breakdown.discovered_files,
            vec![keep.display().to_string()]
        );

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn global_build_uses_global_rules_and_only_enabled_global_skills() {
        let db = Db::open_in_memory().expect("db");
        db.set_global_rules("GLOBAL-RULES-BODY")
            .expect("global rules");
        for (slug, description) in [
            ("on-skill", "Enabled global skill"),
            ("off-skill", "Off global skill"),
        ] {
            let dir = db.config_dir().join("skills").join(slug);
            std::fs::create_dir_all(&dir).expect("skill dir");
            std::fs::write(
                dir.join("SKILL.md"),
                format!("---\nname: {slug}\ndescription: {description}\n---\nBody.\n"),
            )
            .expect("skill");
        }
        db.set_global_skill_enabled("global:on-skill", true)
            .expect("enable");

        let global = build_global(&db, &[]).expect("global context");
        assert_eq!(global.breakdown.project_id, "global");
        assert!(global.system_prompt.contains("GLOBAL-RULES-BODY"));
        assert!(global.system_prompt.contains("Enabled global skill"));
        assert!(!global.system_prompt.contains("Off global skill"));
        assert_eq!(
            global.system_prompt,
            build_session(&db, None, &[])
                .expect("session")
                .system_prompt
        );

        let _ = std::fs::remove_dir_all(db.config_dir());
    }

    #[test]
    fn prompt_and_breakdown_list_only_the_selected_mcp_servers() {
        let db = Db::open_in_memory().expect("db");
        for (id, name) in [
            ("mcp-selected", "Selected server"),
            ("mcp-unselected", "Unselected server"),
        ] {
            db.upsert_mcp_server(&crate::models::McpServerInput {
                id: Some(id.into()),
                name: name.into(),
                transport: "stdio".into(),
                command: Some("node".into()),
                args: Vec::new(),
                url: None,
                env: serde_json::json!({}),
                headers: serde_json::json!({}),
                enabled: true,
                exposure: None,
            })
            .expect("managed server");
        }
        let selected = vec!["mcp-selected".to_string()];

        // A chat without a project but with a session-level selection names the
        // selected server and nothing else, even though both are enabled.
        let global = build_session(&db, None, &selected).expect("global context");
        assert!(global.system_prompt.contains("Selected server"));
        assert!(!global.system_prompt.contains("Unselected server"));
        let labels: Vec<&str> = global
            .breakdown
            .mcp_tools
            .items
            .iter()
            .map(|item| item.label.as_str())
            .collect();
        assert_eq!(labels, vec!["Selected server"]);

        // The project wrapper resolves the project's own selection.
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Mcp".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: selected.clone(),
            })
            .expect("project");
        let project_context = build(&db, &project.id).expect("project context");
        assert!(project_context.system_prompt.contains("Selected server"));
        assert!(!project_context.system_prompt.contains("Unselected server"));

        // No selection: no MCP section entries at all, not the enabled catalog.
        let none = build_session(&db, None, &[]).expect("empty selection");
        assert!(!none.system_prompt.contains("Selected server"));
        assert!(!none.system_prompt.contains("Unselected server"));
        assert!(none.breakdown.mcp_tools.items.is_empty());
        assert!(none
            .system_prompt
            .contains("No external MCP is configured."));
    }

    #[test]
    fn system_prompt_lists_active_skills_once_with_their_skill_md_path() {
        let root = std::env::temp_dir().join(format!("gh-prompt-{}", uuid::Uuid::new_v4()));
        let skill_dir = write_skill(&root, "csv-audit", "Quick CSV audit");
        let skill_md = skill_dir.join("SKILL.md");
        write_skill(&root, "hidden", "Hidden skill");
        let mut project = project_in(&root);
        let db = Db::open_in_memory().expect("db");

        let disabled = crate::skills::discover(db.config_dir(), Some(&project));
        let snapshot = build_from(Some(&project), String::new(), disabled, Vec::new(), false)
            .expect("context");
        assert!(!snapshot.system_prompt.contains("Quick CSV audit"));
        assert!(!snapshot.system_prompt.contains("Hidden skill"));

        project.enabled_skill_ids = vec![crate::skills::skill_id("repo", None, &skill_dir)];
        let mut skills = crate::skills::discover(db.config_dir(), Some(&project));
        // The same file can be reported twice when folders overlap.
        skills.extend(crate::skills::discover(db.config_dir(), Some(&project)));
        let snapshot =
            build_from(Some(&project), String::new(), skills, Vec::new(), false).expect("context");
        let path = skill_md.display().to_string();
        assert_eq!(snapshot.system_prompt.matches(&path).count(), 1);
        assert!(snapshot.system_prompt.contains("Quick CSV audit"));
        assert!(!snapshot.system_prompt.contains("Hidden skill"));

        let _ = std::fs::remove_dir_all(root);
    }
}
