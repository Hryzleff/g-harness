use std::collections::HashSet;
use std::path::{Path, PathBuf};

use chrono::{DateTime, SecondsFormat, Utc};

use crate::error::AppError;
use crate::models::{Project, Skill};
use crate::slash::slugify;

const MAX_SLUG_LEN: usize = 64;

fn global_skills_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("skills")
}

fn project_store_skills_dir(config_dir: &Path, project: &Project) -> PathBuf {
    config_dir.join("projects").join(&project.id).join("skills")
}

fn repo_skills_dirs(project: &Project) -> Vec<PathBuf> {
    project
        .folders
        .iter()
        .map(|folder| Path::new(folder).join(".g-harness").join("skills"))
        .collect()
}

/// Disk is the only source of truth; the UI never invents skills.
///
/// Only G Harness storage is read: the global and project stores below
/// `config_dir`, then each folder's `.g-harness/skills`. There is no home,
/// environment, `.pi`, or bare `skills` fallback.
pub fn discover(config_dir: &Path, project: Option<&Project>) -> Vec<Skill> {
    let mut result = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    collect_dir(
        &global_skills_dir(config_dir),
        "global",
        None,
        project,
        &mut result,
        &mut seen,
    );
    if let Some(project) = project {
        collect_dir(
            &project_store_skills_dir(config_dir, project),
            "project",
            Some(project.id.as_str()),
            Some(project),
            &mut result,
            &mut seen,
        );
        for dir in repo_skills_dirs(project) {
            collect_dir(
                &dir,
                "repo",
                Some(project.id.as_str()),
                Some(project),
                &mut result,
                &mut seen,
            );
        }
    }
    result.sort_by(|a, b| {
        a.scope
            .cmp(&b.scope)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    result
}

pub fn discover_all(config_dir: &Path, projects: &[Project]) -> Vec<Skill> {
    let mut result = discover(config_dir, None);
    let mut seen: HashSet<String> = result.iter().map(|skill| skill.id.clone()).collect();
    for project in projects {
        for skill in discover(config_dir, Some(project)) {
            if seen.insert(skill.id.clone()) {
                result.push(skill);
            }
        }
    }
    result
}

fn collect_dir(
    dir: &Path,
    scope: &str,
    project_id: Option<&str>,
    project: Option<&Project>,
    result: &mut Vec<Skill>,
    seen: &mut HashSet<String>,
) {
    let Ok(root) = std::fs::canonicalize(dir) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    // Only `<slug>/SKILL.md` counts; a loose Markdown file is not a skill.
    // Entries that cannot be resolved inside the owned root are skipped.
    let mut skill_dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| crate::security::canonical_within(&root, path).is_some())
        .filter(|path| path.is_dir())
        .collect();
    skill_dirs.sort();
    for skill_dir in skill_dirs {
        let Some(skill) = read_skill(&skill_dir, scope, project_id, project, &root) else {
            continue;
        };
        if seen.insert(skill.id.clone()) {
            result.push(skill);
        }
    }
}

fn read_skill(
    skill_dir: &Path,
    scope: &str,
    project_id: Option<&str>,
    project: Option<&Project>,
    root: &Path,
) -> Option<Skill> {
    let path = skill_dir.join("SKILL.md");
    // The directory may be inside the root while its SKILL.md is a symlink
    // elsewhere; only a file whose target stays inside the root is readable.
    crate::security::canonical_within(root, &path)?;
    if !path.is_file() {
        return None;
    }
    let content = std::fs::read_to_string(&path).ok()?;
    let (meta, instructions) = split_frontmatter(&content);
    let slug = dir_slug(skill_dir);
    let id = skill_id(scope, project_id, skill_dir);
    let name = meta_value(&meta, "name").unwrap_or_else(|| slug.clone());
    let description = meta_value(&meta, "description").unwrap_or_default();
    let enabled = project
        .map(|project| {
            project
                .enabled_skill_ids
                .iter()
                .any(|candidate| candidate == &id)
        })
        .unwrap_or(false);
    let modified_at = file_modified_at(&path);
    Some(Skill {
        id,
        slug,
        name,
        description,
        token_estimate: (instructions.chars().count() / 4).max(1) as u32,
        instructions,
        scope: scope.to_string(),
        project_id: project_id.map(str::to_string),
        enabled,
        path: Some(path),
        modified_at,
    })
}

/// One prompt line per enabled skill: name, description and the real `SKILL.md` path.
///
/// The same file can be discovered through several folders, so duplicates collapse on the
/// canonical path. Global skills come first, then project ones, each group ordered by name.
pub fn prompt_block(skills: &[Skill]) -> String {
    let mut ordered: Vec<&Skill> = skills.iter().filter(|skill| skill.enabled).collect();
    ordered.sort_by(|a, b| {
        scope_rank(&a.scope)
            .cmp(&scope_rank(&b.scope))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.description.cmp(&b.description))
    });

    let mut seen: HashSet<String> = HashSet::new();
    let mut lines: Vec<String> = Vec::new();
    for skill in ordered {
        let key = match &skill.path {
            Some(path) => canonical_key(path),
            None => format!("skill:{}", skill.id),
        };
        if !seen.insert(key) {
            continue;
        }
        lines.push(match &skill.path {
            Some(path) => format!(
                "- {} — {} — {}",
                skill.name,
                skill.description,
                path.display()
            ),
            None => format!("- {} — {}", skill.name, skill.description),
        });
    }
    lines.join("\n")
}

fn scope_rank(scope: &str) -> u8 {
    if scope == "global" {
        0
    } else {
        1
    }
}

