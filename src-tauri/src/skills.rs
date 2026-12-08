use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::error::AppError;
use crate::models::{Project, Skill};
use crate::slash::slugify;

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
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    // Only `<slug>/SKILL.md` counts; a loose Markdown file is not a skill.
    let mut skill_dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    skill_dirs.sort();
    for skill_dir in skill_dirs {
        let Some(skill) = read_skill(&skill_dir, scope, project_id, project) else {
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
) -> Option<Skill> {
    let path = skill_dir.join("SKILL.md");
    if !path.is_file() {
        return None;
    }
    let content = std::fs::read_to_string(&path).ok()?;
    let (meta, instructions) = split_frontmatter(&content);
    let slug = dir_slug(skill_dir);
    let id = skill_id(scope, project_id, skill_dir);
    let name = meta_value(&meta, "name").unwrap_or(slug);
    let description = meta_value(&meta, "description").unwrap_or_default();
    let enabled = project
        .map(|project| {
            project
                .enabled_skill_ids
                .iter()
                .any(|candidate| candidate == &id)
        })
        .unwrap_or(false);
    Some(Skill {
        id,
        name,
        description,
        token_estimate: (instructions.chars().count() / 4).max(1) as u32,
        instructions,
        scope: scope.to_string(),
        project_id: project_id.map(str::to_string),
        enabled,
        path: Some(path),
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

/// Writes a real `<config_dir>/projects/<project_id>/skills/<slug>/SKILL.md`.
pub fn create_project_skill(
    config_dir: &Path,
    project: &Project,
    name: &str,
    description: &str,
    instructions: &str,
) -> Result<Skill, AppError> {
    let slug = slugify(name);
    if slug.is_empty() {
        return Err(AppError::Other(
            "Skill name must contain letters or digits".into(),
        ));
    }
    let dir = project_store_skills_dir(config_dir, project).join(&slug);
    std::fs::create_dir_all(&dir)?;
    let body = format!(
        "---\nname: {name}\ndescription: {description}\n---\n\n{instructions}\n",
        name = single_line(name),
        description = single_line(description),
        instructions = instructions.trim()
    );
    std::fs::write(dir.join("SKILL.md"), body)?;
    let id = skill_id("project", Some(project.id.as_str()), &dir);
    discover(config_dir, Some(project))
        .into_iter()
        .find(|skill| skill.id == id)
        .ok_or_else(|| AppError::Other("Could not read the created SKILL.md".into()))
}

fn single_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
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
                meta.push((
                    key.trim().to_lowercase(),
                    value
                        .trim()
                        .trim_matches(|c| c == '"' || c == '\'')
                        .trim()
                        .to_string(),
                ));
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

fn meta_value(meta: &[(String, String)], key: &str) -> Option<String> {
    meta.iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
        .filter(|value| !value.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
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

    fn test_skill(name: &str, enabled: bool, path: Option<PathBuf>) -> Skill {
        Skill {
            id: format!("skill-{name}"),
            name: name.into(),
            description: format!("{name} description"),
            instructions: String::new(),
            scope: "project".into(),
            project_id: None,
            token_estimate: 1,
            enabled,
            path,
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
    fn creating_skill_writes_into_the_owned_project_store() {
        let config = temp_dir("gh-cfg");
        let folder = temp_dir("gh-repo");
        let project = temp_project("prj-test", &folder);
        let skill = create_project_skill(
            &config,
            &project,
            "Weekly Report",
            "Summary",
            "Build a summary.",
        )
        .expect("create");
        assert_eq!(skill.id, "project:prj-test:weekly-report");
        assert!(config
            .join("projects/prj-test/skills/weekly-report/SKILL.md")
            .is_file());
        assert!(
            !folder.join(".pi").exists(),
            "the old .pi writer must be gone"
        );
        assert!(discover(&config, Some(&project))
            .iter()
            .any(|s| s.name == "Weekly Report"));
        let _ = std::fs::remove_dir_all(folder);
        let _ = std::fs::remove_dir_all(config);
    }
}
