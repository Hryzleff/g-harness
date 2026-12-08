use std::path::{Path, PathBuf};

use crate::db::Db;
use crate::error::AppError;
use crate::limits;
use crate::models::{BreakdownItem, BudgetBar, McpServer, Project, ProjectContextBreakdown, Skill};

pub struct ProjectContextSnapshot {
    pub breakdown: ProjectContextBreakdown,
    pub system_prompt: String,
    pub working_dir: Option<PathBuf>,
}

struct DiscoveredFile {
    path: PathBuf,
    kind: &'static str,
    content: String,
    tokens: u32,
}

pub fn build(db: &Db, project_id: &str) -> Result<ProjectContextSnapshot, AppError> {
    let project = db.project(project_id)?;
    let skills = crate::skills::discover(db.config_dir(), Some(&project));
    let servers = db.mcp_servers()?;
    build_from(project, skills, servers)
}

fn build_from(
    project: Project,
    all_skills: Vec<Skill>,
    all_servers: Vec<McpServer>,
) -> Result<ProjectContextSnapshot, AppError> {
    let enabled: std::collections::HashSet<&str> = project
        .enabled_skill_ids
        .iter()
        .map(String::as_str)
        .collect();
    let active_skills: Vec<Skill> = all_skills
        .iter()
        .filter(|skill| skill.enabled && enabled.contains(skill.id.as_str()))
        .filter(|skill| {
            skill.scope == "global" || skill.project_id.as_deref() == Some(project.id.as_str())
        })
        .cloned()
        .collect();

    let discovered = scan_folders(&project.folders);
    let discovered_files: Vec<String> = discovered
        .iter()
        .map(|file| file.path.display().to_string())
        .collect();

    let mut rule_items: Vec<BreakdownItem> = Vec::new();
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
        rule_items.push(BreakdownItem {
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
        });
    }

    let mut rules_used: u32 = rule_items.iter().map(|item| item.tokens).sum();
    let mut warning = None;
    if rules_used > project.rules_token_budget {
        // Replace large rule files with path pointers until the budget fits.
        let mut file_indexes: Vec<usize> = rule_items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.path.is_some() && !item.demoted)
            .map(|(index, _)| index)
            .collect();
        file_indexes.sort_by_key(|index| std::cmp::Reverse(rule_items[*index].tokens));
        for index in file_indexes {
            if rules_used <= project.rules_token_budget {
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
            rules_used, project.rules_token_budget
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

    let project_servers: Vec<&McpServer> = all_servers
        .iter()
        .filter(|server| server.enabled && project.mcp_ids.contains(&server.id))
        .collect();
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
    let rules_bar = bar(rules_used, project.rules_token_budget, rule_items.clone());
    let skills_bar = bar(
        skills_used,
        project.customizations_token_budget,
        skill_items.clone(),
    );
    let mcp_bar = bar(
        mcp_used,
        project.customizations_token_budget,
        mcp_items.clone(),
    );
    let other_bar = bar(
        other_used,
        project.customizations_token_budget,
        skill_items.into_iter().chain(mcp_items).collect(),
    );

    let working_dir = project
        .folders
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_dir());

    let system_prompt = compose_system_prompt(
        &project,
        &rule_items,
        &discovered,
        &active_skills,
        &project_servers,
        working_dir.as_deref(),
    );

    Ok(ProjectContextSnapshot {
        breakdown: ProjectContextBreakdown {
            project_id: project.id,
            folders: project.folders,
            rules: rules_bar,
            skills: skills_bar,
            mcp_tools: mcp_bar,
            other: other_bar,
            discovered_files,
            warning,
        },
        system_prompt,
        working_dir,
    })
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
    project: &Project,
    rules: &[BreakdownItem],
    discovered: &[DiscoveredFile],
    skills: &[Skill],
    servers: &[&McpServer],
    working_dir: Option<&Path>,
) -> String {
    let mut prompt = String::new();
    prompt.push_str("\n\n## Project\n");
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

    prompt.push_str("\n## Rules\n");
    for item in rules {
        if item.source == "project-rules" {
            prompt.push_str(&format!("### {}\n{}\n", item.label, project.rules_markdown));
        }
    }
    for file in discovered.iter() {
        let item = rules
            .iter()
            .find(|item| item.path.as_deref() == Some(file.path.to_string_lossy().as_ref()));
        if let Some(item) = item {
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

    prompt.push_str("\n## Project MCP connectors\n");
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

    prompt.push_str(
        "\n## Sandbox limits\n\
         - Read files only inside project folders.\n\
         - Writing, deletion, and arbitrary bash are disabled.\n\
         - Never output tokens, passwords, or personal identifiers; they are masked.\n",
    );
    prompt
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
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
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

    #[test]
    fn system_prompt_lists_active_skills_once_with_their_skill_md_path() {
        let root = std::env::temp_dir().join(format!("gh-prompt-{}", uuid::Uuid::new_v4()));
        let skill_dir = write_skill(&root, "csv-audit", "Quick CSV audit");
        let skill_md = skill_dir.join("SKILL.md");
        write_skill(&root, "hidden", "Hidden skill");
        let mut project = project_in(&root);
        let db = Db::open_in_memory().expect("db");

        let disabled = crate::skills::discover(db.config_dir(), Some(&project));
        let snapshot = build_from(project.clone(), disabled, Vec::new()).expect("context");
        assert!(!snapshot.system_prompt.contains("Quick CSV audit"));
        assert!(!snapshot.system_prompt.contains("Hidden skill"));

        project.enabled_skill_ids = vec![crate::skills::skill_id("repo", None, &skill_dir)];
        let mut skills = crate::skills::discover(db.config_dir(), Some(&project));
        // The same file can be reported twice when folders overlap.
        skills.extend(crate::skills::discover(db.config_dir(), Some(&project)));
        let snapshot = build_from(project.clone(), skills, Vec::new()).expect("context");
        let path = skill_md.display().to_string();
        assert_eq!(snapshot.system_prompt.matches(&path).count(), 1);
        assert!(snapshot.system_prompt.contains("Quick CSV audit"));
        assert!(!snapshot.system_prompt.contains("Hidden skill"));

        let _ = std::fs::remove_dir_all(root);
    }
}