fn canonical_key(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_string()
}

/// Stable identity of a skill. `path` is the skill directory (the parent of
/// `SKILL.md`), because global and project IDs are keyed by slug.
pub fn skill_id(scope: &str, project_id: Option<&str>, path: &Path) -> String {
    match scope {
        "global" => format!("global:{}", dir_slug(path)),
        "project" => format!(
            "project:{}:{}",
            project_id.unwrap_or_default(),
            dir_slug(path)
        ),
        _ => {
            let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            format!(
                "repo:{}",
                canonical.display().to_string().replace('\\', "/")
            )
        }
    }
}

fn dir_slug(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// RFC 3339 UTC file mtime used by both skill and prompt records.
pub(crate) fn file_modified_at(path: &Path) -> Option<String> {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .map(|time| DateTime::<Utc>::from(time).to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// A slug is the only path component a caller may choose. Validate it before
/// any `Path::join`, so `..`, `/`, `\`, drive colons, and Unicode separators
/// never reach the filesystem. Shared by the skill and prompt stores.
pub(crate) fn validate_slug(slug: &str) -> Result<(), AppError> {
    let invalid = |reason: &str| {
        AppError::Other(format!(
            "Invalid slug {slug:?}: {reason} (use 1-64 lowercase ASCII letters, digits, or '-')"
        ))
    };
    if slug.is_empty() {
        return Err(invalid("it is empty"));
    }
    if slug.len() > MAX_SLUG_LEN {
        return Err(invalid("it is longer than 64 characters"));
    }
    for (index, ch) in slug.chars().enumerate() {
        if !(ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-') {
            return Err(invalid(
                "only lowercase ASCII letters, digits, and '-' are allowed",
            ));
        }
        if index == 0 && !ch.is_ascii_alphanumeric() {
            return Err(invalid("it must start with a letter or digit"));
        }
    }
    Ok(())
}

pub(crate) fn validate_project_segment(project_id: &str) -> Result<&str, AppError> {
    if project_id.is_empty()
        || project_id == "."
        || project_id == ".."
        || project_id.contains('/')
        || project_id.contains('\\')
    {
        return Err(AppError::Other(format!(
            "Invalid project id {project_id:?} for a skill path"
        )));
    }
    Ok(project_id)
}

/// The owned skill root for a writable scope. Repo skills are read-only and
/// deliberately have no root here.
fn owned_skills_dir(
    config_dir: &Path,
    scope: &str,
    project_id: Option<&str>,
) -> Result<PathBuf, AppError> {
    match scope {
        "global" => Ok(global_skills_dir(config_dir)),
        "project" => {
            let project_id = project_id.ok_or_else(|| {
                AppError::Other("A project-scoped skill requires a project id".into())
            })?;
            Ok(config_dir
                .join("projects")
                .join(validate_project_segment(project_id)?)
                .join("skills"))
        }
        "repo" => Err(AppError::denied(
            "Repo skills are read-only; the app cannot write .g-harness/skills",
        )),
        other => Err(AppError::Other(format!(
            "Unknown skill scope {other:?}; expected 'global' or 'project'"
        ))),
    }
}

/// Resolves a stable ID against discovery, then returns the skill directory.
/// Discovery is the allow-list: an ID that does not name a real `SKILL.md`
/// under an owned root, a project folder's `.g-harness/skills`, or a
/// caller-supplied project never resolves.
pub fn resolve_skill(
    config_dir: &Path,
    projects: &[Project],
    id: &str,
) -> Result<(Skill, PathBuf), AppError> {
    let skill = discover_all(config_dir, projects)
        .into_iter()
        .find(|skill| skill.id == id)
        .ok_or_else(|| AppError::Other(format!("Skill {id} was not found on disk")))?;
    let path = skill
        .path
        .as_ref()
        .ok_or_else(|| AppError::Other(format!("Skill {id} has no SKILL.md path")))?;
    if !path.is_file() {
        return Err(AppError::Other(format!(
            "Skill {id} does not point at a readable SKILL.md"
        )));
    }
    let dir = path
        .parent()
        .ok_or_else(|| AppError::Other(format!("Skill {id} has no parent directory")))?
        .to_path_buf();
    Ok((skill, dir))
}

/// Writes `<file>.tmp-<uuid>`, removes the target if present, then renames.
/// The only bytes ever written are a full serialized file. Shared by the skill
/// and prompt stores.
pub(crate) fn atomic_write(path: &Path, body: &str) -> Result<(), AppError> {
    let parent = path
        .parent()
        .ok_or_else(|| AppError::Other("Path has no parent directory".into()))?;
    std::fs::create_dir_all(parent)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AppError::Other("Path has no valid file name".into()))?;
    let temp = parent.join(format!("{name}.tmp-{}", uuid::Uuid::new_v4()));
    if let Err(error) = std::fs::write(&temp, body) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    if path.exists() {
        if let Err(error) = std::fs::remove_file(path) {
            let _ = std::fs::remove_file(&temp);
            return Err(error.into());
        }
    }
    if let Err(error) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    Ok(())
}

pub(crate) fn serialize_frontmatter(fields: &[(&str, &str)], body: &str) -> String {
    let mut text = String::from("---\n");
    for (key, value) in fields {
        text.push_str(key);
        text.push_str(": ");
        text.push_str(&yaml_scalar(value));
        text.push('\n');
    }
    text.push_str("---\n\n");
    text.push_str(body.trim());
    text.push('\n');
    text
}

fn serialize_skill(name: &str, description: &str, body: &str) -> String {
    serialize_frontmatter(&[("name", name), ("description", description)], body)
}

fn yaml_scalar(value: &str) -> String {
    let line = single_line(value);
    if line.is_empty() {
        return "\"\"".into();
    }
    let first = line.chars().next().unwrap_or_default();
    let needs_quotes = matches!(
        first,
        '-' | '?'
            | ':'
            | '#'
            | '['
            | ']'
            | '{'
            | '}'
            | '&'
            | '*'
            | '!'
            | '|'
            | '>'
            | '\''
            | '"'
            | '%'
            | '@'
            | '`'
    ) || line.contains(": ")
        || line.contains(" #")
        || line.ends_with(':');
    if needs_quotes {
        format!("\"{}\"", line.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        line
    }
}

fn single_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn owned_skill_id(scope: &str, project_id: Option<&str>, slug: &str) -> String {
    match scope {
        "global" => format!("global:{slug}"),
        "project" => format!("project:{}:{slug}", project_id.unwrap_or_default()),
        other => format!("{other}:{slug}"),
    }
}

/// Only a project-scoped write may carry a project id. Every other scope drops
/// the caller's id before a path or ID is built, so a stray `projectId` cannot
/// touch a project store, enablement row, or audit entry.
pub(crate) fn normalized_project_id<'a>(
    scope: &str,
    project_id: Option<&'a str>,
) -> Option<&'a str> {
    if scope == "project" {
        project_id
    } else {
        None
    }
}

/// Creates a skill under an owned global or project store. Existing slugs are
/// a typed error; repo scope is rejected before any path is built.
pub fn create(
    config_dir: &Path,
    scope: &str,
    project_id: Option<&str>,
    slug: &str,
    name: &str,
    description: &str,
    instructions: &str,
) -> Result<Skill, AppError> {
    validate_slug(slug)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::Other("Skill name is required".into()));
    }
    let project_id = normalized_project_id(scope, project_id);
    let root = owned_skills_dir(config_dir, scope, project_id)?;
    let dir = root.join(slug);
    let path = dir.join("SKILL.md");
    if path.exists() {
        return Err(AppError::Other(format!(
            "Skill {} already exists",
            owned_skill_id(scope, project_id, slug)
        )));
    }
    atomic_write(&path, &serialize_skill(name, description, instructions))?;
    read_skill(&dir, scope, project_id, None, &root)
        .ok_or_else(|| AppError::Other("Could not read the created SKILL.md".into()))
}

