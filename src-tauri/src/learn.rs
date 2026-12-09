//! Native `/learn`: build the review prompt, parse and validate the model's
//! proposal, and apply it to G Harness-owned stores only.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::db::Db;
use crate::error::AppError;
use crate::models::{Project, Session, UpdateProjectInput};
use crate::skills;
use crate::slash;

pub const PROPOSAL_FENCE: &str = "learning-proposal";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningProposal {
    pub version: u32,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub items: Vec<LearningItem>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningItem {
    pub kind: String,
    pub operation: String,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub argument_hint: Option<String>,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub rationale: String,
    #[serde(default)]
    pub validation: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedItem {
    pub kind: String,
    pub operation: String,
    pub scope: String,
    pub slug: Option<String>,
    pub name: Option<String>,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub summary: String,
    pub applied: usize,
    pub items: Vec<AppliedItem>,
}

const VALID_KINDS: [&str; 6] = [
    "global_rule",
    "project_rule",
    "global_skill",
    "project_skill",
    "global_prompt",
    "project_prompt",
];
const VALID_OPERATIONS: [&str; 3] = ["create", "update", "append"];

fn is_project_kind(kind: &str) -> bool {
    kind == "project_rule" || kind == "project_skill" || kind == "project_prompt"
}

fn is_skill_kind(kind: &str) -> bool {
    kind == "global_skill" || kind == "project_skill"
}

fn is_prompt_kind(kind: &str) -> bool {
    kind == "global_prompt" || kind == "project_prompt"
}

fn scope_of(kind: &str) -> &'static str {
    if kind.starts_with("global_") {
        "global"
    } else {
        "project"
    }
}

fn foreign_reference(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    let markers = [
        ("~/.pi", "~/.pi"),
        ("\\.pi\\", ".pi\\"),
        ("/.pi/", ".pi/"),
        (".pi\\", ".pi\\"),
        ("agents.md", "AGENTS.md"),
        ("claude.md", "CLAUDE.md"),
    ];
    markers
        .iter()
        .find(|(needle, _)| lower.contains(needle))
        .map(|(_, label)| *label)
}

fn validate_item(item: &LearningItem, project: Option<&Project>) -> Result<LearningItem, AppError> {
    if !VALID_KINDS.contains(&item.kind.as_str()) {
        return Err(AppError::Other(format!(
            "Unknown learning item kind {:?}",
            item.kind
        )));
    }
    if !VALID_OPERATIONS.contains(&item.operation.as_str()) {
        return Err(AppError::Other(format!(
            "Unknown learning operation {:?}",
            item.operation
        )));
    }
    if item.content.trim().is_empty() {
        return Err(AppError::Other(format!(
            "Learning item {} has empty content",
            item.kind
        )));
    }
    if item.rationale.trim().is_empty() {
        return Err(AppError::Other(format!(
            "Learning item {} has no rationale",
            item.kind
        )));
    }
    if item.validation.trim().is_empty() {
        return Err(AppError::Other(format!(
            "Learning item {} has no validation",
            item.kind
        )));
    }
    if is_project_kind(&item.kind) && project.is_none() {
        return Err(AppError::Other(format!(
            "Learning item {} requires an active project",
            item.kind
        )));
    }
    for text in [
        item.content.as_str(),
        item.rationale.as_str(),
        item.validation.as_str(),
        item.name.as_deref().unwrap_or_default(),
        item.description.as_deref().unwrap_or_default(),
        item.argument_hint.as_deref().unwrap_or_default(),
    ] {
        if let Some(marker) = foreign_reference(text) {
            return Err(AppError::Other(format!(
                "Learning item {} references a foreign harness path: {marker}",
                item.kind
            )));
        }
    }

    let mut item = item.clone();
    if is_skill_kind(&item.kind) || is_prompt_kind(&item.kind) {
        let slug = match item
            .slug
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(slug) => slug.to_string(),
            None if item.operation == "create" => {
                let name = item.name.as_deref().unwrap_or_default();
                if name.trim().is_empty() {
                    return Err(AppError::Other(format!(
                        "Learning item {} needs a slug or a name",
                        item.kind
                    )));
                }
                slash::slugify(name)
            }
            None => {
                return Err(AppError::Other(format!(
                    "Learning item {} needs a slug for {}",
                    item.kind, item.operation
                )));
            }
        };
        skills::validate_slug(&slug)?;
        item.slug = Some(slug);
    }
    Ok(item)
}

