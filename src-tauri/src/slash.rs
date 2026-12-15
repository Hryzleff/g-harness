use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::db::Db;
use crate::error::AppError;
use crate::models::{Project, PromptRecord, SlashCommand};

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
    let Ok(root) = std::fs::canonicalize(dir) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| crate::security::canonical_within(&root, path).is_some())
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
                let value = crate::skills::unquote(value);
                meta.push((key.trim().to_string(), value));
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

/// The prompt files [`copy_prompts`] copies, in precedence order: global
/// prompts first, then the project store and every attached folder. The first
/// file with a given name wins, so the copied set and its fingerprint agree.
pub fn prompt_sources(config_dir: &Path, project: Option<&Project>) -> Vec<PathBuf> {
    let mut sources: Vec<PathBuf> = scan_dir(&global_prompts_dir(config_dir))
        .into_iter()
        .map(|file| file.path)
        .collect();
    if let Some(project) = project {
        for dir in project_prompts_dirs(config_dir, project) {
            sources.extend(scan_dir(&dir).into_iter().map(|file| file.path));
        }
    }
    let mut names: HashSet<String> = HashSet::new();
    sources
        .into_iter()
        .filter(|source| {
            source
                .file_name()
                .map(|name| names.insert(name.to_string_lossy().to_lowercase()))
                .unwrap_or(false)
        })
        .collect()
}

/// Rebuilds the runtime prompt directory from G Harness' owned stores.
///
/// Global prompts win over project ones, then project stores and folders in
/// order. Nothing outside the owned directories is scanned.
pub fn copy_prompts(target: &Path, config_dir: &Path, project: Option<&Project>) -> usize {
    let _ = std::fs::remove_dir_all(target);
    std::fs::create_dir_all(target).ok();

    let mut copied = 0;
    for source in prompt_sources(config_dir, project) {
        let Some(name) = source
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
        else {
            continue;
        };
        if std::fs::copy(&source, target.join(&name)).is_ok() {
            copied += 1;
        }
    }
    copied
}

/// The stable identity of a prompt file. Global and project prompts are keyed
/// by slug; repo prompts are read-only and keyed by canonical path.
fn prompt_id(scope: &str, project_id: Option<&str>, path: &Path) -> String {
    match scope {
        "global" => format!("prompt:global:{}", file_stem(path)),
        "project" => format!(
            "prompt:project:{}:{}",
            project_id.unwrap_or_default(),
            file_stem(path)
        ),
        _ => {
            let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            format!(
                "prompt:repo:{}",
                canonical.display().to_string().replace('\\', "/")
            )
        }
    }
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn owned_prompt_id(scope: &str, project_id: Option<&str>, slug: &str) -> String {
    match scope {
        "global" => format!("prompt:global:{slug}"),
        "project" => format!("prompt:project:{}:{slug}", project_id.unwrap_or_default()),
        other => format!("prompt:{other}:{slug}"),
    }
}

/// The owned prompt root for a writable scope. Repo prompts are read-only and
/// deliberately have no root here.
fn owned_prompts_dir(
    config_dir: &Path,
    scope: &str,
    project_id: Option<&str>,
) -> Result<PathBuf, AppError> {
    match scope {
        "global" => Ok(global_prompts_dir(config_dir)),
        "project" => {
            let project_id = project_id.ok_or_else(|| {
                AppError::Other("A project-scoped prompt requires a project id".into())
            })?;
            let project_id = crate::skills::validate_project_segment(project_id)?;
            Ok(config_dir.join("projects").join(project_id).join("prompts"))
        }
        "repo" => Err(AppError::denied(
            "Repo prompts are read-only; the app cannot write .g-harness/prompts",
        )),
        other => Err(AppError::Other(format!(
            "Unknown prompt scope {other:?}; expected 'global' or 'project'"
        ))),
    }
}

fn serialize_prompt(description: &str, argument_hint: Option<&str>, body: &str) -> String {
    let mut fields: Vec<(&str, &str)> = vec![("description", description)];
    if let Some(hint) = argument_hint {
        fields.push(("argument-hint", hint));
    }
    crate::skills::serialize_frontmatter(&fields, body)
}

fn read_prompt_record(path: &Path, scope: &str, project_id: Option<&str>) -> Option<PromptRecord> {
    let content = std::fs::read_to_string(path).ok()?;
    let (meta, body) = split_frontmatter(&content);
    let description = meta
        .iter()
        .find(|(key, _)| key == "description")
        .map(|(_, value)| value.clone())
        .unwrap_or_default();
    let argument_hint = meta
        .iter()
        .find(|(key, _)| key == "argument-hint" || key == "argument_hint")
        .map(|(_, value)| value.clone())
        .filter(|value| !value.trim().is_empty());
    Some(PromptRecord {
        id: prompt_id(scope, project_id, path),
        name: file_stem(path),
        description,
        argument_hint,
        body: body.trim().to_string(),
        scope: scope.to_string(),
        project_id: project_id.map(str::to_string),
        path: path.to_path_buf(),
        modified_at: crate::skills::file_modified_at(path),
    })
}

fn collect_prompt_records(
    dir: &Path,
    scope: &str,
    project_id: Option<&str>,
    result: &mut Vec<PromptRecord>,
) {
    let Ok(root) = std::fs::canonicalize(dir) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| crate::security::canonical_within(&root, path).is_some())
        .filter(|path| {
            path.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("md")
        })
        .collect();
    files.sort();
    for path in files {
        if let Some(record) = read_prompt_record(&path, scope, project_id) {
            result.push(record);
        }
    }
}