/// Rewrites frontmatter and body in place. The ID and slug never change.
pub fn update(
    config_dir: &Path,
    projects: &[Project],
    id: &str,
    name: &str,
    description: &str,
    instructions: &str,
) -> Result<Skill, AppError> {
    let (skill, dir) = resolve_skill(config_dir, projects, id)?;
    if skill.scope == "repo" {
        return Err(AppError::denied("Repo skills are read-only"));
    }
    validate_slug(&skill.slug)?;
    let root = owned_skills_dir(config_dir, &skill.scope, skill.project_id.as_deref())?;
    if !dir.starts_with(&root) || dir == root {
        return Err(AppError::denied(
            "Skill update escaped its owned skill root",
        ));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::Other("Skill name is required".into()));
    }
    atomic_write(
        &dir.join("SKILL.md"),
        &serialize_skill(name, description, instructions),
    )?;
    let mut updated = read_skill(&dir, &skill.scope, skill.project_id.as_deref(), None, &root)
        .ok_or_else(|| AppError::Other("Could not read the updated SKILL.md".into()))?;
    updated.enabled = skill.enabled;
    Ok(updated)
}

/// Deletes an owned skill directory. Resolving first proves the directory was
/// discovered from an owned root; repo skills never reach `remove_dir_all`.
pub fn delete(config_dir: &Path, projects: &[Project], id: &str) -> Result<(), AppError> {
    let (skill, dir) = resolve_skill(config_dir, projects, id)?;
    if skill.scope == "repo" {
        return Err(AppError::denied("Repo skills are read-only"));
    }
    let root = owned_skills_dir(config_dir, &skill.scope, skill.project_id.as_deref())?;
    if !dir.starts_with(&root) || dir == root {
        return Err(AppError::denied(
            "Skill delete escaped its owned skill root",
        ));
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

/// Copies one owned skill to a new slug in the same store.
pub fn duplicate(
    config_dir: &Path,
    projects: &[Project],
    id: &str,
    new_slug: &str,
) -> Result<Skill, AppError> {
    validate_slug(new_slug)?;
    let (skill, source_dir) = resolve_skill(config_dir, projects, id)?;
    if skill.scope == "repo" {
        return Err(AppError::denied("Repo skills are read-only"));
    }
    let root = owned_skills_dir(config_dir, &skill.scope, skill.project_id.as_deref())?;
    if !source_dir.starts_with(&root) || source_dir == root {
        return Err(AppError::denied(
            "Skill duplication escaped its owned skill root",
        ));
    }
    let target_dir = root.join(new_slug);
    let target_path = target_dir.join("SKILL.md");
    if target_path.exists() {
        return Err(AppError::Other(format!(
            "Skill {} already exists",
            owned_skill_id(&skill.scope, skill.project_id.as_deref(), new_slug)
        )));
    }
    let content = std::fs::read_to_string(source_dir.join("SKILL.md"))?;
    atomic_write(&target_path, &content)?;
    read_skill(
        &target_dir,
        &skill.scope,
        skill.project_id.as_deref(),
        None,
        &root,
    )
    .ok_or_else(|| AppError::Other("Could not read the duplicated SKILL.md".into()))
}

/// Imports exactly one user-selected Markdown file. Its frontmatter supplies
/// name/description; an explicit slug wins over a slug derived from the name.
pub fn import_file(
    config_dir: &Path,
    scope: &str,
    project_id: Option<&str>,
    source: &Path,
    slug: Option<&str>,
) -> Result<Skill, AppError> {
    let project_id = normalized_project_id(scope, project_id);
    if !source
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.eq_ignore_ascii_case("md"))
        .unwrap_or(false)
    {
        return Err(AppError::Other("Skill import requires a .md file".into()));
    }
    let content = std::fs::read_to_string(source)?;
    let (meta, instructions) = split_frontmatter(&content);
    let file_stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    let name = meta_value(&meta, "name").unwrap_or_else(|| file_stem.to_string());
    let name = if name.trim().is_empty() {
        return Err(AppError::Other(
            "Skill import needs a name in frontmatter or its file name".into(),
        ));
    } else {
        name.trim()
    };
    let description = meta_value(&meta, "description").unwrap_or_default();
    let slug = match slug {
        Some(slug) => {
            let slug = slug.trim();
            validate_slug(slug)?;
            slug.to_string()
        }
        None => {
            let from_name = slugify(name);
            let candidate = if from_name.is_empty() {
                slugify(file_stem)
            } else {
                from_name
            };
            let candidate = candidate.replace('_', "-");
            validate_slug(&candidate)?;
            candidate
        }
    };
    create(
        config_dir,
        scope,
        project_id,
        &slug,
        name,
        &description,
        &instructions,
    )
}

/// Copies a global skill into a project store. Command callers toggle the
/// global ID off and the new project ID on; the disk copy itself is inert.
pub fn fork_to_project(
    config_dir: &Path,
    projects: &[Project],
    skill_id: &str,
    project_id: &str,
) -> Result<Skill, AppError> {
    let (skill, source_dir) = resolve_skill(config_dir, projects, skill_id)?;
    if skill.scope != "global" {
        return Err(AppError::Other(
            "Only global skills can be forked into a project".into(),
        ));
    }
    validate_slug(&skill.slug)?;
    let project = projects
        .iter()
        .find(|project| project.id == project_id)
        .ok_or_else(|| AppError::Other(format!("Project {project_id} not found")))?;
    let root = owned_skills_dir(config_dir, "project", Some(&project.id))?;
    let target_dir = root.join(&skill.slug);
    let target_path = target_dir.join("SKILL.md");
    if target_path.exists() {
        return Err(AppError::Other(format!(
            "Project {} already has a skill named {}",
            project.id, skill.slug
        )));
    }
    let content = std::fs::read_to_string(source_dir.join("SKILL.md"))?;
    atomic_write(&target_path, &content)?;
    read_skill(
        &target_dir,
        "project",
        Some(&project.id),
        Some(project),
        &root,
    )
    .ok_or_else(|| AppError::Other("Could not read the forked SKILL.md".into()))
}

/// Splits YAML frontmatter from the Markdown body. An unclosed block is not
/// frontmatter: the whole file stays the body, so a broken header never eats
/// the instructions.
fn split_frontmatter(content: &str) -> (Vec<(String, String)>, String) {
    let trimmed = content.strip_prefix('\u{feff}').unwrap_or(content);
    if !trimmed.starts_with("---") {
        return (Vec::new(), trimmed.trim().to_string());
    }
    let mut meta = Vec::new();
    let mut lines = trimmed.lines();
    lines.next();
    let mut body = String::new();
    let mut closed = false;
    for line in lines {
        if !closed {
            if line.trim() == "---" {
                closed = true;
                continue;
            }
            if let Some((key, value)) = line.split_once(':') {
                meta.push((key.trim().to_lowercase(), unquote(value)));
            }
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    if !closed {
        return (Vec::new(), trimmed.trim().to_string());
    }
    (meta, body.trim().to_string())
}

pub(crate) fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        return serde_json::from_str::<String>(value)
            .unwrap_or_else(|_| value[1..value.len() - 1].to_string());
    }
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        return value[1..value.len() - 1].replace("''", "'");
    }
    value.to_string()
}