/// Parses the fenced JSON block and validates every item against the current
/// project. No store is touched here.
pub fn parse_and_validate(
    db: &Db,
    session: &Session,
    proposal_json: &str,
) -> Result<LearningProposal, AppError> {
    let proposal: LearningProposal = serde_json::from_str(proposal_json)
        .map_err(|error| AppError::Other(format!("Invalid learning proposal JSON: {error}")))?;
    if proposal.version != 1 {
        return Err(AppError::Other(format!(
            "Unsupported learning proposal version: {}",
            proposal.version
        )));
    }
    if proposal.summary.trim().is_empty() {
        return Err(AppError::Other(
            "Learning proposal summary is required".into(),
        ));
    }
    if proposal.items.is_empty() {
        return Err(AppError::Other(
            "Learning proposal contains no items".into(),
        ));
    }
    let project = match session.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    let current_global_rules = db.global_rules_markdown()?;
    let current_project_rules = project
        .as_ref()
        .map(|project| project.rules_markdown.clone())
        .unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    let mut rule_operations: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut items = Vec::with_capacity(proposal.items.len());
    for item in &proposal.items {
        let item = validate_item(item, project.as_ref())?;
        if item.kind == "global_rule" || item.kind == "project_rule" {
            if item.operation == "create" {
                let current = if item.kind == "global_rule" {
                    &current_global_rules
                } else {
                    &current_project_rules
                };
                if !current.trim().is_empty() {
                    return Err(AppError::Other(format!(
                        "Learning item {} cannot use operation \"create\" because existing rules are not empty; use \"append\" to add a rule or \"update\" to rewrite the document",
                        item.kind
                    )));
                }
            }
            rule_operations
                .entry(item.kind.clone())
                .or_default()
                .push(item.operation.clone());
        } else {
            let key = format!(
                "{}:{}",
                item.kind,
                item.slug.clone().unwrap_or_else(|| "rule".into())
            );
            if !seen.insert(key) {
                return Err(AppError::Other(format!(
                    "Learning proposal repeats the target {}",
                    item.kind
                )));
            }
        }
        items.push(item);
    }
    for (kind, operations) in &rule_operations {
        let updates = operations
            .iter()
            .filter(|operation| operation.as_str() == "update")
            .count();
        if updates > 1 {
            return Err(AppError::Other(format!(
                "Learning proposal contains more than one update for the rule target {kind}"
            )));
        }
        if updates > 0 && operations.len() > 1 {
            return Err(AppError::Other(format!(
                "Learning proposal mixes update with append/create for the rule target {kind}"
            )));
        }
    }
    Ok(LearningProposal {
        version: 1,
        summary: proposal.summary.trim().to_string(),
        items,
    })
}

fn without_line_ending(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

fn opening_fence_length(line: &str) -> Option<usize> {
    let line = without_line_ending(line);
    let trimmed = line.trim_start_matches([' ', '\t']);
    let ticks = trimmed
        .bytes()
        .take_while(|character| *character == b'`')
        .count();
    if ticks < 3 {
        return None;
    }
    if trimmed[ticks..].trim_end_matches([' ', '\t']) == PROPOSAL_FENCE {
        Some(ticks)
    } else {
        None
    }
}

fn is_closing_fence(line: &str, fence_length: usize) -> bool {
    let trimmed = without_line_ending(line).trim();
    trimmed.len() >= fence_length && trimmed.chars().all(|character| character == '`')
}

/// Extracts the first ```learning-proposal block from an assistant answer.
/// Only a separate closing fence line with at least as many backticks as the
/// opening fence terminates the block, so nested Markdown fences inside JSON
/// string values are preserved.
#[allow(dead_code)]
pub fn extract_proposal(content: &str) -> Result<&str, AppError> {
    let mut fence_length = None;
    let mut body_start = 0;
    let mut offset = 0;
    for line in content.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        if let Some(length) = fence_length {
            if is_closing_fence(line, length) {
                let json = content[body_start..line_start].trim();
                if json.is_empty() {
                    return Err(AppError::Other(
                        "The learning-proposal block is empty".into(),
                    ));
                }
                return Ok(json);
            }
        } else if let Some(length) = opening_fence_length(line) {
            fence_length = Some(length);
            body_start = offset;
        }
    }
    match fence_length {
        Some(_) => Err(AppError::Other("Unclosed learning-proposal fence".into())),
        None => Err(AppError::Other("No learning-proposal block found".into())),
    }
}

