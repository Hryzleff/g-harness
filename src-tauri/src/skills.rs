use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::error::AppError;
use crate::models::{Project, Skill};
use crate::slash::slugify;

pub fn global_skills_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("PI_CODING_AGENT_DIR") {
        return Some(PathBuf::from(dir).join("skills"));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".pi").join("agent").join("skills"))
}

fn project_skill_dirs(project: &Project) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for folder in &project.folders {
        let root = Path::new(folder);
        dirs.push(root.join(".pi").join("skills"));
        dirs.push(root.join("skills"));
    }
    dirs
}

/// Disk is the only source of truth; the UI never invents skills.
pub fn discover(project: Option<&Project>) -> Vec<Skill> {
    let mut result = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    if let Some(global) = global_skills_dir() {
        collect_dir(&global, "global", None, project, &mut result, &mut seen);
    }
    if let Some(project) = project {
        for dir in project_skill_dirs(project) {
            collect_dir(
                &dir,
                "project",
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

pub fn discover_all(projects: &[Project]) -> Vec<Skill> {
    let mut result = discover(None);
    let mut seen: HashSet<String> = result.iter().map(|skill| skill.id.clone()).collect();
    for project in projects {
        for skill in discover(Some(project)) {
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
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            paths.push(path.join("SKILL.md"));
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("md") {
            paths.push(path);
        }
    }
    paths.sort();
    for path in paths {
        let Some(skill) = read_skill(&path, scope, project_id, project) else {
            continue;
        };
        if seen.insert(skill.id.clone()) {
            result.push(skill);
        }
    }
}

fn read_skill(
    path: &Path,
    scope: &str,
    project_id: Option<&str>,
    project: Option<&Project>,
) -> Option<Skill> {
    if !path.is_file() {
        return None;
    }
    let content = std::fs::read_to_string(path).ok()?;
    let meta = frontmatter(&content);
    let fallback_name = path
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string()
        });
    let name = meta_value(&meta, "name").unwrap_or(fallback_name);
    let description = meta_value(&meta, "description")
        .or_else(|| {
            content
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && !line.starts_with('#') && !line.starts_with("---"))
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Skill from file".to_string());
    let enabled = project
        .map(|project| {
            project
                .enabled_skill_ids
                .iter()
                .any(|id| id == &skill_id(path))
        })
        .unwrap_or(false);
    Some(Skill {
        id: skill_id(path),
        name,
        description,
        instructions: content.clone(),
        scope: scope.to_string(),
        project_id: project_id.map(str::to_string),
        token_estimate: (content.chars().count() / 4).max(1) as u32,
        enabled,
        path: Some(path.to_path_buf()),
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

pub fn skill_id(path: &Path) -> String {
    format!("skill-file:{}", path.display())
}

/// Writes a real `.pi/skills/<slug>/SKILL.md` so the skill survives restarts.
pub fn create_project_skill(
    project: &Project,
    name: &str,
    description: &str,
    instructions: &str,
) -> Result<Skill, AppError> {
    let folder = project
        .folders
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_dir())
        .ok_or_else(|| {
            AppError::Other("Attach an existing project folder: skills live on disk".into())
        })?;
    let slug = slugify(name);
    if slug.is_empty() {
        return Err(AppError::Other(
            "Skill name must contain letters or digits".into(),
        ));
    }
    let dir = folder.join(".pi").join("skills").join(&slug);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("SKILL.md");
    let front_name = meta_value(&frontmatter(instructions), "name");
    let body = format!(
        "---\nname: {name}\ndescription: {description}\n---\n\n{instructions}\n",
        name = front_name.unwrap_or_else(|| slug.clone()),
        description = description.replace('\n', " "),
        instructions = instructions.trim()
    );
    std::fs::write(&path, body)?;
    read_skill(&path, "project", Some(project.id.as_str()), Some(project))
        .ok_or_else(|| AppError::Other("Could not read the created SKILL.md".into()))
}

fn frontmatter(content: &str) -> Vec<(String, String)> {
    let trimmed = content.strip_prefix('\u{feff}').unwrap_or(content);
    if !trimmed.starts_with("---") {
        return Vec::new();
    }
    let mut meta = Vec::new();
    let mut lines = trimmed.lines();
    lines.next();
    for line in lines {
        if line.trim() == "---" {
            break;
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
    }
    meta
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

    fn temp_project() -> Project {
        let root = std::env::temp_dir().join(format!("nv-skills-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        Project {
            id: "prj-test".into(),
            name: "Test".into(),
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

    #[test]
    fn discovers_skill_files_from_project_disk() {
        let project = temp_project();
        let folder = PathBuf::from(&project.folders[0]);
        let dir = folder.join(".pi").join("skills").join("csv-audit");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("SKILL.md"),
            "---\ndescription: Quick CSV audit\n---\nCheck the file.\n",
        )
        .unwrap();
        let skills = discover(Some(&project));
        let skill = skills
            .iter()
            .find(|s| s.name == "csv-audit")
            .expect("skill");
        assert_eq!(skill.description, "Quick CSV audit");
        assert_eq!(skill.scope, "project");
        let _ = std::fs::remove_dir_all(folder);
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
        let project = temp_project();
        let folder = PathBuf::from(&project.folders[0]);
        let dir = folder.join(".pi").join("skills").join("csv-audit");
        std::fs::create_dir_all(&dir).unwrap();
        let skill_md = dir.join("SKILL.md");
        std::fs::write(
            &skill_md,
            "---\ndescription: Quick CSV audit\n---\nCheck the file.\n",
        )
        .unwrap();

        let discovered = discover(Some(&project));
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
        enabled_project.enabled_skill_ids = vec![skill_id(&skill_md)];
        let enabled = discover(Some(&enabled_project));
        let skill = enabled
            .iter()
            .find(|skill| skill.name == "csv-audit")
            .expect("enabled skill");
        assert!(skill.enabled);
        assert_eq!(skill.path.as_deref(), Some(skill_md.as_path()));
        let block = prompt_block(&enabled);
        assert!(block.contains(&skill_md.display().to_string()), "{block}");
        assert!(block.contains("Quick CSV audit"), "{block}");

        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn creating_skill_writes_real_file() {
        let project = temp_project();
        let skill = create_project_skill(&project, "weekly-report", "Summary", "Build a summary.")
            .expect("create");
        assert!(Path::new(&skill.id["skill-file:".len()..]).is_file());
        assert!(discover(Some(&project))
            .iter()
            .any(|s| s.name == "weekly-report"));
        let _ = std::fs::remove_dir_all(&project.folders[0]);
    }
}
