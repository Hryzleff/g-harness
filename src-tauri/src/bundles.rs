//! Team configuration bundles (project rules, masking policy, DLP glossary,
//! project-scoped skills/prompts, and sanitized MCP templates).

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::db::{now_iso, Db};
use crate::error::AppError;
use crate::masking::MaskingPolicy;
use crate::models::{McpServer, McpServerInput, UpdateProjectInput};
use crate::{office_engine, skills, slash};

pub const BUNDLE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleSkill {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub instructions: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundlePrompt {
    pub slug: String,
    pub description: String,
    #[serde(default)]
    pub argument_hint: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleMcpTemplate {
    pub name: String,
    pub transport: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub env_placeholders: Map<String, Value>,
    #[serde(default)]
    pub header_placeholders: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBundle {
    pub schema_version: u32,
    pub exported_at: String,
    pub project_name: String,
    #[serde(default)]
    pub rules_markdown: String,
    #[serde(default)]
    pub masking_policy: MaskingPolicy,
    #[serde(default)]
    pub dlp_glossary: Vec<(String, String)>,
    #[serde(default)]
    pub dlp_packs: Vec<crate::dlp_packs::DlpPack>,
    #[serde(default)]
    pub skills: Vec<BundleSkill>,
    #[serde(default)]
    pub prompts: Vec<BundlePrompt>,
    #[serde(default)]
    pub mcp_templates: Vec<BundleMcpTemplate>,
}

/// Replaces every non-empty string value with a `${KEY}` placeholder so raw
/// secrets/tokens are never serialized into team-shareable bundles.
pub fn strip_secret_map(value: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    let Some(obj) = value.as_object() else {
        return out;
    };
    for (key, val) in obj {
        let placeholder = match val.as_str() {
            Some(s) if s.trim().is_empty() => Value::String(String::new()),
            Some(_) => Value::String(format!("${{{key}}}")),
            None => Value::String(format!("${{{key}}}")),
        };
        out.insert(key.clone(), placeholder);
    }
    out
}

fn mcp_to_template(server: &McpServer) -> BundleMcpTemplate {
    BundleMcpTemplate {
        name: server.name.clone(),
        transport: server.transport.clone(),
        command: server.command.clone(),
        args: server.args.clone(),
        url: if server.endpoint.trim().is_empty() {
            None
        } else {
            Some(server.endpoint.clone())
        },
        env_placeholders: strip_secret_map(&server.env),
        header_placeholders: strip_secret_map(&server.headers),
    }
}

pub fn export_project_bundle(
    db: &Db,
    config_dir: &Path,
    project_id: &str,
    output_path: &Path,
) -> Result<Value, AppError> {
    let project = db.project(project_id)?;
    let masking_policy = db.project_masking(Some(project_id))?;
    let dlp_glossary = office_engine::load_project_dlp_glossary(&project.folders);
    let dlp_packs = crate::dlp_packs::collect_bundle_packs(
        config_dir,
        &masking_policy.enabled_packs,
        &project.folders,
    );

    let enabled_ids: HashSet<&str> = project
        .enabled_skill_ids
        .iter()
        .map(String::as_str)
        .collect();
    let skills: Vec<BundleSkill> = skills::discover(config_dir, Some(&project))
        .into_iter()
        .filter(|s| s.scope == "project" && s.project_id.as_deref() == Some(project_id))
        .map(|s| BundleSkill {
            slug: s.slug,
            name: s.name,
            description: s.description,
            instructions: s.instructions,
            enabled: enabled_ids.contains(s.id.as_str()),
        })
        .collect();

    let prompts: Vec<BundlePrompt> = slash::list_prompts(config_dir, Some(&project))
        .into_iter()
        .filter(|p| p.scope == "project" && p.project_id.as_deref() == Some(project_id))
        .map(|p| BundlePrompt {
            slug: p.name,
            description: p.description,
            argument_hint: p.argument_hint,
            body: p.body,
        })
        .collect();

    let mcp_templates: Vec<BundleMcpTemplate> =
        db.mcp_servers()?.iter().map(mcp_to_template).collect();

    let skills_count = skills.len();
    let prompts_count = prompts.len();
    let mcp_count = mcp_templates.len();
    let glossary_count = dlp_glossary.len();
    let dlp_packs_count = dlp_packs.len();

    let bundle = ProjectBundle {
        schema_version: BUNDLE_SCHEMA_VERSION,
        exported_at: now_iso(),
        project_name: project.name,
        rules_markdown: project.rules_markdown,
        masking_policy,
        dlp_glossary,
        dlp_packs,
        skills,
        prompts,
        mcp_templates,
    };

    let json = serde_json::to_string_pretty(&bundle)?;
    skills::atomic_write(output_path, &json)?;
    db.log_audit(
        None,
        Some(project_id),
        "project_bundle_exported",
        &output_path.display().to_string(),
    )?;

    Ok(serde_json::json!({
        "path": output_path.display().to_string(),
        "skillsCount": skills_count,
        "promptsCount": prompts_count,
        "mcpCount": mcp_count,
        "glossaryCount": glossary_count,
        "dlpPacksCount": dlp_packs_count,
    }))
}

pub fn import_project_bundle(
    db: &Db,
    config_dir: &Path,
    project_id: &str,
    input_path: &Path,
) -> Result<Value, AppError> {
    let raw = std::fs::read_to_string(input_path)?;
    let bundle: ProjectBundle = serde_json::from_str(&raw)
        .map_err(|err| AppError::Other(format!("Invalid project bundle JSON: {err}")))?;
    if bundle.schema_version != BUNDLE_SCHEMA_VERSION {
        return Err(AppError::Other(format!(
            "Unsupported project bundle schema version: {} (expected {BUNDLE_SCHEMA_VERSION})",
            bundle.schema_version
        )));
    }

    let project = db.project(project_id)?;
    db.update_project(
        project_id,
        &UpdateProjectInput {
            name: None,
            description: None,
            rules_markdown: Some(bundle.rules_markdown),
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
        },
    )?;
    db.set_project_masking(project_id, &bundle.masking_policy)?;

    let projects = db.projects()?;
    let existing_skills = skills::discover(config_dir, Some(&project));
    let mut skills_imported = 0usize;
    for skill in &bundle.skills {
        let existing = existing_skills.iter().find(|s| {
            s.scope == "project"
                && s.project_id.as_deref() == Some(project_id)
                && s.slug == skill.slug
        });
        let saved = if let Some(found) = existing {
            skills::update(
                config_dir,
                &projects,
                &found.id,
                &skill.name,
                &skill.description,
                &skill.instructions,
            )?
        } else {
            skills::create(
                config_dir,
                "project",
                Some(project_id),
                &skill.slug,
                &skill.name,
                &skill.description,
                &skill.instructions,
            )?
        };
        db.set_project_skill_enabled(project_id, &saved.id, skill.enabled)?;
        skills_imported += 1;
    }

    let existing_prompts = slash::list_prompts(config_dir, Some(&project));
    let mut prompts_imported = 0usize;
    for prompt in &bundle.prompts {
        let existing = existing_prompts.iter().find(|p| {
            p.scope == "project"
                && p.project_id.as_deref() == Some(project_id)
                && p.name == prompt.slug
        });
        if let Some(found) = existing {
            slash::update_prompt(
                config_dir,
                &projects,
                &found.id,
                &prompt.description,
                prompt.argument_hint.as_deref(),
                &prompt.body,
            )?;
        } else {
            slash::create_prompt(
                config_dir,
                "project",
                Some(project_id),
                &prompt.slug,
                &prompt.description,
                prompt.argument_hint.as_deref(),
                &prompt.body,
            )?;
        }
        prompts_imported += 1;
    }

    let mut existing_mcp_names: HashSet<String> = db
        .mcp_servers()?
        .into_iter()
        .map(|s| s.name.trim().to_ascii_lowercase())
        .collect();
    let mut mcp_templates_added = 0usize;
    for tpl in &bundle.mcp_templates {
        let key = tpl.name.trim().to_ascii_lowercase();
        if key.is_empty() || !existing_mcp_names.insert(key) {
            continue;
        }
        let created = db.upsert_mcp_server(&McpServerInput {
            id: None,
            name: tpl.name.clone(),
            transport: tpl.transport.clone(),
            command: tpl.command.clone(),
            args: tpl.args.clone(),
            url: tpl.url.clone(),
            env: Value::Object(tpl.env_placeholders.clone()),
            headers: Value::Object(tpl.header_placeholders.clone()),
            enabled: false,
            exposure: None,
        })?;
        // Safety invariant: imported MCP templates always start disabled until configured.
        db.set_mcp_enabled(&created.id, false)?;
        mcp_templates_added += 1;
    }

    let mut glossary_written = false;
    if !bundle.dlp_glossary.is_empty() {
        if let Some(first_folder) = project.folders.first() {
            let root = Path::new(first_folder);
            if root.is_dir() {
                let target = root.join(".g-harness").join("dlp-glossary.json");
                let terms: Vec<Value> = bundle
                    .dlp_glossary
                    .iter()
                    .map(|(term, category)| serde_json::json!({ "term": term, "category": category }))
                    .collect();
                let body = serde_json::to_string_pretty(&serde_json::json!({ "terms": terms }))?;
                skills::atomic_write(&target, &body)?;
                glossary_written = true;
            }
        }
    }

    let mut dlp_packs_imported = 0usize;
    if !bundle.dlp_packs.is_empty() {
        let project_root = project
            .folders
            .first()
            .map(Path::new)
            .filter(|p| p.is_dir());
        for pack in &bundle.dlp_packs {
            if let Ok(raw_pack) = serde_json::to_string_pretty(pack) {
                if crate::dlp_packs::save_custom_pack(config_dir, project_root, &raw_pack).is_ok() {
                    dlp_packs_imported += 1;
                }
            }
        }
    }

    db.log_audit(
        None,
        Some(project_id),
        "project_bundle_imported",
        &input_path.display().to_string(),
    )?;

    Ok(serde_json::json!({
        "skillsImported": skills_imported,
        "promptsImported": prompts_imported,
        "mcpTemplatesAdded": mcp_templates_added,
        "glossaryWritten": glossary_written,
        "dlpPacksImported": dlp_packs_imported,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::CreateProjectInput;

    #[test]
    fn strip_secret_map_replaces_values_with_key_placeholders() {
        let raw = serde_json::json!({
            "API_TOKEN": "sk-live-secret-999",
            "EMPTY_KEY": "",
            "NUMERIC": 42
        });
        let stripped = strip_secret_map(&raw);
        assert_eq!(
            stripped.get("API_TOKEN"),
            Some(&Value::String("${API_TOKEN}".into()))
        );
        assert_eq!(
            stripped.get("EMPTY_KEY"),
            Some(&Value::String(String::new()))
        );
        assert_eq!(
            stripped.get("NUMERIC"),
            Some(&Value::String("${NUMERIC}".into()))
        );
        let serialized = serde_json::to_string(&stripped).unwrap();
        assert!(!serialized.contains("sk-live-secret-999"));
    }

    #[test]
    fn export_and_import_bundle_roundtrip_leaves_mcp_disabled_and_validates_version() {
        let db = Db::open_in_memory().expect("db");
        let tmp = std::env::temp_dir().join(format!("g-harness-bundle-{}", uuid::Uuid::new_v4()));
        let folder = tmp.join("workspace");
        std::fs::create_dir_all(&folder).unwrap();

        let src = db
            .insert_project(&CreateProjectInput {
                name: "Source".into(),
                description: String::new(),
                folders: vec![folder.display().to_string()],
                mcp_ids: Vec::new(),
            })
            .unwrap();
        db.update_project(
            &src.id,
            &UpdateProjectInput {
                name: None,
                description: None,
                rules_markdown: Some("# Team Rules\nAlways test.".into()),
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
            },
        )
        .unwrap();

        let skill = skills::create(
            db.config_dir(),
            "project",
            Some(&src.id),
            "code-audit",
            "Code Audit",
            "Audit checklist",
            "Check edge cases.",
        )
        .unwrap();
        db.set_project_skill_enabled(&src.id, &skill.id, true)
            .unwrap();
        slash::create_prompt(
            db.config_dir(),
            "project",
            Some(&src.id),
            "review",
            "Review PR",
            Some("branch"),
            "Review branch $1",
        )
        .unwrap();
        let mcp = db
            .upsert_mcp_server(&McpServerInput {
                id: None,
                name: "UniqueTeamMcp".into(),
                transport: "http".into(),
                command: None,
                args: vec![],
                url: Some("https://mcp.example.com".into()),
                env: serde_json::json!({"TEAM_SECRET": "top-secret-value"}),
                headers: serde_json::json!({"Authorization": "Bearer xyz"}),
                enabled: true,
                exposure: None,
            })
            .unwrap();

        let bundle_path = tmp.join("team-bundle.json");
        let summary = export_project_bundle(&db, db.config_dir(), &src.id, &bundle_path).unwrap();
        assert_eq!(summary["skillsCount"], 1);
        assert_eq!(summary["promptsCount"], 1);
        let raw_bundle = std::fs::read_to_string(&bundle_path).unwrap();
        assert!(!raw_bundle.contains("top-secret-value"));
        assert!(!raw_bundle.contains("Bearer xyz"));
        assert!(raw_bundle.contains("${TEAM_SECRET}"));
        assert!(raw_bundle.contains("${Authorization}"));

        // Remove UniqueTeamMcp so import adds it fresh as disabled.
        db.delete_mcp_server(&mcp.id).unwrap();

        let dst = db
            .insert_project(&CreateProjectInput {
                name: "Dest".into(),
                description: String::new(),
                folders: vec![folder.display().to_string()],
                mcp_ids: Vec::new(),
            })
            .unwrap();
        let imported = import_project_bundle(&db, db.config_dir(), &dst.id, &bundle_path).unwrap();
        assert_eq!(imported["skillsImported"], 1);
        assert_eq!(imported["promptsImported"], 1);
        assert_eq!(imported["mcpTemplatesAdded"], 1);

        let dst_after = db.project(&dst.id).unwrap();
        assert_eq!(dst_after.rules_markdown, "# Team Rules\nAlways test.");
        let added_mcp = db
            .mcp_servers()
            .unwrap()
            .into_iter()
            .find(|s| s.name == "UniqueTeamMcp")
            .unwrap();
        assert!(!added_mcp.enabled);

        // Unsupported schema version returns explicit error.
        let bad_path = tmp.join("bad-bundle.json");
        std::fs::write(
            &bad_path,
            r#"{"schemaVersion":99,"exportedAt":"","projectName":"x"}"#,
        )
        .unwrap();
        assert!(import_project_bundle(&db, db.config_dir(), &dst.id, &bad_path).is_err());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn project_bundle_exports_and_imports_custom_dlp_packs() {
        let db = Db::open_in_memory().expect("db");
        let tmp =
            std::env::temp_dir().join(format!("g-harness-bundle-dlp-{}", uuid::Uuid::new_v4()));
        let src_dir = tmp.join("src_proj");
        let dst_dir = tmp.join("dst_proj");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let src = db
            .insert_project(&CreateProjectInput {
                name: "Legal".into(),
                description: String::new(),
                folders: vec![src_dir.display().to_string()],
                mcp_ids: Vec::new(),
            })
            .unwrap();
        let pack_json = r#"{
            "schemaVersion": 1,
            "id": "legal-contracts",
            "name": "Legal Contracts",
            "rules": [{"id": "c1", "category": "CONTRACT", "pattern": "(DOG-\\d{4})", "captureGroup": 1}]
        }"#;
        crate::dlp_packs::save_custom_pack(db.config_dir(), Some(&src_dir), pack_json).unwrap();
        db.set_project_masking(
            &src.id,
            &MaskingPolicy {
                reversible: true,
                enabled_packs: vec!["universal-financial".into(), "legal-contracts".into()],
                ..MaskingPolicy::default()
            },
        )
        .unwrap();

        let bundle_path = tmp.join("legal.bundle.json");
        let exported = export_project_bundle(&db, db.config_dir(), &src.id, &bundle_path).unwrap();
        assert_eq!(exported["dlpPacksCount"], 1);

        let dst = db
            .insert_project(&CreateProjectInput {
                name: "Legal Copy".into(),
                description: String::new(),
                folders: vec![dst_dir.display().to_string()],
                mcp_ids: Vec::new(),
            })
            .unwrap();
        let imported = import_project_bundle(&db, db.config_dir(), &dst.id, &bundle_path).unwrap();
        assert_eq!(imported["dlpPacksImported"], 1);
        assert!(dst_dir
            .join(".g-harness")
            .join("dlp-packs")
            .join("legal-contracts.json")
            .is_file());
        let dst_policy = db.project_masking(Some(&dst.id)).unwrap();
        assert!(dst_policy
            .enabled_packs
            .contains(&"legal-contracts".to_string()));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