fn rule_target(session: &Session) -> String {
    if session.project_id.is_some() {
        "project".into()
    } else {
        "global".into()
    }
}

/// Prompt for `/learn [focus]`. The inventory is deliberately compact: rules
/// are bounded, skills/prompts are name + scope + description.
pub fn build_prompt(db: &Db, session: &Session, focus: Option<&str>) -> Result<String, AppError> {
    let project = match session.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    let global_rules = db.global_rules_markdown()?;
    let project_rules = project
        .as_ref()
        .map(|project| project.rules_markdown.clone())
        .unwrap_or_default();
    let skill_rows = skills::discover(db.config_dir(), project.as_ref())
        .into_iter()
        .map(|skill| {
            format!(
                "- {:?} slug={} scope={} project={} enabled={} — {}",
                skill.name,
                skill.slug,
                skill.scope,
                skill.project_id.as_deref().unwrap_or("-"),
                skill.enabled,
                skill.description
            )
        })
        .collect::<Vec<_>>();
    let prompt_rows = slash::list_prompts(db.config_dir(), project.as_ref())
        .into_iter()
        .map(|prompt| {
            format!(
                "- {} scope={} project={} — {}",
                prompt.name,
                prompt.scope,
                prompt.project_id.as_deref().unwrap_or("-"),
                prompt.description
            )
        })
        .collect::<Vec<_>>();
    let bound = |text: &str| -> String {
        if text.chars().count() > 4000 {
            format!(
                "{}\n[truncated]",
                text.chars().take(4000).collect::<String>()
            )
        } else {
            text.to_string()
        }
    };
    let focus = focus.unwrap_or("").trim();
    Ok(format!(
        r#"You are the G Harness learning reviewer. Review this conversation for durable lessons: user corrections, repeated mistakes, missing project facts, and reusable procedures.

If there is nothing to learn, say so honestly and do NOT emit a proposal block. Do not invent lessons.

Output exactly one human-readable review first, then one fenced block:

```{PROPOSAL_FENCE}
{{
  "version": 1,
  "summary": "one sentence",
  "items": [
    {{
      "kind": "global_rule | project_rule | global_skill | project_skill | global_prompt | project_prompt",
      "operation": "create | update | append",
      "slug": "optional-skill-or-prompt-slug",
      "name": "optional display name",
      "description": "optional description",
      "argumentHint": "optional prompt hint",
      "content": "the exact Markdown to store",
      "rationale": "why this lesson is durable",
      "validation": "how the next turn proves it worked"
    }}
  ]
}}
```

Rules:
- Only G Harness stores are writable. Never reference ~/.pi, .pi/, AGENTS.md or CLAUDE.md.
- project_* kinds require the current project; global_* kinds apply to every chat.
- A skill/prompt create needs a lowercase ASCII slug or a name to derive it. update/append need the existing slug.
- For global_rule and project_rule use operation: "append" to add a rule (multiple append items are allowed). Use operation: "update" only to rewrite the whole rules document. Never use operation: "create" for rules.
- content must be complete Markdown, not a diff or a placeholder.
- Prefer one precise rule or one small skill over a large document.

Current inventory:
- Project: {project_line}
- Global rules: {global_rules}
- Project rules: {project_rules}
- Active skills:
{skills}
- Prompts:
{prompts}

Focus: {focus}
"#,
        project_line = project
            .as_ref()
            .map(|project| format!("{} ({})", project.name, project.id))
            .unwrap_or_else(|| "none (global profile)".to_string()),
        global_rules = bound(&global_rules),
        project_rules = bound(&project_rules),
        skills = if skill_rows.is_empty() {
            "- none".to_string()
        } else {
            skill_rows.join("\n")
        },
        prompts = if prompt_rows.is_empty() {
            "- none".to_string()
        } else {
            prompt_rows.join("\n")
        },
        focus = if focus.is_empty() {
            "general review"
        } else {
            focus
        },
    ))
}

fn find_skill(
    db: &Db,
    project: Option<&Project>,
    scope: &str,
    project_id: Option<&str>,
    slug: &str,
) -> Result<Option<crate::models::Skill>, AppError> {
    Ok(skills::discover(db.config_dir(), project)
        .into_iter()
        .find(|skill| {
            skill.scope == scope && skill.slug == slug && skill.project_id.as_deref() == project_id
        }))
}

