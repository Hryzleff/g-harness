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

pub fn global_prompts_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("PI_CODING_AGENT_DIR") {
        return Some(PathBuf::from(dir).join("prompts"));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(
        PathBuf::from(home)
            .join(".pi")
            .join("agent")
            .join("prompts"),
    )
}

pub fn project_prompts_dirs(folders: &[String]) -> Vec<PathBuf> {
    folders
        .iter()
        .map(|folder| Path::new(folder).join(".pi").join("prompts"))
        .filter(|dir| dir.is_dir())
        .collect()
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

/// Rebuilds the runtime prompt directory so edits made by `/learn` are visible
/// on the next turn. Global wins over project, then project folders in order.
pub fn copy_prompts(target: &Path, folders: &[String]) -> usize {
    copy_prompts_from(global_prompts_dir().as_deref(), target, folders)
}

fn copy_prompts_from(global: Option<&Path>, target: &Path, folders: &[String]) -> usize {
    let _ = std::fs::remove_dir_all(target);
    std::fs::create_dir_all(target).ok();
    let mut copied_names: HashSet<String> = HashSet::new();

    let mut sources: Vec<PathBuf> = Vec::new();
    if let Some(global) = global {
        sources.extend(scan_dir(global).into_iter().map(|file| file.path));
    }
    for dir in project_prompts_dirs(folders) {
        sources.extend(scan_dir(&dir).into_iter().map(|file| file.path));
    }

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

    if let Some(global) = global_prompts_dir() {
        for file in scan_dir(&global) {
            commands.push(prompt_command(file, "Global"));
        }
    }

    let project = match project_id {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    if let Some(project) = &project {
        for dir in project_prompts_dirs(&project.folders) {
            for file in scan_dir(&dir) {
                commands.push(prompt_command(file, "Project"));
            }
        }
        for skill in active_skills(db, project)? {
            let slug = slugify(&skill.name);
            commands.push(SlashCommand {
                name: format!("skill:{slug}"),
                description: skill.description.clone(),
                source: if skill.scope == "global" {
                    "Global".into()
                } else {
                    "Project".into()
                },
                kind: "skill".into(),
                argument_hint: None,
                path: None,
            });
        }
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

fn active_skills(db: &Db, project: &Project) -> Result<Vec<crate::models::Skill>, AppError> {
    let _ = db;
    Ok(crate::skills::discover(Some(project))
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

    #[test]
    fn rebuilds_runtime_prompts_from_disk() {
        let root = temp_dir("copy-root");
        let global = root.join("global");
        let target = root.join("target");
        std::fs::create_dir_all(&global).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(global.join("one.md"), "one").unwrap();
        std::fs::write(global.join("two.md"), "two").unwrap();
        std::fs::write(target.join("two.md"), "stale").unwrap();
        std::fs::write(target.join("removed.md"), "stale").unwrap();

        let folder_dir = root.join("folder");
        let prompts = folder_dir.join(".pi").join("prompts");
        std::fs::create_dir_all(&prompts).unwrap();
        std::fs::write(prompts.join("project.md"), "project").unwrap();
        let files = folder_dir.display().to_string();

        let copied = copy_prompts_from(Some(&global), &target, std::slice::from_ref(&files));

        assert_eq!(copied, 3);
        assert_eq!(
            std::fs::read_to_string(target.join("two.md")).unwrap(),
            "two"
        );
        assert!(!target.join("removed.md").exists());
        assert_eq!(
            std::fs::read_to_string(target.join("one.md")).unwrap(),
            "one"
        );
        assert_eq!(
            std::fs::read_to_string(target.join("project.md")).unwrap(),
            "project"
        );

        std::fs::write(global.join("two.md"), "two-updated").unwrap();
        copy_prompts_from(Some(&global), &target, std::slice::from_ref(&files));
        assert_eq!(
            std::fs::read_to_string(target.join("two.md")).unwrap(),
            "two-updated"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