fn meta_value(meta: &[(String, String)], key: &str) -> Option<String> {
    meta.iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
        .filter(|value| !value.trim().is_empty())
}

const BUILTIN_INTERACTIVE_UI_SLUG: &str = "interactive-ui";
const BUILTIN_INTERACTIVE_UI_SKILL: &str =
    include_str!("../resources/skills/interactive-ui/SKILL.md");

/// Seeds bundled global skills once per database so users get progressive
/// on-demand capabilities (such as Interactive UI) out of the box without ever
/// overwriting or resurrecting a skill they later customize or delete.
pub fn seed_builtin_skills(db: &crate::db::Db, config_dir: &Path) -> Result<(), AppError> {
    let marker = format!("builtin_skill_seeded:{BUILTIN_INTERACTIVE_UI_SLUG}");
    if db.get_setting(&marker)?.is_some() {
        return Ok(());
    }
    let skill_path = global_skills_dir(config_dir)
        .join(BUILTIN_INTERACTIVE_UI_SLUG)
        .join("SKILL.md");
    if !skill_path.exists() {
        atomic_write(&skill_path, BUILTIN_INTERACTIVE_UI_SKILL)?;
    }
    let id = format!("global:{BUILTIN_INTERACTIVE_UI_SLUG}");
    db.set_global_skill_enabled(&id, true)?;
    db.set_setting(&marker, "1")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;
    use crate::models::CreateProjectInput;

    fn temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn seed_builtin_skills_installs_once_and_respects_user_delete_or_disable() {
        let config = temp_dir("gh-seed-builtin-skill");
        let db = Db::open(&config.join("g-harness.db")).expect("db");

        seed_builtin_skills(&db, &config).expect("first seed");
        let skill_path = config
            .join("skills")
            .join(BUILTIN_INTERACTIVE_UI_SLUG)
            .join("SKILL.md");
        assert!(skill_path.is_file());
        let discovered = discover(&config, None);
        let seeded = discovered
            .iter()
            .find(|skill| skill.id == "global:interactive-ui")
            .expect("interactive-ui skill discovered");
        assert_eq!(seeded.name, "Interactive UI");
        assert!(db
            .global_enabled_skill_ids()
            .expect("enabled")
            .contains(&"global:interactive-ui".to_string()));

        // User disables and deletes the skill: subsequent startups must not bring it back.
        db.set_global_skill_enabled("global:interactive-ui", false)
            .expect("disable");
        delete(&config, &[], "global:interactive-ui").expect("delete");
        assert!(!skill_path.exists());

        seed_builtin_skills(&db, &config).expect("second seed");
        assert!(!skill_path.exists());
        assert!(!db
            .global_enabled_skill_ids()
            .expect("enabled")
            .contains(&"global:interactive-ui".to_string()));

        let _ = std::fs::remove_dir_all(&config);
    }

    fn insert_project(db: &Db, folder: &Path) -> Project {
        db.insert_project(&CreateProjectInput {
            name: "Test".into(),
            description: String::new(),
            folders: vec![folder.display().to_string()],
            mcp_ids: Vec::new(),
        })
        .expect("project")
    }

    fn temp_project(id: &str, folder: &Path) -> Project {
        Project {
            id: id.into(),
            name: "Test".into(),
            description: String::new(),
            folders: vec![folder.display().to_string()],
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

    fn write_skill(dir: &Path, frontmatter: &str, body: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("SKILL.md");
        std::fs::write(&path, format!("---\n{frontmatter}---\n\n{body}")).unwrap();
        path
    }

    #[test]
    fn hermetic_discovery_reads_only_owned_repo_skills() {
        // `PI_CODING_AGENT_DIR` is deliberately never set in this process:
        // discovery takes the owned config directory as an argument and has no
        // environment or home fallback left to read. The only proof a test can
        // give is that foreign trees next to the repo are ignored, which the
        // `.pi` and bare `skills` fixtures below cover.
        let config = temp_dir("gh-cfg");
        let folder = temp_dir("gh-repo");
        let project = temp_project("prj-hermetic", &folder);
        write_skill(&folder.join(".pi/skills/leak"), "name: leak\n", "leak");
        write_skill(&folder.join("skills/leak"), "name: leak\n", "leak");
        let owned_dir = folder.join(".g-harness/skills/owned");
        write_skill(
            &owned_dir,
            "name: owned\ndescription: Owned skill\n",
            "Use the owned skill.\n",
        );

        let skills = discover(&config, Some(&project));

        assert_eq!(skills.len(), 1, "{skills:#?}");
        let canonical_dir = std::fs::canonicalize(&owned_dir).unwrap();
        assert_eq!(
            skills[0].id,
            "repo:".to_string() + &canonical_dir.display().to_string().replace('\\', "/")
        );
        assert_eq!(skills[0].name, "owned");
        assert_eq!(skills[0].slug, "owned");
        assert!(skills[0].modified_at.is_some());
        assert_eq!(skills[0].description, "Owned skill");
        assert_eq!(skills[0].scope, "repo");
        assert!(!skills[0].enabled);
        assert_eq!(
            skills[0].instructions.trim(),
            "Use the owned skill.",
            "frontmatter must be stripped from the instructions"
        );
        assert_eq!(
            skills[0].path.as_deref(),
            Some(owned_dir.join("SKILL.md").as_path())
        );

        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn hermetic_discovery_reads_owned_global_store() {
        let config = temp_dir("gh-cfg");
        write_skill(
            &config.join("skills/global-one"),
            "name: Global One\ndescription: Global skill\n",
            "Global body.\n",
        );
        // Loose Markdown files are not skills; only `<slug>/SKILL.md` counts.
        std::fs::write(config.join("skills/loose.md"), "not a skill").unwrap();

        let skills = discover(&config, None);

        assert_eq!(skills.len(), 1, "{skills:#?}");
        assert_eq!(skills[0].id, "global:global-one");
        assert_eq!(skills[0].scope, "global");
        assert_eq!(skills[0].name, "Global One");
        assert!(skills[0].project_id.is_none());

        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn hermetic_discovery_reads_owned_project_store() {
        let config = temp_dir("gh-cfg");
        let folder = temp_dir("gh-repo");
        let project = temp_project("prj-hermetic", &folder);
        write_skill(
            &config.join("projects/prj-hermetic/skills/project-one"),
            "name: Project One\ndescription: Project skill\n",
            "Project body.\n",
        );

        let skills = discover(&config, Some(&project));

        assert_eq!(skills.len(), 1, "{skills:#?}");
        assert_eq!(skills[0].id, "project:prj-hermetic:project-one");
        assert_eq!(skills[0].scope, "project");
        assert_eq!(skills[0].project_id.as_deref(), Some("prj-hermetic"));

        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_dir_all(config);
    }

    #[cfg(unix)]
    #[test]
    fn hermetic_discovery_skips_symlinks_that_escape_the_owned_root() {
        use std::os::unix::fs::symlink;

        let config = temp_dir("gh-cfg");
        let folder = temp_dir("gh-repo");
        let outside = temp_dir("gh-outside");
        let project = temp_project("prj-symlink", &folder);
        write_skill(&outside.join("escaped"), "name: escaped\n", "Secret.\n");
        let skills_root = folder.join(".g-harness/skills");
        std::fs::create_dir_all(&skills_root).unwrap();
        symlink(outside.join("escaped"), skills_root.join("escaped")).unwrap();
        write_skill(&skills_root.join("owned"), "name: owned\n", "Owned.\n");

        let skills = discover(&config, Some(&project));
        assert_eq!(skills.len(), 1, "{skills:#?}");
        assert_eq!(skills[0].name, "owned");

        // An owned directory with a symlinked SKILL.md must be skipped too.
        let leaky_dir = skills_root.join("leaky");
        std::fs::create_dir_all(&leaky_dir).unwrap();
        symlink(outside.join("escaped/SKILL.md"), leaky_dir.join("SKILL.md")).unwrap();
        let skills = discover(&config, Some(&project));
        assert_eq!(skills.len(), 1, "{skills:#?}");
        assert_eq!(skills[0].name, "owned");

        let _ = std::fs::remove_dir_all(outside);
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_dir_all(config);
    }

    fn test_skill(name: &str, enabled: bool, path: Option<PathBuf>) -> Skill {
        Skill {
            id: format!("skill-{name}"),
            slug: crate::slash::slugify(name),
            name: name.into(),
            description: format!("{name} description"),
            instructions: String::new(),
            scope: "project".into(),
            project_id: None,
            token_estimate: 1,
            enabled,
            path,
            modified_at: None,
        }
    }

    #[test]
    fn prompt_block_lists_each_skill_once_with_its_skill_md_path() {
        let dir = std::env::temp_dir().join(format!("gh-skills-{}", uuid::Uuid::new_v4()));
        let skill_dir = dir.join("csv-audit");
        std::fs::create_dir_all(&skill_dir).expect("dir");
        let skill_md = skill_dir.join("SKILL.md");
        std::fs::write(&skill_md, "# csv-audit\n").expect("write");
        let skills = vec![
            test_skill("csv-audit", true, Some(skill_md.clone())),
            test_skill("csv-audit", true, Some(skill_md.clone())),
            test_skill("off", false, None),
        ];
        let block = prompt_block(&skills);
        assert_eq!(block.matches("SKILL.md").count(), 1, "{block}");
        assert!(!block.contains("— off —"), "{block}");
        assert!(block.contains(&skill_md.display().to_string()), "{block}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn disabled_skills_never_reach_the_prompt_block() {
        let config = temp_dir("gh-cfg");
        let folder = temp_dir("gh-repo");
        let project = temp_project("prj-test", &folder);
        let skill_dir = folder.join(".g-harness/skills/csv-audit");
        let skill_md = write_skill(
            &skill_dir,
            "name: csv-audit\ndescription: Quick CSV audit\n",
            "Check the file.\n",
        );
        let id = skill_id("repo", None, &skill_dir);

        let discovered = discover(&config, Some(&project));
        let disabled = discovered
            .iter()
            .find(|skill| skill.name == "csv-audit")
            .expect("skill");
        assert!(!disabled.enabled);
        assert_eq!(disabled.path.as_deref(), Some(skill_md.as_path()));
        assert!(
            prompt_block(&discovered).is_empty(),
            "disabled skill must not reach the prompt"
        );

        let mut enabled_project = project.clone();
        enabled_project.enabled_skill_ids = vec![id];
        let enabled = discover(&config, Some(&enabled_project));
        let skill = enabled
            .iter()
            .find(|skill| skill.name == "csv-audit")
            .expect("enabled skill");
        assert!(skill.enabled);
        assert_eq!(skill.path.as_deref(), Some(skill_md.as_path()));
        let block = prompt_block(&enabled);
        assert!(
            block.contains(&skill.path.as_deref().unwrap().display().to_string()),
            "{block}"
        );
        assert!(block.contains("Quick CSV audit"), "{block}");

        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn crud_creates_global_skill_and_rejects_unsafe_slugs() {
        let config = temp_dir("gh-crud");
        let created = create(
            &config,
            "global",
            None,
            "review",
            "Review",
            "Checks code",
            "Read the diff.",
        )
        .expect("create");
        assert_eq!(created.id, "global:review");
        assert_eq!(created.slug, "review");
        assert_eq!(created.scope, "global");
        assert!(!created.enabled, "a new skill starts disabled");
        assert_eq!(created.name, "Review");
        assert_eq!(created.description, "Checks code");
        assert_eq!(created.instructions.trim(), "Read the diff.");
        assert!(created.modified_at.is_some());
        let path = config.join("skills/review/SKILL.md");
        assert!(path.is_file());
        assert_eq!(
            std::fs::read_to_string(&path).expect("read"),
            "---\nname: Review\ndescription: Checks code\n---\n\nRead the diff.\n"
        );

        let error = create(&config, "global", None, "review", "Again", "", "x")
            .expect_err("duplicate slug");
        assert!(error.to_string().contains("already exists"), "{error}");

        let mut unsafe_slugs = vec![
            "..".to_string(),
            ".".to_string(),
            "a/b".to_string(),
            "a\\b".to_string(),
            "..\\escape".to_string(),
            "-leading".to_string(),
            "Upper".to_string(),
            "space slug".to_string(),
            "a:b".to_string(),
            ":".to_string(),
            String::new(),
        ];
        unsafe_slugs.push("a".repeat(65));
        for slug in unsafe_slugs {
            let error = create(&config, "global", None, &slug, "Bad", "", "x")
                .expect_err(&format!("slug {slug:?} must be rejected"));
            assert!(!error.to_string().is_empty(), "slug {slug:?}");
        }

        assert!(
            create(&config, "repo", None, "repo-skill", "Repo", "", "x").is_err(),
            "repo skills are read-only"
        );
        assert!(!config.join("skills/a").exists());
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn crud_global_scope_ignores_a_stray_project_id() {
        let config = temp_dir("gh-crud");
        let created = create(
            &config,
            "global",
            Some("prj-stray"),
            "review",
            "Review",
            "",
            "Body.",
        )
        .expect("create");
        assert_eq!(created.id, "global:review");
        assert_eq!(created.project_id, None);
        assert!(!created.enabled);
        assert!(config.join("skills/review/SKILL.md").is_file());
        assert!(
            !config.join("projects").exists(),
            "a global create must not create a project store"
        );

        let sources = temp_dir("gh-crud-src");
        let source = sources.join("incoming.md");
        std::fs::write(
            &source,
            "---\nname: Imported Skill\ndescription: From file\n---\n\nUse it.\n",
        )
        .expect("source");
        let imported =
            import_file(&config, "global", Some("prj-stray"), &source, None).expect("import");
        assert_eq!(imported.id, "global:imported-skill");
        assert_eq!(imported.project_id, None);
        assert!(!imported.enabled);
        assert!(config.join("skills/imported-skill/SKILL.md").is_file());
        assert!(
            !config.join("projects").exists(),
            "a global import must not create a project store"
        );

        let _ = std::fs::remove_dir_all(sources);
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn crud_project_scope_rejects_traversing_project_ids() {
        let config = temp_dir("gh-crud");
        let sources = temp_dir("gh-crud-src");
        let source = sources.join("incoming.md");
        std::fs::write(&source, "---\nname: Incoming\n---\n\nBody.\n").expect("source");
        for project_id in ["..", "../escape", "a/b", "a\\b", ""] {
            let error = create(
                &config,
                "project",
                Some(project_id),
                "review",
                "Review",
                "",
                "x",
            )
            .expect_err(&format!("project id {project_id:?} must be rejected"));
            assert!(
                error.to_string().contains("Invalid project id"),
                "{project_id:?}: {error}"
            );
            let error = import_file(&config, "project", Some(project_id), &source, Some("copy"))
                .expect_err(&format!(
                    "import project id {project_id:?} must be rejected"
                ));
            assert!(
                error.to_string().contains("Invalid project id"),
                "{project_id:?}: {error}"
            );
        }
        assert!(
            !config.join("projects").exists(),
            "a rejected project id must not create a project store"
        );

        let _ = std::fs::remove_dir_all(sources);
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn crud_update_rewrites_frontmatter_and_body_and_keeps_the_id() {
        let config = temp_dir("gh-crud");
        let created = create(
            &config,
            "global",
            None,
            "review",
            "Review",
            "Old",
            "Old body.",
        )
        .expect("create");
        let updated = update(
            &config,
            &[],
            &created.id,
            "Review v2",
            "New description",
            "New body.",
        )
        .expect("update");
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.slug, "review");
        assert_eq!(updated.name, "Review v2");
        assert_eq!(updated.description, "New description");
        assert_eq!(updated.instructions.trim(), "New body.");
        let raw = std::fs::read_to_string(config.join("skills/review/SKILL.md")).expect("read");
        assert!(raw.contains("name: Review v2"), "{raw}");
        assert!(raw.contains("description: New description"), "{raw}");
        assert!(raw.contains("New body."), "{raw}");
        assert!(!raw.contains("Old body."), "{raw}");

        assert!(update(&config, &[], "global:missing", "Missing", "", "x").is_err());

        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn crud_project_scope_lives_in_the_owned_project_store() {
        let db = Db::open_in_memory().expect("db");
        let folder = temp_dir("gh-crud-repo");
        let project = insert_project(&db, &folder);
        let created = create(
            db.config_dir(),
            "project",
            Some(&project.id),
            "weekly-report",
            "Weekly Report",
            "Summary",
            "Build a summary.",
        )
        .expect("create");
        assert_eq!(created.id, format!("project:{}:weekly-report", project.id));
        assert_eq!(created.project_id.as_deref(), Some(project.id.as_str()));
        assert!(!created.enabled, "a new skill starts disabled");
        assert!(db
            .config_dir()
            .join("projects")
            .join(&project.id)
            .join("skills/weekly-report/SKILL.md")
            .is_file());
        let discovered = discover(db.config_dir(), Some(&project));
        assert!(discovered.iter().any(|skill| skill.id == created.id));

        let config = db.config_dir().to_path_buf();
        drop(db);
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn crud_delete_and_duplicate_never_leave_the_owned_roots() {
        let config = temp_dir("gh-crud");
        let created = create(
            &config, "global", None, "review", "Review", "Checks", "Body.",
        )
        .expect("create");
        let copy = duplicate(&config, &[], &created.id, "review-copy").expect("duplicate");
        assert_eq!(copy.id, "global:review-copy");
        assert_eq!(copy.slug, "review-copy");
        assert_eq!(copy.name, "Review");
        assert!(config.join("skills/review-copy/SKILL.md").is_file());
        assert!(duplicate(&config, &[], &created.id, "review-copy").is_err());

        let (_, dir) = resolve_skill(&config, &[], "global:review-copy").expect("resolve");
        assert_eq!(dir, config.join("skills/review-copy"));
        delete(&config, &[], "global:review-copy").expect("delete");
        assert!(!dir.exists());
        assert!(resolve_skill(&config, &[], "global:review-copy").is_err());
        assert!(delete(&config, &[], "global:review-copy").is_err());

        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn crud_import_reads_skill_md_frontmatter_and_validates_the_extension() {
        let config = temp_dir("gh-crud");
        let sources = temp_dir("gh-crud-src");
        let source = sources.join("incoming.md");
        std::fs::write(
            &source,
            "---\nname: \"Imported Skill\"\ndescription: From file\n---\n\nUse it.\n",
        )
        .expect("source");
        let imported = import_file(&config, "global", None, &source, None).expect("import");
        assert_eq!(imported.id, "global:imported-skill");
        assert!(!imported.enabled, "a new import starts disabled");
        assert_eq!(imported.slug, "imported-skill");
        assert_eq!(imported.name, "Imported Skill");
        assert_eq!(imported.description, "From file");
        assert_eq!(imported.instructions.trim(), "Use it.");
        assert!(config.join("skills/imported-skill/SKILL.md").is_file());
        assert!(import_file(&config, "global", None, &source, None).is_err());

        let explicit = import_file(&config, "global", None, &source, Some("custom-slug"))
            .expect("explicit slug");
        assert_eq!(explicit.id, "global:custom-slug");

        let text = sources.join("incoming.txt");
        std::fs::write(&text, "nope").expect("text");
        assert!(import_file(&config, "global", None, &text, None).is_err());
        assert!(import_file(&config, "repo", None, &source, Some("repo-copy")).is_err());
        assert!(import_file(&config, "global", None, &source, Some("../escape")).is_err());

        let _ = std::fs::remove_dir_all(sources);
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn crud_fork_copies_a_global_skill_into_the_project_store() {
        let db = Db::open_in_memory().expect("db");
        let folder = temp_dir("gh-crud-repo");
        let project = insert_project(&db, &folder);
        let global = create(
            db.config_dir(),
            "global",
            None,
            "review",
            "Review",
            "Checks",
            "Read the diff.",
        )
        .expect("create");
        let forked = fork_to_project(
            db.config_dir(),
            std::slice::from_ref(&project),
            &global.id,
            &project.id,
        )
        .expect("fork");
        assert_eq!(forked.id, format!("project:{}:review", project.id));
        assert_eq!(forked.slug, "review");
        assert_eq!(forked.instructions.trim(), "Read the diff.");
        assert!(db
            .config_dir()
            .join("projects")
            .join(&project.id)
            .join("skills/review/SKILL.md")
            .is_file());
        assert!(
            fork_to_project(
                db.config_dir(),
                std::slice::from_ref(&project),
                &global.id,
                &project.id
            )
            .is_err(),
            "the target slug must not be overwritten"
        );
        let project_skill = create(
            db.config_dir(),
            "project",
            Some(&project.id),
            "local",
            "Local",
            "",
            "Local body.",
        )
        .expect("project skill");
        assert!(
            fork_to_project(
                db.config_dir(),
                std::slice::from_ref(&project),
                &project_skill.id,
                &project.id
            )
            .is_err(),
            "only global skills can be forked"
        );

        let config = db.config_dir().to_path_buf();
        drop(db);
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_dir_all(config);
    }

    #[test]
    fn crud_repo_skills_are_read_only() {
        let config = temp_dir("gh-crud");
        let folder = temp_dir("gh-crud-repo");
        let project = temp_project("prj-crud", &folder);
        let repo_dir = folder.join(".g-harness/skills/read-only");
        write_skill(
            &repo_dir,
            "name: Read only\ndescription: Repo\n",
            "Repo body.\n",
        );
        let repo_id = skill_id("repo", Some(&project.id), &repo_dir);
        let discovered = discover(&config, Some(&project));
        assert!(discovered.iter().any(|skill| skill.id == repo_id));

        let (resolved, dir) =
            resolve_skill(&config, std::slice::from_ref(&project), &repo_id).expect("resolve repo");
        assert_eq!(resolved.scope, "repo");
        assert_eq!(dir, repo_dir);

        let source = config.join("incoming.md");
        std::fs::write(&source, "---\nname: Incoming\n---\n\nBody.\n").expect("source");
        assert!(create(&config, "repo", Some(&project.id), "x", "X", "", "x").is_err());
        assert!(update(
            &config,
            std::slice::from_ref(&project),
            &repo_id,
            "x",
            "",
            "x"
        )
        .is_err());
        assert!(delete(&config, std::slice::from_ref(&project), &repo_id).is_err());
        assert!(duplicate(&config, std::slice::from_ref(&project), &repo_id, "copy").is_err());
        assert!(import_file(&config, "repo", Some(&project.id), &source, Some("copy")).is_err());

        let foreign = temp_dir("gh-crud-foreign");
        write_skill(&foreign.join("foreign"), "name: Foreign\n", "No.\n");
        let foreign_dir = std::fs::canonicalize(foreign.join("foreign")).expect("canonical");
        let foreign_id = format!(
            "repo:{}",
            foreign_dir.display().to_string().replace('\\', "/")
        );
        assert!(resolve_skill(&config, std::slice::from_ref(&project), &foreign_id).is_err());
        assert!(resolve_skill(&config, &[project], "global:../escape").is_err());
        assert!(resolve_skill(&config, &[], "project:../escape:skill").is_err());

        let _ = std::fs::remove_dir_all(foreign);
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_dir_all(config);
    }
}