fn find_prompt(
    db: &Db,
    project: Option<&Project>,
    scope: &str,
    project_id: Option<&str>,
    slug: &str,
) -> Result<Option<crate::models::PromptRecord>, AppError> {
    Ok(slash::list_prompts(db.config_dir(), project)
        .into_iter()
        .find(|prompt| {
            prompt.scope == scope
                && prompt.name == slug
                && prompt.project_id.as_deref() == project_id
        }))
}

fn set_project_rules(db: &Db, project_id: &str, rules: &str) -> Result<(), AppError> {
    let input = UpdateProjectInput {
        name: None,
        description: None,
        rules_markdown: Some(rules.to_string()),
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
    };
    db.update_project(project_id, &input)?;
    Ok(())
}

fn append_markdown(current: &str, addition: &str) -> String {
    if current.trim().is_empty() {
        addition.trim().to_string()
    } else {
        format!("{}\n\n{}", current.trim_end(), addition.trim())
    }
}

struct FileSnapshot {
    path: PathBuf,
    previous: Option<Vec<u8>>,
    remove_dir_on_rollback: Option<PathBuf>,
}

fn capture_file(path: &Path) -> FileSnapshot {
    FileSnapshot {
        path: path.to_path_buf(),
        previous: std::fs::read(path).ok(),
        remove_dir_on_rollback: None,
    }
}

fn restore(snapshots: &[FileSnapshot]) {
    for snapshot in snapshots.iter().rev() {
        match &snapshot.previous {
            Some(bytes) => {
                let _ = std::fs::write(&snapshot.path, bytes);
            }
            None => {
                let _ = std::fs::remove_file(&snapshot.path);
                if let Some(dir) = &snapshot.remove_dir_on_rollback {
                    let _ = std::fs::remove_dir_all(dir);
                }
            }
        }
    }
}

