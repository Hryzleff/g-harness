use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::db::Db;
use crate::error::AppError;
use crate::models::{Project, SlashCommand};

#[derive(Debug, Clone)]
pub struct PromptFile {
    pub name: String,
    pub description: String,
    pub argument_hint: Option<String>,
    pub path: PathBuf,
}

/// Global slash prompts live in G Harness' own configuration directory.
pub fn global_prompts_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("prompts")
}

/// Project-owned prompt directories: the per-project store, then every
/// attached folder's `.g-harness/prompts`. No `.pi` or home fallback.
pub fn project_prompts_dirs(config_dir: &Path, project: &Project) -> Vec<PathBuf> {
    let mut dirs = vec![config_dir
        .join("projects")
        .join(&project.id)
        .join("prompts")];
    dirs.extend(
        project
            .folders
            .iter()
            .map(|folder| Path::new(folder).join(".g-harness").join("prompts")),
    );
    dirs
}

pub fn scan_dir(dir: &Path) -> Vec<PromptFile> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("md")
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|path| parse_prompt(&path))
        .collect()
}

fn parse_prompt(path: &Path) -> Option<PromptFile> {
    let content = std::fs::read_to_string(path).ok()?;
    let name = path.file_stem()?.to_string_lossy().to_string();
    let (meta, body) = split_frontmatter(&content);
    let description = meta
        .iter()
        .find(|(key, _)| key == "description")
        .map(|(_, value)| value.clone())
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            body.lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && !line.starts_with('#'))
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Native pi prompt template".to_string());
    let argument_hint = meta
        .iter()
        .find(|(key, _)| key == "argument-hint" || key == "argument_hint")
        .map(|(_, value)| value.clone())
        .filter(|value| !value.trim().is_empty());
    Some(PromptFile {
        name,
        description,
        argument_hint,
        path: path.to_path_buf(),
    })
}