/// Prompt manager records. `None` is the global store only; `Some(project)`
/// adds the project store and every attached folder's `.g-harness/prompts`.
pub fn list_prompts(config_dir: &Path, project: Option<&Project>) -> Vec<PromptRecord> {
    let mut result = Vec::new();
    collect_prompt_records(&global_prompts_dir(config_dir), "global", None, &mut result);
    if let Some(project) = project {
        for (index, dir) in project_prompts_dirs(config_dir, project).iter().enumerate() {
            let scope = if index == 0 { "project" } else { "repo" };
            collect_prompt_records(dir, scope, Some(&project.id), &mut result);
        }
    }
    result
}

fn discover_all_prompts(config_dir: &Path, projects: &[Project]) -> Vec<PromptRecord> {
    let mut result = list_prompts(config_dir, None);
    let mut seen: HashSet<String> = result.iter().map(|prompt| prompt.id.clone()).collect();
    for project in projects {
        for record in list_prompts(config_dir, Some(project)) {
            if seen.insert(record.id.clone()) {
                result.push(record);
            }
        }
    }
    result
}

fn resolve_prompt(
    config_dir: &Path,
    projects: &[Project],
    id: &str,
) -> Result<(PromptRecord, PathBuf), AppError> {
    let record = discover_all_prompts(config_dir, projects)
        .into_iter()
        .find(|prompt| prompt.id == id)
        .ok_or_else(|| AppError::Other(format!("Prompt {id} was not found on disk")))?;
    if !record.path.is_file() {
        return Err(AppError::Other(format!(
            "Prompt {id} does not point at a readable Markdown file"
        )));
    }
    let path = record.path.clone();
    Ok((record, path))
}

fn writable_prompt_root(config_dir: &Path, record: &PromptRecord) -> Result<PathBuf, AppError> {
    if record.scope == "repo" {
        return Err(AppError::denied("Repo prompts are read-only"));
    }
    let root = owned_prompts_dir(config_dir, &record.scope, record.project_id.as_deref())?;
    if record.path.parent() != Some(root.as_path()) {
        return Err(AppError::denied(
            "Prompt path escaped its owned prompt root",
        ));
    }
    Ok(root)
}

/// Creates a prompt under an owned global or project store. The slug is the
/// file name; an existing slug is a typed error and repo scope is rejected
/// before any path is built.
pub fn create_prompt(
    config_dir: &Path,
    scope: &str,
    project_id: Option<&str>,
    slug: &str,
    description: &str,
    argument_hint: Option<&str>,
    body: &str,
) -> Result<PromptRecord, AppError> {
    crate::skills::validate_slug(slug)?;
    let project_id = crate::skills::normalized_project_id(scope, project_id);
    let root = owned_prompts_dir(config_dir, scope, project_id)?;
    let path = root.join(format!("{slug}.md"));
    if path.exists() {
        return Err(AppError::Other(format!(
            "Prompt {} already exists",
            owned_prompt_id(scope, project_id, slug)
        )));
    }
    let argument_hint = argument_hint.map(str::trim).filter(|hint| !hint.is_empty());
    crate::skills::atomic_write(&path, &serialize_prompt(description, argument_hint, body))?;
    read_prompt_record(&path, scope, project_id)
        .ok_or_else(|| AppError::Other("Could not read the created prompt file".into()))
}