/// Applies a validated proposal. Every item is checked before the first write;
/// a mid-apply failure restores the captured DB rules and files.
pub fn apply(db: &Db, session: &Session, proposal_json: &str) -> Result<ApplyReport, AppError> {
    let proposal = parse_and_validate(db, session, proposal_json)?;
    let project = match session.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    let mut snapshots: Vec<FileSnapshot> = Vec::new();
    let old_global_rules = db.global_rules_markdown()?;
    let old_project_rules = project
        .as_ref()
        .map(|project| project.rules_markdown.clone());
    let old_global_enabled_skill_ids = db.global_enabled_skill_ids()?;
    let old_project_enabled_skill_ids = project
        .as_ref()
        .map(|project| project.enabled_skill_ids.clone());
    let mut reports = Vec::with_capacity(proposal.items.len());

    let result = (|| -> Result<(), AppError> {
        for item in &proposal.items {
            let scope = scope_of(&item.kind);
            match item.kind.as_str() {
                "global_rule" => {
                    let next = if item.operation == "append" {
                        append_markdown(&db.global_rules_markdown()?, &item.content)
                    } else {
                        item.content.trim().to_string()
                    };
                    db.set_global_rules(&next)?;
                    reports.push(report(item, "global", None, "global rules updated"));
                }
                "project_rule" => {
                    let project = project
                        .as_ref()
                        .ok_or_else(|| AppError::Other("project_rule needs a project".into()))?;
                    let current = db.project(&project.id)?.rules_markdown;
                    let next = if item.operation == "append" {
                        append_markdown(&current, &item.content)
                    } else {
                        item.content.trim().to_string()
                    };
                    set_project_rules(db, &project.id, &next)?;
                    reports.push(report(
                        item,
                        "project",
                        Some(&project.id),
                        "project rules updated",
                    ));
                }
                "global_skill" | "project_skill" => {
                    let slug = item.slug.as_deref().unwrap_or_default();
                    let is_global = item.kind == "global_skill";
                    let target_project = if is_global {
                        None
                    } else {
                        Some(project.as_ref().ok_or_else(|| {
                            AppError::Other("project skill needs a project".into())
                        })?)
                    };
                    let project_id = target_project.map(|project| project.id.as_str());
                    let existing = find_skill(db, target_project, scope, project_id, slug)?;
                    let name = item
                        .name
                        .clone()
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_else(|| slug.replace('-', " "));
                    let description = item.description.clone().unwrap_or_else(|| {
                        existing
                            .as_ref()
                            .map(|skill| skill.description.clone())
                            .unwrap_or_default()
                    });
                    let instructions = if item.operation == "append" {
                        let existing = existing.as_ref().ok_or_else(|| {
                            AppError::Other(format!("Skill {slug} does not exist to append to"))
                        })?;
                        snapshots.push(capture_file(
                            existing
                                .path
                                .as_ref()
                                .ok_or_else(|| AppError::Other("Skill has no path".into()))?,
                        ));
                        append_markdown(&existing.instructions, &item.content)
                    } else {
                        item.content.trim().to_string()
                    };
                    let skill_id = match existing {
                        Some(existing) if item.operation != "create" => {
                            let path = existing
                                .path
                                .as_ref()
                                .ok_or_else(|| AppError::Other("Skill has no path".into()))?;
                            if snapshots.last().map(|s| &s.path) != Some(path) {
                                snapshots.push(capture_file(path));
                            }
                            skills::update(
                                db.config_dir(),
                                &db.projects()?,
                                &existing.id,
                                &name,
                                &description,
                                &instructions,
                            )?;
                            existing.id
                        }
                        _ if item.operation == "create" => {
                            let created = skills::create(
                                db.config_dir(),
                                scope,
                                project_id,
                                slug,
                                &name,
                                &description,
                                &instructions,
                            )?;
                            if let Some(path) = created.path.as_ref() {
                                if let Some(dir) = path.parent() {
                                    snapshots.push(FileSnapshot {
                                        path: path.clone(),
                                        previous: None,
                                        remove_dir_on_rollback: Some(dir.to_path_buf()),
                                    });
                                }
                            }
                            created.id
                        }
                        _ => {
                            return Err(AppError::Other(format!(
                                "Skill {slug} does not exist to {}",
                                item.operation
                            )));
                        }
                    };
                    if is_global {
                        db.set_global_skill_enabled(&skill_id, true)?;
                        // A global skill created from a project chat must be
                        // visible to that project on its very next turn.
                        if let Some(project) = project.as_ref() {
                            db.set_project_skill_enabled(&project.id, &skill_id, true)?;
                        }
                    } else if let Some(project_id) = project_id {
                        db.set_project_skill_enabled(project_id, &skill_id, true)?;
                    }
                    reports.push(report(item, scope, project_id, "skill stored and enabled"));
                }
                "global_prompt" | "project_prompt" => {
                    let slug = item.slug.as_deref().unwrap_or_default();
                    let is_global = item.kind == "global_prompt";
                    let project = if is_global {
                        None
                    } else {
                        Some(project.as_ref().ok_or_else(|| {
                            AppError::Other("project prompt needs a project".into())
                        })?)
                    };
                    let project_id = project.map(|project| project.id.as_str());
                    let existing = find_prompt(db, project, scope, project_id, slug)?;
                    let body = if item.operation == "append" {
                        let existing = existing.as_ref().ok_or_else(|| {
                            AppError::Other(format!("Prompt {slug} does not exist to append to"))
                        })?;
                        snapshots.push(capture_file(&existing.path));
                        append_markdown(&existing.body, &item.content)
                    } else {
                        item.content.trim().to_string()
                    };
                    let description = item.description.clone().unwrap_or_else(|| {
                        existing
                            .as_ref()
                            .map(|prompt| prompt.description.clone())
                            .unwrap_or_default()
                    });
                    match existing {
                        Some(existing) if item.operation != "create" => {
                            snapshots.push(capture_file(&existing.path));
                            let hint = item
                                .argument_hint
                                .as_deref()
                                .or(existing.argument_hint.as_deref());
                            slash::update_prompt(
                                db.config_dir(),
                                &db.projects()?,
                                &existing.id,
                                &description,
                                hint,
                                &body,
                            )?;
                        }
                        _ if item.operation == "create" => {
                            let created = slash::create_prompt(
                                db.config_dir(),
                                scope,
                                project_id,
                                slug,
                                &description,
                                item.argument_hint.as_deref(),
                                &body,
                            )?;
                            snapshots.push(FileSnapshot {
                                path: created.path.clone(),
                                previous: None,
                                remove_dir_on_rollback: None,
                            });
                        }
                        _ => {
                            return Err(AppError::Other(format!(
                                "Prompt {slug} does not exist to {}",
                                item.operation
                            )));
                        }
                    }
                    reports.push(report(item, scope, project_id, "prompt stored"));
                }
                other => {
                    return Err(AppError::Other(format!(
                        "Unsupported learning kind {other}"
                    )));
                }
            }
        }
        Ok(())
    })();

    if let Err(error) = result {
        restore(&snapshots);
        db.set_global_rules(&old_global_rules)?;
        db.set_global_enabled_skill_ids(&old_global_enabled_skill_ids)?;
        if let (Some(project), Some(old)) = (project.as_ref(), old_project_rules.as_ref()) {
            set_project_rules(db, &project.id, old)?;
        }
        if let (Some(project), Some(old)) =
            (project.as_ref(), old_project_enabled_skill_ids.as_ref())
        {
            db.set_project_enabled_skill_ids(&project.id, old)?;
        }
        return Err(error);
    }

    let payload = json!({
        "summary": proposal.summary,
        "target": rule_target(session),
        "items": reports,
    });
    if let Err(error) = db.log_audit(
        Some(session.id.as_str()),
        session.project_id.as_deref(),
        "learn_apply",
        &payload.to_string(),
    ) {
        restore(&snapshots);
        db.set_global_rules(&old_global_rules)?;
        db.set_global_enabled_skill_ids(&old_global_enabled_skill_ids)?;
        if let (Some(project), Some(old)) = (project.as_ref(), old_project_rules.as_ref()) {
            set_project_rules(db, &project.id, old)?;
        }
        if let (Some(project), Some(old)) =
            (project.as_ref(), old_project_enabled_skill_ids.as_ref())
        {
            db.set_project_enabled_skill_ids(&project.id, old)?;
        }
        return Err(error);
    }

    Ok(ApplyReport {
        summary: proposal.summary,
        applied: reports.len(),
        items: reports,
    })
}