fn split_frontmatter(content: &str) -> (Vec<(String, String)>, String) {
    let mut meta = Vec::new();
    let trimmed = content.strip_prefix('\u{feff}').unwrap_or(content);
    if !trimmed.starts_with("---") {
        return (meta, trimmed.to_string());
    }
    let mut lines = trimmed.lines();
    lines.next();
    let mut body_started = false;
    let mut body = String::new();
    for line in lines {
        if !body_started {
            if line.trim() == "---" {
                body_started = true;
                continue;
            }
            if let Some((key, value)) = line.split_once(':') {
                let value = value.trim().trim_matches(|c| c == '"' || c == '\'').trim();
                meta.push((key.trim().to_string(), value.to_string()));
            }
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    if !body_started {
        // Unclosed frontmatter: treat the whole file as the template body.
        return (Vec::new(), trimmed.to_string());
    }
    (meta, body)
}

/// Rebuilds the runtime prompt directory from G Harness' owned stores.
///
/// Global prompts win over project ones, then project stores and folders in
/// order. Nothing outside the owned directories is scanned.
pub fn copy_prompts(target: &Path, config_dir: &Path, project: Option<&Project>) -> usize {
    let _ = std::fs::remove_dir_all(target);
    std::fs::create_dir_all(target).ok();

    let mut sources: Vec<PathBuf> = scan_dir(&global_prompts_dir(config_dir))
        .into_iter()
        .map(|file| file.path)
        .collect();
    if let Some(project) = project {
        for dir in project_prompts_dirs(config_dir, project) {
            sources.extend(scan_dir(&dir).into_iter().map(|file| file.path));
        }
    }

    let mut copied_names: HashSet<String> = HashSet::new();
    let mut copied = 0;
    for source in sources {
        let Some(name) = source
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
        else {
            continue;
        };
        if !copied_names.insert(name.to_lowercase()) {
            continue;
        }
        if std::fs::copy(&source, target.join(&name)).is_ok() {
            copied += 1;
        }
    }
    copied
}

pub fn list(db: &Db, project_id: Option<&str>) -> Result<Vec<SlashCommand>, AppError> {
    let mut commands = vec![
        SlashCommand {
            name: "goal".into(),
            description: "Pin the session goal and inject it into the system prompt".into(),
            source: "Builtin".into(),
            kind: "builtin".into(),
            argument_hint: Some("<goal>".into()),
            path: None,
        },
        SlashCommand {
            name: "btw".into(),
            description: "Quick side question about project context without polluting history"
                .into(),
            source: "Builtin".into(),
            kind: "builtin".into(),
            argument_hint: Some("<question>".into()),
            path: None,
        },
    ];

    for file in scan_dir(&global_prompts_dir(db.config_dir())) {
        commands.push(prompt_command(file, "Global"));
    }

    let project = match project_id {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    if let Some(project) = &project {
        for dir in project_prompts_dirs(db.config_dir(), project) {
            for file in scan_dir(&dir) {
                commands.push(prompt_command(file, "Project"));
            }
        }
        push_skill_commands(&mut commands, active_skills(db, project)?);
    } else {
        let enabled = db.global_enabled_skill_ids()?;
        let skills = crate::skills::discover(db.config_dir(), None)
            .into_iter()
            .filter(|skill| enabled.iter().any(|id| id == &skill.id))
            .collect();
        push_skill_commands(&mut commands, skills);
    }

    let mut seen: HashSet<String> = HashSet::new();
    commands.retain(|command| seen.insert(command.name.to_lowercase()));
    Ok(commands)
}

pub(crate) fn slugify(value: &str) -> String {
    let mut slug = String::new();
    for ch in value.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            slug.push(ch);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_string()
}

fn prompt_command(file: PromptFile, source: &str) -> SlashCommand {
    SlashCommand {
        name: file.name,
        description: file.description,
        source: source.into(),
        kind: "prompt".into(),
        argument_hint: file.argument_hint,
        path: Some(file.path.display().to_string()),
    }
}

fn skill_command(skill: crate::models::Skill) -> SlashCommand {
    SlashCommand {
        name: format!("skill:{}", skill.slug),
        description: skill.description,
        source: if skill.scope == "global" {
            "Global".into()
        } else {
            "Project".into()
        },
        kind: "skill".into(),
        argument_hint: None,
        path: None,
    }
}

fn skill_scope_rank(scope: &str) -> u8 {
    match scope {
        "project" => 0,
        "repo" => 1,
        _ => 2,
    }
}

/// Project store, repo, then global before the case-insensitive dedupe, so a
/// project skill always shadows a same-slug repo or global skill in `/skill`.
fn push_skill_commands(commands: &mut Vec<SlashCommand>, mut skills: Vec<crate::models::Skill>) {
    skills.sort_by_key(|skill| skill_scope_rank(&skill.scope));
    commands.extend(skills.into_iter().map(skill_command));
}

fn active_skills(db: &Db, project: &Project) -> Result<Vec<crate::models::Skill>, AppError> {
    Ok(crate::skills::discover(db.config_dir(), Some(project))
        .into_iter()
        .filter(|skill| skill.enabled)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nv-slash-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_frontmatter_and_description() {
        let dir = temp_dir("parse");
        std::fs::write(
            dir.join("learn.md"),
            "---\ndescription: Persist reusable behaviors\nargument-hint: \"[focus]\"\n---\nBody text\n",
        )
        .unwrap();
        let files = scan_dir(&dir);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "learn");
        assert_eq!(files[0].description, "Persist reusable behaviors");
        assert_eq!(files[0].argument_hint.as_deref(), Some("[focus]"));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn project_in(root: &Path) -> Project {
        Project {
            id: "prj-prompts".into(),
            name: "Prompts".into(),
            description: String::new(),
            folders: vec![root.display().to_string()],
            mcp_ids: Vec::new(),
            enabled_skill_ids: Vec::new(),
            rules_markdown: String::new(),
            rules_token_budget: 20000,
            customizations_token_budget: 20000,
            sort_order: 0,
            chat_count: 0,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn write_prompt(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    #[test]
    fn no_project_list_shows_only_enabled_global_skills() {
        let db = Db::open_in_memory().expect("db");
        let config = db.config_dir().to_path_buf();
        let enabled = crate::skills::create(
            &config,
            "global",
            None,
            "deploy-checklist",
            "Deploy Checklist",
            "Checklist for global deploys",
            "Check the deploy.",
        )
        .expect("enabled skill");
        crate::skills::create(
            &config,
            "global",
            None,
            "disabled-skill",
            "Disabled Skill",
            "Must stay hidden",
            "Hidden.",
        )
        .expect("disabled skill");
        db.set_global_skill_enabled(&enabled.id, true)
            .expect("enable");

        let commands = list(&db, None).expect("list");

        let skill = commands
            .iter()
            .find(|command| command.name == "skill:deploy-checklist")
            .unwrap_or_else(|| panic!("enabled global skill missing: {commands:#?}"));
        assert_eq!(skill.kind, "skill");
        assert_eq!(skill.source, "Global");
        assert_eq!(skill.description, "Checklist for global deploys");
        assert!(
            !commands
                .iter()
                .any(|command| command.name == "skill:disabled-skill"),
            "disabled global skill leaked into the list: {commands:#?}"
        );

        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn project_skill_wins_a_global_slug_collision() {
        use crate::models::CreateProjectInput;

        let db = Db::open_in_memory().expect("db");
        let config = db.config_dir().to_path_buf();
        let repo = temp_dir("collision-repo");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Collision".into(),
                description: String::new(),
                folders: vec![repo.display().to_string()],
                mcp_ids: Vec::new(),
            })
            .expect("project");
        let global = crate::skills::create(
            &config,
            "global",
            None,
            "shared",
            "Global Shared",
            "Global copy",
            "Global body.",
        )
        .expect("global skill");
        let local = crate::skills::create(
            &config,
            "project",
            Some(&project.id),
            "shared",
            "Project Shared",
            "Project copy",
            "Project body.",
        )
        .expect("project skill");
        db.set_global_skill_enabled(&global.id, true)
            .expect("enable global");
        db.set_project_skill_enabled(&project.id, &global.id, true)
            .expect("enable global in project");
        db.set_project_skill_enabled(&project.id, &local.id, true)
            .expect("enable project");

        let commands = list(&db, Some(&project.id)).expect("list");
        let matches: Vec<&SlashCommand> = commands
            .iter()
            .filter(|command| command.name == "skill:shared")
            .collect();
        assert_eq!(
            matches.len(),
            1,
            "one command per case-insensitive slug: {commands:#?}"
        );
        assert_eq!(matches[0].source, "Project", "{commands:#?}");
        assert_eq!(matches[0].description, "Project copy", "{commands:#?}");

        let _ = std::fs::remove_dir_all(repo);
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn hermetic_prompt_list_reads_only_owned_directories() {
        use crate::models::CreateProjectInput;

        let db = Db::open_in_memory().expect("db");
        let config = db.config_dir();
        let repo = temp_dir("repo");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Prompts".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project");
        db.add_project_folder(&project.id, &repo.display().to_string())
            .expect("folder");
        let project = db.project(&project.id).expect("reload");

        write_prompt(&config.join("prompts/global.md"), "global");
        write_prompt(
            &config
                .join("projects")
                .join(&project.id)
                .join("prompts/project.md"),
            "project",
        );
        write_prompt(&repo.join(".g-harness/prompts/repo.md"), "repo");
        // Foreign prompt trees: neither may appear in the list.
        write_prompt(&repo.join(".pi/prompts/leak.md"), "leak");

        let commands = list(&db, Some(&project.id)).expect("list");
        let mut prompts: Vec<&str> = commands
            .iter()
            .filter(|command| command.kind == "prompt")
            .map(|command| command.name.as_str())
            .collect();
        prompts.sort();

        assert_eq!(prompts, vec!["global", "project", "repo"]);
        assert!(
            !commands.iter().any(|command| command.name.contains("leak")),
            "foreign prompt leaked into the list: {commands:#?}"
        );

        let _ = std::fs::remove_dir_all(repo);
    }

    #[test]
    fn copy_prompts_copies_only_owned_prompts() {
        let db = Db::open_in_memory().expect("db");
        let config = db.config_dir().to_path_buf();
        let root = temp_dir("copy-root");
        let target = root.join("target");
        let repo = temp_dir("copy-repo");
        let project = project_in(&repo);

        write_prompt(&config.join("prompts/one.md"), "one");
        write_prompt(
            &config
                .join("projects")
                .join(&project.id)
                .join("prompts/project.md"),
            "project",
        );
        write_prompt(&repo.join(".g-harness/prompts/repo.md"), "repo");
        write_prompt(&repo.join(".pi/prompts/leak.md"), "leak");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("removed.md"), "stale").unwrap();

        let copied = copy_prompts(&target, &config, Some(&project));

        assert_eq!(copied, 3);
        assert_eq!(
            std::fs::read_to_string(target.join("one.md")).unwrap(),
            "one"
        );
        assert_eq!(
            std::fs::read_to_string(target.join("project.md")).unwrap(),
            "project"
        );
        assert_eq!(
            std::fs::read_to_string(target.join("repo.md")).unwrap(),
            "repo"
        );
        assert!(!target.join("removed.md").exists());
        assert!(!target.join("leak.md").exists());

        std::fs::write(config.join("prompts/one.md"), "one-updated").unwrap();
        copy_prompts(&target, &config, Some(&project));
        assert_eq!(
            std::fs::read_to_string(target.join("one.md")).unwrap(),
            "one-updated"
        );
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(repo);
    }
}