/// Rewrites the description, argument hint, and body in place. The slug and ID
/// never change; repo prompts are rejected.
pub fn update_prompt(
    config_dir: &Path,
    projects: &[Project],
    id: &str,
    description: &str,
    argument_hint: Option<&str>,
    body: &str,
) -> Result<PromptRecord, AppError> {
    let (record, path) = resolve_prompt(config_dir, projects, id)?;
    writable_prompt_root(config_dir, &record)?;
    let argument_hint = argument_hint.map(str::trim).filter(|hint| !hint.is_empty());
    crate::skills::atomic_write(&path, &serialize_prompt(description, argument_hint, body))?;
    read_prompt_record(&path, &record.scope, record.project_id.as_deref())
        .ok_or_else(|| AppError::Other("Could not read the updated prompt file".into()))
}

/// Deletes an owned prompt file. Resolution proves the file came from an owned
/// or repo directory; repo scope never reaches `remove_file`.
pub fn delete_prompt(
    config_dir: &Path,
    projects: &[Project],
    id: &str,
) -> Result<PromptRecord, AppError> {
    let (record, path) = resolve_prompt(config_dir, projects, id)?;
    writable_prompt_root(config_dir, &record)?;
    std::fs::remove_file(&path)?;
    Ok(record)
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
        SlashCommand {
            name: "learn".into(),
            description: "Review this session and propose durable rules, skills or prompts".into(),
            source: "Builtin".into(),
            kind: "builtin".into(),
            argument_hint: Some("[focus]".into()),
            path: None,
        },
        SlashCommand {
            name: "handoff".into(),
            description: "Distill this chat into a clean handoff brief and open a fresh session"
                .into(),
            source: "Builtin".into(),
            kind: "builtin".into(),
            argument_hint: Some("[focus]".into()),
            path: None,
        },
        SlashCommand {
            name: "oracle".into(),
            description:
                "Ask the Oracle reasoning model for deep architecture or debugging analysis".into(),
            source: "Builtin".into(),
            kind: "builtin".into(),
            argument_hint: Some("<question>".into()),
            path: None,
        },
        SlashCommand {
            name: "plan".into(),
            description: "Research read-only and draft an editable plan before changing files"
                .into(),
            source: "Builtin".into(),
            kind: "builtin".into(),
            argument_hint: Some("<task>".into()),
            path: None,
        },
        SlashCommand {
            name: "worktree".into(),
            description: "Isolate this chat in a dedicated Git worktree branch for parallel work"
                .into(),
            source: "Builtin".into(),
            kind: "builtin".into(),
            argument_hint: Some("[branch-name]".into()),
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

    #[cfg(unix)]
    #[test]
    fn scan_dir_skips_prompts_that_escape_the_owned_root() {
        use std::os::unix::fs::symlink;

        let dir = temp_dir("scan-symlink");
        let outside = temp_dir("scan-symlink-outside");
        std::fs::write(outside.join("secret.md"), "secret").unwrap();
        symlink(outside.join("secret.md"), dir.join("leak.md")).unwrap();
        std::fs::write(dir.join("owned.md"), "owned").unwrap();

        let files = scan_dir(&dir);
        assert_eq!(files.len(), 1, "{files:#?}");
        assert_eq!(files[0].name, "owned");

        let _ = std::fs::remove_dir_all(outside);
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
    fn learn_is_a_builtin_slash_command() {
        let db = Db::open_in_memory().expect("db");
        let commands = list(&db, None).expect("list");
        let learn = commands
            .iter()
            .find(|command| command.name == "learn")
            .expect("learn");
        assert_eq!(learn.kind, "builtin");
        assert_eq!(learn.source, "Builtin");
        assert_eq!(learn.argument_hint.as_deref(), Some("[focus]"));
    }

    #[test]
    fn handoff_is_a_builtin_slash_command() {
        let db = Db::open_in_memory().expect("db");
        let commands = list(&db, None).expect("list");
        let handoff = commands
            .iter()
            .find(|command| command.name == "handoff")
            .expect("handoff");
        assert_eq!(handoff.kind, "builtin");
        assert_eq!(handoff.source, "Builtin");
        assert_eq!(handoff.argument_hint.as_deref(), Some("[focus]"));
    }

    #[test]
    fn oracle_and_plan_are_builtin_slash_commands() {
        let db = Db::open_in_memory().expect("db");
        let commands = list(&db, None).expect("list");
        for (name, hint) in [
            ("oracle", "<question>"),
            ("plan", "<task>"),
            ("worktree", "[branch-name]"),
        ] {
            let cmd = commands
                .iter()
                .find(|command| command.name == name)
                .unwrap_or_else(|| panic!("missing builtin /{name}"));
            assert_eq!(cmd.kind, "builtin");
            assert_eq!(cmd.source, "Builtin");
            assert_eq!(cmd.argument_hint.as_deref(), Some(hint));
        }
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

    #[test]
    fn prompt_crud_round_trips_global_and_project_prompts() {
        use crate::models::CreateProjectInput;

        let db = Db::open_in_memory().expect("db");
        let config = db.config_dir().to_path_buf();
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Prompts".into(),
                description: String::new(),
                folders: Vec::new(),
                mcp_ids: Vec::new(),
            })
            .expect("project");

        let global = create_prompt(
            &config,
            "global",
            None,
            "deploy",
            "Deploy: safely \"quoted\"",
            Some("[env]"),
            "Ship it.\nThen verify.",
        )
        .expect("global prompt");
        assert_eq!(global.id, "prompt:global:deploy");
        assert_eq!(global.name, "deploy");
        assert_eq!(global.scope, "global");
        assert_eq!(global.project_id, None);
        assert_eq!(global.description, "Deploy: safely \"quoted\"");
        assert_eq!(global.argument_hint.as_deref(), Some("[env]"));
        assert_eq!(global.body, "Ship it.\nThen verify.");
        assert_eq!(global.path, config.join("prompts/deploy.md"));
        assert!(global.path.is_file());
        assert!(global.modified_at.is_some());

        let listed = list_prompts(&config, None);
        assert_eq!(listed.len(), 1, "{listed:#?}");
        assert_eq!(listed[0].id, global.id);

        let local = create_prompt(
            &config,
            "project",
            Some(&project.id),
            "review",
            "",
            None,
            "Review the diff.",
        )
        .expect("project prompt");
        assert_eq!(local.id, format!("prompt:project:{}:review", project.id));
        assert_eq!(local.project_id.as_deref(), Some(project.id.as_str()));

        let mut ids: Vec<String> = list_prompts(&config, Some(&project))
            .into_iter()
            .map(|prompt| prompt.id)
            .collect();
        ids.sort();
        assert_eq!(
            ids,
            vec![
                "prompt:global:deploy".to_string(),
                format!("prompt:project:{}:review", project.id),
            ]
        );

        let error = create_prompt(&config, "global", None, "deploy", "Again", None, "x")
            .expect_err("global slug collision");
        assert!(error.to_string().contains("already exists"), "{error}");
        let error = create_prompt(
            &config,
            "project",
            Some(&project.id),
            "review",
            "Again",
            None,
            "x",
        )
        .expect_err("project slug collision");
        assert!(error.to_string().contains("already exists"), "{error}");

        let updated = update_prompt(
            &config,
            std::slice::from_ref(&project),
            &global.id,
            "Updated description",
            Some("[region]"),
            "New body.",
        )
        .expect("update");
        assert_eq!(updated.id, global.id);
        assert_eq!(updated.description, "Updated description");
        assert_eq!(updated.argument_hint.as_deref(), Some("[region]"));
        assert_eq!(updated.body, "New body.");
        let mut listed = list_prompts(&config, None);
        let reread = listed.remove(0);
        assert_eq!(reread.description, "Updated description");
        assert_eq!(reread.argument_hint.as_deref(), Some("[region]"));
        assert_eq!(reread.body, "New body.");

        // Clearing the hint drops the key and round-trips as `None`.
        let cleared = update_prompt(
            &config,
            std::slice::from_ref(&project),
            &global.id,
            "Updated description",
            None,
            "New body.",
        )
        .expect("clear hint");
        assert_eq!(cleared.argument_hint, None);
        let content = std::fs::read_to_string(config.join("prompts/deploy.md")).unwrap();
        assert!(!content.contains("argument-hint"), "{content}");

        delete_prompt(&config, std::slice::from_ref(&project), &local.id).expect("delete");
        assert!(!config
            .join("projects")
            .join(&project.id)
            .join("prompts/review.md")
            .exists());
        assert!(list_prompts(&config, Some(&project))
            .iter()
            .all(|prompt| prompt.id != local.id));
        assert!(delete_prompt(&config, std::slice::from_ref(&project), &local.id).is_err());

        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn prompt_crud_lists_repo_prompts_read_only() {
        use crate::models::CreateProjectInput;

        let db = Db::open_in_memory().expect("db");
        let config = db.config_dir().to_path_buf();
        let repo = temp_dir("prompt-repo");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "Repo".into(),
                description: String::new(),
                folders: vec![repo.display().to_string()],
                mcp_ids: Vec::new(),
            })
            .expect("project");
        let repo_prompt = repo.join(".g-harness/prompts/team.md");
        write_prompt(
            &repo_prompt,
            "---\ndescription: Team prompt\nargument-hint: \"[topic]\"\n---\n\nTeam body.\n",
        );

        let listed = list_prompts(&config, Some(&project));
        let prompt = listed
            .iter()
            .find(|prompt| prompt.scope == "repo")
            .unwrap_or_else(|| panic!("repo prompt missing: {listed:#?}"));
        assert!(prompt.id.starts_with("prompt:repo:"), "{}", prompt.id);
        assert_eq!(prompt.name, "team");
        assert_eq!(prompt.description, "Team prompt");
        assert_eq!(prompt.argument_hint.as_deref(), Some("[topic]"));
        assert_eq!(prompt.body, "Team body.");
        assert!(list_prompts(&config, None).is_empty());

        let error = update_prompt(
            &config,
            std::slice::from_ref(&project),
            &prompt.id,
            "",
            None,
            "x",
        )
        .expect_err("repo update");
        assert!(error.to_string().contains("read-only"), "{error}");
        let error = delete_prompt(&config, std::slice::from_ref(&project), &prompt.id)
            .expect_err("repo delete");
        assert!(error.to_string().contains("read-only"), "{error}");
        assert!(std::fs::read_to_string(&repo_prompt)
            .unwrap()
            .contains("Team prompt"));

        let _ = std::fs::remove_dir_all(repo);
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn prompt_crud_rejects_unsafe_slugs_and_project_ids() {
        let db = Db::open_in_memory().expect("db");
        let config = db.config_dir().to_path_buf();

        for slug in [
            "",
            ".",
            "..",
            "../escape",
            "a/b",
            "a\\b",
            "Bad",
            "bad slug",
            "a:b",
        ] {
            let error = create_prompt(&config, "global", None, slug, "", None, "x")
                .expect_err(&format!("slug {slug:?} must be rejected"));
            assert!(!error.to_string().is_empty(), "slug {slug:?}");
        }
        for project_id in ["", ".", "..", "../escape", "a/b", "a\\b"] {
            let error = create_prompt(
                &config,
                "project",
                Some(project_id),
                "deploy",
                "",
                None,
                "x",
            )
            .expect_err(&format!("project id {project_id:?} must be rejected"));
            assert!(!error.to_string().is_empty(), "project id {project_id:?}");
        }
        assert!(!config.join("prompts").exists());
        assert!(!config.join("projects").exists());

        // A stray project id on a global write is ignored, never a path.
        let global = create_prompt(&config, "global", Some("prj-stray"), "safe", "", None, "x")
            .expect("global prompt");
        assert_eq!(global.project_id, None);
        assert!(config.join("prompts/safe.md").is_file());
        assert!(!config.join("projects").exists());

        let _ = std::fs::remove_dir_all(config);
    }
}