fn report(item: &LearningItem, scope: &str, project_id: Option<&str>, detail: &str) -> AppliedItem {
    AppliedItem {
        kind: item.kind.clone(),
        operation: item.operation.clone(),
        scope: scope.to_string(),
        slug: item.slug.clone(),
        name: item.name.clone(),
        status: "applied".into(),
        detail: match project_id {
            Some(project_id) => format!("{detail} (project {project_id})"),
            None => detail.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::NewSession;
    use crate::models::CreateProjectInput;

    fn session(db: &Db, project_id: Option<&str>) -> Session {
        db.insert_session(&NewSession {
            title: "Learn test",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id,
        })
        .expect("session")
    }

    fn proposal(items: &[(&str, &str, Option<&str>, &str)]) -> String {
        let items = items
            .iter()
            .map(|(kind, operation, slug, content)| {
                json!({
                    "kind": kind,
                    "operation": operation,
                    "slug": slug,
                    "name": slug.map(|slug| slug.replace('-', " ")),
                    "content": content,
                    "rationale": "the user corrected this twice",
                    "validation": "the next request contains it"
                })
            })
            .collect::<Vec<_>>();
        json!({
            "version": 1,
            "summary": "learned one durable rule",
            "items": items
        })
        .to_string()
    }

    #[test]
    fn extract_finds_the_fenced_json() {
        let text =
            "review\n```learning-proposal\n{\"version\":1,\"summary\":\"s\",\"items\":[]}\n```\n";
        assert_eq!(
            extract_proposal(text).unwrap(),
            "{\"version\":1,\"summary\":\"s\",\"items\":[]}"
        );
        assert!(extract_proposal("no block").is_err());
    }

    #[test]
    fn extract_proposal_ignores_nested_code_fences_inside_content() {
        let nested =
            "# Release\n\n```bash\nnpm.cmd test\n```\n\n```html\n<button>Ship</button>\n```";
        let json = json!({
            "version": 1,
            "summary": "nested fences",
            "items": [{
                "kind": "global_skill",
                "operation": "create",
                "slug": "release-skill",
                "content": nested,
                "rationale": "the live session contained real nested blocks",
                "validation": "the next prompt lists the skill"
            }]
        })
        .to_string();
        let text = format!("Review.\n\n```learning-proposal\n{json}\n```\n");
        let extracted = extract_proposal(&text).expect("fenced proposal");
        let parsed: serde_json::Value = serde_json::from_str(extracted).expect("whole JSON");
        assert_eq!(
            parsed
                .pointer("/items/0/content")
                .and_then(|value| value.as_str()),
            Some(nested)
        );
    }

    #[test]
    fn extract_proposal_respects_a_longer_outer_fence() {
        let json = json!({"version": 1, "summary": "s", "items": []}).to_string();
        let text = format!("Review.\n\n````learning-proposal\n{json}\n````\n");
        assert_eq!(extract_proposal(&text).expect("fenced proposal"), json);
    }

    #[test]
    fn validation_requires_project_for_project_targets() {
        let db = Db::open_in_memory().expect("db");
        let session = session(&db, None);
        let error = parse_and_validate(
            &db,
            &session,
            &proposal(&[("project_rule", "append", None, "rule")]),
        )
        .expect_err("project target without project");
        assert!(error.to_string().contains("active project"));
    }

    #[test]
    fn validation_rejects_foreign_paths_and_bad_slugs() {
        let db = Db::open_in_memory().expect("db");
        let session = session(&db, None);
        let foreign = proposal(&[("global_rule", "append", None, "see ~/.pi/agent/AGENTS.md")]);
        assert!(parse_and_validate(&db, &session, &foreign).is_err());
        let bad = proposal(&[("global_skill", "create", Some("../escape"), "body")]);
        assert!(parse_and_validate(&db, &session, &bad).is_err());
    }

    #[test]
    fn applies_rules_skills_prompts_and_audits() {
        let db = Db::open_in_memory().expect("db");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "P".into(),
                description: String::new(),
                folders: vec![],
                mcp_ids: vec![],
            })
            .expect("project");
        let session = session(&db, Some(&project.id));
        let json = proposal(&[
            ("project_rule", "append", None, "Always answer in Russian."),
            (
                "project_skill",
                "create",
                Some("release-check"),
                "# Release check\nRun the gates.",
            ),
            (
                "global_prompt",
                "create",
                Some("audit"),
                "Audit the repository.",
            ),
        ]);
        let report = apply(&db, &session, &json).expect("apply");
        assert_eq!(report.applied, 3);
        assert!(db
            .project(&project.id)
            .unwrap()
            .rules_markdown
            .contains("Russian"));
        assert!(
            skills::discover(db.config_dir(), Some(&db.project(&project.id).unwrap()))
                .iter()
                .any(|skill| skill.slug == "release-check" && skill.enabled)
        );
        assert!(slash::list_prompts(db.config_dir(), None)
            .iter()
            .any(|prompt| prompt.name == "audit"));
        assert!(db
            .audit_events(10)
            .unwrap()
            .iter()
            .any(|event| event.kind == "learn_apply"));
    }

    #[test]
    fn apply_appends_multiple_rules_in_order() {
        let db = Db::open_in_memory().expect("db");
        db.set_global_rules("Existing rule.").unwrap();
        let session = session(&db, None);
        let json = proposal(&[
            ("global_rule", "append", None, "First appended rule."),
            ("global_rule", "append", None, "Second appended rule."),
        ]);
        let report = apply(&db, &session, &json).expect("apply");
        assert_eq!(report.applied, 2);
        assert_eq!(
            db.global_rules_markdown().unwrap(),
            "Existing rule.\n\nFirst appended rule.\n\nSecond appended rule."
        );
    }

    #[test]
    fn apply_rejects_create_that_would_overwrite_existing_rules() {
        let db = Db::open_in_memory().expect("db");
        db.set_global_rules("Keep me.").unwrap();
        let session = session(&db, None);
        let json = proposal(&[("global_rule", "create", None, "Replace me.")]);
        let error = apply(&db, &session, &json).expect_err("create must not overwrite");
        let message = error.to_string();
        assert!(
            message.contains("append") && message.contains("update"),
            "{message}"
        );
        assert_eq!(db.global_rules_markdown().unwrap(), "Keep me.");
    }

    #[test]
    fn global_skill_is_enabled_globally_and_in_the_current_project() {
        let db = Db::open_in_memory().expect("db");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "P".into(),
                description: String::new(),
                folders: vec![],
                mcp_ids: vec![],
            })
            .expect("project");
        let session = session(&db, Some(&project.id));
        let json = proposal(&[(
            "global_skill",
            "create",
            Some("project-visible"),
            "# Project visible\n",
        )]);
        let report = apply(&db, &session, &json).expect("apply");
        assert_eq!(report.applied, 1);

        let skill_id = "global:project-visible";
        assert!(db
            .global_enabled_skill_ids()
            .unwrap()
            .iter()
            .any(|id| id == skill_id));
        assert!(db
            .project(&project.id)
            .unwrap()
            .enabled_skill_ids
            .iter()
            .any(|id| id == skill_id));
    }

    #[test]
    fn rollback_restores_global_and_project_skill_enablement() {
        let db = Db::open_in_memory().expect("db");
        let project = db
            .insert_project(&CreateProjectInput {
                name: "P".into(),
                description: String::new(),
                folders: vec![],
                mcp_ids: vec![],
            })
            .expect("project");
        db.set_global_skill_enabled("global:keep", true)
            .expect("global keep");
        db.set_project_skill_enabled(&project.id, "global:keep", true)
            .expect("project keep");
        let session = session(&db, Some(&project.id));
        let json = proposal(&[
            ("global_skill", "create", Some("fresh-skill"), "# Fresh\n"),
            (
                "global_skill",
                "update",
                Some("missing-skill"),
                "# Missing\n",
            ),
        ]);
        assert!(apply(&db, &session, &json).is_err());
        assert_eq!(
            db.global_enabled_skill_ids().unwrap(),
            vec!["global:keep".to_string()]
        );
        assert_eq!(
            db.project(&project.id).unwrap().enabled_skill_ids,
            vec!["global:keep".to_string()]
        );
        assert!(
            !skills::discover(db.config_dir(), Some(&db.project(&project.id).unwrap()))
                .iter()
                .any(|skill| skill.slug == "fresh-skill")
        );
    }

    #[test]
    fn validation_rejects_mixed_rule_update_and_append() {
        let db = Db::open_in_memory().expect("db");
        let session = session(&db, None);
        let json = proposal(&[
            ("global_rule", "update", None, "Whole document."),
            ("global_rule", "append", None, "Extra rule."),
        ]);
        let error = parse_and_validate(&db, &session, &json).expect_err("mixed rule operations");
        assert!(error.to_string().contains("update"), "{error}");
    }

    #[test]
    fn a_failed_item_rolls_back_the_earlier_ones() {
        let db = Db::open_in_memory().expect("db");
        let session = session(&db, None);
        let json = proposal(&[
            ("global_rule", "append", None, "durable rule"),
            ("global_skill", "update", Some("missing-skill"), "body"),
        ]);
        assert!(apply(&db, &session, &json).is_err());
        assert_eq!(db.global_rules_markdown().unwrap(), "");
    }

    #[test]
    fn prompt_lists_all_skills_with_enabled_status() {
        let db = Db::open_in_memory().expect("db");
        let skill = skills::create(
            db.config_dir(),
            "global",
            None,
            "disabled-skill",
            "Disabled Skill",
            "Not enabled",
            "Body.",
        )
        .expect("skill");
        assert!(!skill.enabled, "a new global skill starts disabled");
        let session = session(&db, None);
        let prompt = build_prompt(&db, &session, None).unwrap();
        assert!(prompt.contains("disabled-skill"), "{prompt}");
        assert!(prompt.contains("enabled=false"), "{prompt}");
    }

    #[test]
    fn prompt_requires_append_or_update_for_rules() {
        let db = Db::open_in_memory().expect("db");
        let session = session(&db, None);
        let prompt = build_prompt(&db, &session, None).unwrap();
        assert!(
            prompt.contains("For global_rule and project_rule use operation: \"append\""),
            "{prompt}"
        );
        assert!(
            prompt.contains("Use operation: \"update\" only to rewrite the whole rules document"),
            "{prompt}"
        );
        assert!(
            prompt.contains("Never use operation: \"create\" for rules"),
            "{prompt}"
        );
    }

    #[test]
    fn prompt_lists_only_owned_inventory() {
        let db = Db::open_in_memory().expect("db");
        db.set_global_rules("Global rule marker").unwrap();
        let session = session(&db, None);
        let prompt = build_prompt(&db, &session, Some("be terse")).unwrap();
        assert!(prompt.contains("Global rule marker"));
        assert!(prompt.contains("Focus: be terse"));
        assert!(!prompt.contains("~/.pi/agent"));
        assert!(!prompt.contains("Global rule marker\nGlobal rule marker"));
    }
}
