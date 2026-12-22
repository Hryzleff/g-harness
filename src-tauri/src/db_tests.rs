use super::*;

fn reset_hermetic_marker(db: &Db) {
    let conn = db.conn.lock().unwrap();
    conn.execute(
        "DELETE FROM app_settings WHERE key = ?1",
        rusqlite::params![HERMETIC_MIGRATION_KEY],
    )
    .expect("reset marker");
}

fn insert_mcp_row(db: &Db, id: &str, category: &str) {
    let conn = db.conn.lock().unwrap();
    conn.execute(
        "INSERT INTO mcp_configs
         (id, name, short_name, description, transport, endpoint, category)
         VALUES (?1, ?1, ?1, ?1, 'stdio', 'node', ?2)",
        rusqlite::params![id, category],
    )
    .expect("insert mcp");
}

fn mcp_row_category(db: &Db, id: &str) -> Option<String> {
    let conn = db.conn.lock().unwrap();
    conn.query_row(
        "SELECT category FROM mcp_configs WHERE id = ?1",
        rusqlite::params![id],
        |row| row.get(0),
    )
    .optional()
    .expect("mcp row")
}

fn insert_project_row(db: &Db, id: &str, mcp_ids: &[&str], skill_ids: &[&str]) {
    let conn = db.conn.lock().unwrap();
    conn.execute(
        "INSERT INTO projects
         (id, name, folders, mcp_ids, enabled_skill_ids, rules_markdown,
          rules_token_budget, customizations_token_budget, sort_order, created_at, updated_at)
         VALUES (?1, ?1, '[]', ?2, ?3, '', 20000, 20000, 0, ?4, ?4)",
        rusqlite::params![
            id,
            serde_json::to_string(mcp_ids).unwrap(),
            serde_json::to_string(skill_ids).unwrap(),
            now_iso()
        ],
    )
    .expect("insert project");
}

fn set_project_skill_ids(db: &Db, project_id: &str, ids: &[String]) {
    let conn = db.conn.lock().unwrap();
    conn.execute(
        "UPDATE projects SET enabled_skill_ids = ?2, updated_at = ?3 WHERE id = ?1",
        rusqlite::params![project_id, serde_json::to_string(ids).unwrap(), now_iso()],
    )
    .expect("set skill ids");
}

fn insert_session_with_mcp(db: &Db, mcp_ids: &[&str]) -> String {
    let owned: Vec<String> = mcp_ids.iter().map(|id| id.to_string()).collect();
    db.insert_session(&NewSession {
        title: "legacy",
        connection_id: "conn",
        model_id: "model",
        thinking_level: "medium",
        execution_mode: "smart",
        mcp_ids: &owned,
        project_id: None,
    })
    .expect("insert session")
    .id
}

fn table_column_count(db: &Db, table: &str) -> usize {
    let conn = db.conn.lock().unwrap();
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .expect("table info");
    stmt.query_map([], |_| Ok(()))
        .expect("table columns")
        .count()
}

fn write_skill(dir: &Path) {
    std::fs::create_dir_all(dir).expect("skill dir");
    std::fs::write(dir.join("SKILL.md"), "---\nname: fixture\n---\n\nbody\n").expect("skill file");
}

#[test]
fn hermetic_migration_removes_external_mcp_and_skill_ids_once() {
    let db = Db::open_in_memory().expect("db");
    let config = db.config_dir().to_path_buf();

    insert_project_row(&db, "p1", &["legacy-1", "mcp-keep"], &[]);
    insert_mcp_row(&db, "legacy-1", "external");
    insert_mcp_row(&db, "mcp-keep", "external");
    let session_id = insert_session_with_mcp(&db, &["legacy-1", "mcp-keep", "missing"]);
    let legacy_only_session = insert_session_with_mcp(&db, &["legacy-1", "ghost"]);

    write_skill(&config.join("skills/keep"));
    write_skill(&config.join("projects/p1/skills/project-keep"));
    let repo_keep = config.join("repo/.g-harness/skills/repo-keep");
    write_skill(&repo_keep);
    let legacy_repo = config.join("repo/.g-harness/skills/legacy-mapped");
    write_skill(&legacy_repo);
    let foreign = config.join("foreign/.pi/agent/skills/home");
    write_skill(&foreign);

    let repo_keep_id = crate::skills::skill_id("repo", None, &repo_keep);
    let mapped_id = crate::skills::skill_id("repo", None, &legacy_repo);
    let skill_ids = vec![
        "global:keep".to_string(),
        "global:missing".to_string(),
        "project:p1:project-keep".to_string(),
        "project:p1:missing".to_string(),
        repo_keep_id.clone(),
        format!(
            "repo:{}",
            config
                .join("absent")
                .display()
                .to_string()
                .replace('\\', "/")
        ),
        format!("skill-file:{}", legacy_repo.join("SKILL.md").display()),
        format!("skill-file:{}", foreign.join("SKILL.md").display()),
        "skill-123".to_string(),
    ];
    set_project_skill_ids(&db, "p1", &skill_ids);

    // A legacy database still has the dead table, so the migration must drop it.
    db.conn
        .lock()
        .unwrap()
        .execute_batch("CREATE TABLE skills (id TEXT PRIMARY KEY)")
        .expect("legacy skills table");
    reset_hermetic_marker(&db);

    db.run_hermetic_isolation_v1().expect("migrate");

    assert_eq!(mcp_row_category(&db, "legacy-1"), None);
    assert_eq!(
        mcp_row_category(&db, "mcp-keep").as_deref(),
        Some("managed")
    );
    assert!(db.mcp_server("legacy-1").is_err());
    assert_eq!(
        db.mcp_server("mcp-keep").unwrap().category.as_deref(),
        Some("managed")
    );
    assert_eq!(db.project("p1").unwrap().mcp_ids, vec!["mcp-keep"]);
    assert_eq!(
        db.get_session(&session_id).unwrap().mcp_ids,
        vec!["mcp-keep"]
    );
    assert!(db
        .get_session(&legacy_only_session)
        .unwrap()
        .mcp_ids
        .is_empty());
    assert_eq!(
        db.project("p1").unwrap().enabled_skill_ids,
        vec![
            "global:keep".to_string(),
            "project:p1:project-keep".to_string(),
            repo_keep_id,
            mapped_id,
        ]
    );
    assert_eq!(
        db.get_setting("global_enabled_skill_ids")
            .unwrap()
            .as_deref(),
        Some("[]")
    );
    assert_eq!(
        db.get_setting(HERMETIC_MIGRATION_KEY).unwrap().as_deref(),
        Some("1")
    );
    assert_eq!(table_column_count(&db, "skills"), 0);

    // The guard makes a second run a no-op.
    db.run_hermetic_isolation_v1().expect("idempotent");
    assert_eq!(db.project("p1").unwrap().enabled_skill_ids.len(), 4);
    assert_eq!(db.project("p1").unwrap().mcp_ids, vec!["mcp-keep"]);
}

#[test]
fn hermetic_migration_runs_for_disk_databases() {
    let dir = std::env::temp_dir().join(format!("gh-db-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("g-harness.db");
    {
        let db = Db::open(&path).expect("open");
        reset_hermetic_marker(&db);
        insert_mcp_row(&db, "legacy-disk", "external");
    }

    let db = Db::open(&path).expect("reopen");
    assert_eq!(mcp_row_category(&db, "legacy-disk"), None);
    assert!(db.mcp_server("legacy-disk").is_err());
    assert_eq!(
        db.get_setting(HERMETIC_MIGRATION_KEY).unwrap().as_deref(),
        Some("1")
    );
    drop(db);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_finished_turn_keeps_its_timeline_and_its_checklist() {
    // The chronology has to survive a reload and a chat switch: it is read
    // back from the same row the answer lives on, not kept in memory.
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "Timeline",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");
    let assistant = db
        .insert_message(&session.id, "assistant", "", None, &[], "streaming")
        .expect("assistant");
    let steps = vec![
        PlanStep {
            title: "Read the contract".into(),
            status: "done".into(),
        },
        PlanStep {
            title: "Fix the bridge".into(),
            status: "in_progress".into(),
        },
    ];
    let timeline = vec![
        TimelineSegment::note("I will inspect the file first.".into(), 1),
        TimelineSegment::thought("header is valid".into(), 1, Some(1_200)),
        TimelineSegment::note("Now the tests.".into(), 2),
    ];

    db.set_message_steps(&assistant.id, &steps).expect("steps");
    db.update_message(
        &assistant.id,
        MessageWrite {
            content: "The file is valid.",
            thinking: Some("checked the header"),
            status: "done",
            timeline: &timeline,
        },
    )
    .expect("settle");

    let read = db
        .messages(&session.id)
        .expect("messages")
        .into_iter()
        .rfind(|message| message.role == "assistant")
        .expect("assistant row");
    assert_eq!(read.content, "The file is valid.");
    assert_eq!(read.timeline, timeline);
    assert_eq!(read.steps, steps);
}

#[test]
fn applied_proposals_persist_reports_and_reject_duplicate_message_ids() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "Applied",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");
    let other = db
        .insert_session(&NewSession {
            title: "Other",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("other session");
    let message = db
        .insert_message(&session.id, "assistant", "proposal", None, &[], "done")
        .expect("message");

    assert!(db
        .message_belongs_to_session(&message.id, &session.id)
        .expect("ownership"));
    assert!(!db
        .message_belongs_to_session(&message.id, &other.id)
        .expect("foreign ownership"));
    assert!(db.applied_proposals().expect("empty").is_empty());

    let report = r#"{"summary":"ok","applied":1,"items":[]}"#;
    db.record_applied_proposal(&message.id, &session.id, report)
        .expect("record");
    let stored = db
        .applied_proposals_for_session(&session.id)
        .expect("session reports");
    assert_eq!(stored[&message.id].summary, "ok");
    assert_eq!(stored[&message.id].applied, 1);
    assert_eq!(db.applied_proposals().expect("all reports").len(), 1);

    let duplicate = db
        .record_applied_proposal(&message.id, &session.id, report)
        .expect_err("duplicate");
    assert_eq!(
        duplicate.to_string(),
        "This learning proposal was already applied"
    );
}

#[test]
fn project_skill_enablement_writes_only_the_json_array() {
    let db = Db::open_in_memory().expect("db");
    insert_project_row(&db, "p1", &[], &[]);
    let id = "repo:C:/not-validated-here";

    db.set_project_skill_enabled("p1", id, true)
        .expect("enable");
    db.set_project_skill_enabled("p1", id, true)
        .expect("deduplicate");
    assert_eq!(
        db.project("p1").unwrap().enabled_skill_ids,
        vec![id.to_string()]
    );

    db.set_project_skill_enabled("p1", id, false)
        .expect("disable");
    assert!(db.project("p1").unwrap().enabled_skill_ids.is_empty());
    assert!(db.set_project_skill_enabled("missing", id, true).is_err());
}

#[test]
fn global_skill_enablement_starts_empty_and_persists_a_json_array() {
    let db = Db::open_in_memory().expect("db");
    assert!(db.global_enabled_skill_ids().expect("empty").is_empty());

    db.set_global_skill_enabled("global:a", true)
        .expect("enable");
    db.set_global_skill_enabled("global:a", true)
        .expect("deduplicate");
    assert_eq!(db.global_enabled_skill_ids().unwrap(), vec!["global:a"]);
    assert_eq!(
        db.get_setting(GLOBAL_ENABLED_SKILL_IDS_KEY)
            .unwrap()
            .as_deref(),
        Some("[\"global:a\"]")
    );

    db.set_global_skill_enabled("global:a", false)
        .expect("disable");
    assert!(db.global_enabled_skill_ids().unwrap().is_empty());
    assert_eq!(
        db.get_setting(GLOBAL_ENABLED_SKILL_IDS_KEY)
            .unwrap()
            .as_deref(),
        Some("[]")
    );

    // Hand-edited corruption is an error, not a silent empty list.
    db.set_setting(GLOBAL_ENABLED_SKILL_IDS_KEY, "not json")
        .expect("raw");
    assert!(db.global_enabled_skill_ids().is_err());
}

#[test]
fn managed_mcp_catalog_starts_empty_and_accepts_ui_servers() {
    let db = Db::open_in_memory().expect("db");
    assert!(db.mcp_servers().expect("servers").is_empty());
    let server = db
        .upsert_mcp_server(&McpServerInput {
            id: None,
            name: "Local tool".into(),
            transport: "stdio".into(),
            command: Some("node".into()),
            args: vec!["server.js".into()],
            url: None,
            env: serde_json::json!({ "TOKEN": "secret" }),
            headers: serde_json::json!({}),
            enabled: true,
            exposure: Some("codemode".into()),
        })
        .expect("server");
    assert_eq!(server.name, "Local tool");
    assert_eq!(server.exposure, "codemode");
    assert_eq!(server.category.as_deref(), Some("managed"));
    assert_eq!(server.command.as_deref(), Some("node"));
    assert_eq!(server.args, vec!["server.js".to_string()]);
    assert_eq!(db.mcp_servers().expect("servers").len(), 1);
    db.delete_mcp_server(&server.id).expect("delete");
    assert!(db.mcp_servers().expect("servers").is_empty());
    assert!(db.projects().expect("projects").is_empty());
    assert!(db.templates().expect("templates").is_empty());
    assert!(db.list_sessions(None, None).expect("sessions").is_empty());
}

#[test]
fn mcp_exposure_defaults_to_direct_and_rejects_unknown_values() {
    let db = Db::open_in_memory().expect("db");
    let direct = db
        .upsert_mcp_server(&McpServerInput {
            id: None,
            name: "Direct".into(),
            transport: "stdio".into(),
            command: Some("node".into()),
            args: Vec::new(),
            url: None,
            env: serde_json::json!({}),
            headers: serde_json::json!({}),
            enabled: true,
            exposure: None,
        })
        .expect("default exposure");
    assert_eq!(direct.exposure, "direct");

    let error = db
        .upsert_mcp_server(&McpServerInput {
            id: None,
            name: "Bad".into(),
            transport: "stdio".into(),
            command: Some("node".into()),
            args: Vec::new(),
            url: None,
            env: serde_json::json!({}),
            headers: serde_json::json!({}),
            enabled: true,
            exposure: Some("deferred".into()),
        })
        .expect_err("unknown exposure");
    assert!(error.to_string().contains("codemode"), "{error}");
}

#[test]
fn managed_mcp_reads_hide_external_rows_and_upsert_claims_them() {
    let db = Db::open_in_memory().expect("db");
    insert_mcp_row(&db, "legacy-claim", "external");

    assert!(db.mcp_servers().expect("servers").is_empty());
    assert!(db.mcp_server("legacy-claim").is_err());

    let claimed = db
        .upsert_mcp_server(&McpServerInput {
            id: Some("legacy-claim".into()),
            name: "Claimed".into(),
            transport: "stdio".into(),
            command: Some("node".into()),
            args: Vec::new(),
            url: None,
            env: serde_json::json!({}),
            headers: serde_json::json!({}),
            enabled: true,
            exposure: None,
        })
        .expect("claim");
    assert_eq!(claimed.exposure, "direct");
    assert_eq!(claimed.category.as_deref(), Some("managed"));
    assert_eq!(db.mcp_servers().expect("servers").len(), 1);
    assert_eq!(
        db.mcp_server("legacy-claim")
            .expect("claimed")
            .category
            .as_deref(),
        Some("managed")
    );
}

#[test]
fn upsert_mcp_servers_persists_imported_fields() {
    let db = Db::open_in_memory().expect("db");
    let server = McpServer {
        id: "mcp-imported".into(),
        name: "Imported".into(),
        short_name: "imported".into(),
        description: "Imported server".into(),
        transport: "http".into(),
        endpoint: "https://example.test/mcp".into(),
        exposure: "codemode".into(),
        tools: vec!["lookup".into()],
        command: None,
        args: Vec::new(),
        headers: serde_json::json!({"Authorization": "Bearer token"}),
        env: serde_json::json!({}),
        enabled: true,
        requires_key: true,
        status: "unknown".into(),
        status_detail: None,
        latency_ms: None,
        last_checked_at: None,
        badge: Some("imported".into()),
        category: Some("managed".into()),
    };

    let saved = db
        .upsert_mcp_servers(std::slice::from_ref(&server))
        .expect("saved");
    assert_eq!(saved.len(), 1);
    let stored = db.mcp_server("mcp-imported").expect("stored");
    assert_eq!(stored.name, "Imported");
    assert_eq!(stored.short_name, "imported");
    assert_eq!(stored.description, "Imported server");
    assert_eq!(stored.transport, "http");
    assert_eq!(stored.endpoint, "https://example.test/mcp");
    assert_eq!(stored.exposure, "codemode");
    assert_eq!(stored.tools, vec!["lookup".to_string()]);
    assert_eq!(stored.headers["Authorization"], "Bearer token");
    assert!(stored.requires_key);
    assert!(stored.enabled);
    assert_eq!(stored.category.as_deref(), Some("managed"));

    // The same id replaces rather than duplicates, and stays managed even
    // when the caller passes a foreign category.
    let mut replacement = server.clone();
    replacement.name = "Replaced".into();
    replacement.category = Some("external".into());
    db.upsert_mcp_servers(&[replacement]).expect("replace");
    assert_eq!(db.mcp_servers().expect("servers").len(), 1);
    let stored = db.mcp_server("mcp-imported").expect("replaced");
    assert_eq!(stored.name, "Replaced");
    assert_eq!(stored.category.as_deref(), Some("managed"));
    assert!(db.projects().expect("projects").is_empty());
    assert!(db.list_sessions(None, None).expect("sessions").is_empty());
}

#[test]
fn model_connections_start_empty_and_mask_keys() {
    let db = Db::open_in_memory().expect("db");
    assert!(db.model_connections().expect("connections").is_empty());

    let saved = db
        .upsert_model_connection(&ModelConnectionInput {
            id: None,
            name: "Custom API".into(),
            provider: "custom".into(),
            protocol: "openai-completions".into(),
            base_url: "https://example.test/v1".into(),
            api_key: Some("sk-secret-1234".into()),
            models: vec!["custom-model".into()],
            default_model_id: Some("custom-model".into()),
            context_window: Some(1_000_000),
        })
        .expect("connection");
    assert_eq!(saved.context_window, Some(1_000_000));
    assert_eq!(saved.api_key, "sk-…1234");
    assert!(saved.api_key_set);
    assert_eq!(saved.models, vec!["custom-model".to_string()]);
    assert_eq!(db.raw_api_key(&saved.id).expect("raw"), "sk-secret-1234");

    let updated = db
        .upsert_model_connection(&ModelConnectionInput {
            id: Some(saved.id.clone()),
            name: "Custom API".into(),
            provider: "custom".into(),
            protocol: "openai-completions".into(),
            base_url: "https://example.test/v1".into(),
            api_key: None,
            models: vec!["custom-model".into(), "custom-model-2".into()],
            default_model_id: Some("custom-model-2".into()),
            context_window: None,
        })
        .expect("update");
    assert_eq!(updated.default_model_id.as_deref(), Some("custom-model-2"));
    assert_eq!(updated.models.len(), 2);
    assert_eq!(db.raw_api_key(&saved.id).expect("raw"), "sk-secret-1234");

    db.delete_model_connection(&saved.id).expect("delete");
    assert!(db.model_connection(&saved.id).is_err());
}

#[test]
fn native_connections_save_without_a_url_or_models_yet() {
    let db = Db::open_in_memory().expect("db");
    let saved = db
        .upsert_model_connection(&ModelConnectionInput {
            id: None,
            name: "DeepSeek".into(),
            provider: "deepseek".into(),
            protocol: "pi-native".into(),
            base_url: String::new(),
            api_key: Some("sk-test".into()),
            models: Vec::new(),
            default_model_id: None,
            context_window: None,
        })
        .expect("native connection");
    assert_eq!(saved.protocol, "pi-native");
    assert!(saved.base_url.is_empty());
    assert!(saved.models.is_empty());
    assert_eq!(saved.default_model_id, None);

    let cloud = db
        .upsert_model_connection(&ModelConnectionInput {
            id: None,
            name: "Ollama Cloud".into(),
            provider: "ollama-cloud".into(),
            protocol: "openai-completions".into(),
            base_url: "https://ignored.example".into(),
            api_key: Some("key".into()),
            models: vec!["deepseek-v41".into()],
            default_model_id: None,
            context_window: None,
        })
        .expect("cloud connection");
    assert_eq!(cloud.base_url, "https://ollama.com/v1");

    let error = db
        .upsert_model_connection(&ModelConnectionInput {
            id: None,
            name: "Bad".into(),
            provider: "custom".into(),
            protocol: "openai-completions".into(),
            base_url: "not-a-url".into(),
            api_key: None,
            models: vec!["m".into()],
            default_model_id: None,
            context_window: None,
        })
        .expect_err("custom URL is required");
    assert!(error.to_string().contains("Base URL"));

    let error = db
        .upsert_model_connection(&ModelConnectionInput {
            id: None,
            name: "Bad mode".into(),
            provider: "openai-codex".into(),
            protocol: "pi-native".into(),
            base_url: String::new(),
            api_key: Some("key".into()),
            models: Vec::new(),
            default_model_id: None,
            context_window: None,
        })
        .expect_err("protocol must match the provider");
    assert!(error.to_string().contains("Unknown provider"));
}

#[test]
fn model_metadata_round_trips_and_prunes_removed_models() {
    let db = Db::open_in_memory().expect("db");
    let saved = db
        .upsert_model_connection(&ModelConnectionInput {
            id: None,
            name: "Local".into(),
            provider: "ollama".into(),
            protocol: "openai-completions".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            api_key: None,
            models: vec!["model-a".into(), "model-b".into()],
            default_model_id: Some("model-a".into()),
            context_window: None,
        })
        .expect("connection");
    db.save_model_metadata(
        &saved.id,
        "model-a",
        &ModelMetadata {
            context_window: Some(1_048_576),
            max_tokens: Some(65_536),
            reasoning: Some(true),
            vision: Some(true),
            source: Some("ollama-api-show".into()),
            fetched_at: Some("2026-12-10T00:00:00Z".into()),
        },
    )
    .expect("metadata a");
    db.save_model_metadata(
        &saved.id,
        "model-b",
        &ModelMetadata {
            context_window: None,
            ..ModelMetadata::default()
        },
    )
    .expect("metadata b");

    let reloaded = db.model_connection(&saved.id).expect("reloaded");
    let metadata = reloaded.model_metadata.get("model-a").expect("model-a");
    assert_eq!(metadata.context_window, Some(1_048_576));
    assert_eq!(metadata.max_tokens, Some(65_536));
    assert_eq!(metadata.reasoning, Some(true));
    assert_eq!(metadata.vision, Some(true));
    assert_eq!(metadata.source.as_deref(), Some("ollama-api-show"));
    assert!(reloaded.model_metadata.contains_key("model-b"));

    db.upsert_model_connection(&ModelConnectionInput {
        id: Some(saved.id.clone()),
        name: "Local".into(),
        provider: "ollama".into(),
        protocol: "openai-completions".into(),
        base_url: "http://127.0.0.1:11434/v1".into(),
        api_key: None,
        models: vec!["model-a".into()],
        default_model_id: Some("model-a".into()),
        context_window: None,
    })
    .expect("prune");
    let pruned = db.model_connection(&saved.id).expect("pruned");
    assert!(pruned.model_metadata.contains_key("model-a"));
    assert!(!pruned.model_metadata.contains_key("model-b"));
}

#[test]
fn usage_totals_accumulate_and_keep_the_latest_context() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "Usage",
            connection_id: "conn",
            model_id: "model",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");

    db.update_usage_context(&session.id, None, 16384, 900, 120, 300)
        .expect("context");
    for context in [4000, 5200] {
        db.record_usage(
            &session.id,
            &UsageDelta {
                input_tokens: 1000,
                output_tokens: 200,
                cache_read_tokens: 400,
                cache_write_tokens: 50,
                total_tokens: context,
                total_cost: Some(0.01),
                context_tokens: context,
            },
        )
        .expect("usage");
    }
    db.set_usage_context_window(&session.id, 1_000_000)
        .expect("window");

    let usage = db.session_usage(&session.id).expect("stored usage");
    assert_eq!(usage.input_tokens, 2000);
    assert_eq!(usage.output_tokens, 400);
    assert_eq!(usage.cache_read_tokens, 800);
    assert_eq!(usage.cache_write_tokens, 100);
    assert_eq!(usage.total_tokens, 9200);
    assert_eq!(usage.total_cost, Some(0.02));
    assert_eq!(usage.last_context_tokens, Some(5200));
    assert_eq!(usage.context_window, Some(1_000_000));
    assert_eq!(usage.compaction_reserve_tokens, 16384);
    assert_eq!(usage.system_prompt_tokens, 900);
    assert_eq!(usage.skills_tokens, 120);
    assert_eq!(usage.tools_tokens, 300);
}

#[test]
fn stale_runs_are_interrupted_on_open() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "Stale",
            connection_id: "local-ollama",
            model_id: "qwen2.5-coder:7b",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");
    let message = db
        .insert_message(&session.id, "assistant", "partial", None, &[], "streaming")
        .expect("message");
    let call = ToolCall {
        id: "stale-tool".into(),
        server_id: "external".into(),
        server_name: "External".into(),
        tool_name: "query".into(),
        args: serde_json::json!({}),
        result: None,
        status: "running".into(),
        duration_ms: None,
        created_at: now_iso(),
    };
    db.insert_tool_call(&message.id, &session.id, &call)
        .expect("tool");
    db.init().expect("reopen");
    let messages = db.messages(&session.id).expect("messages");
    assert_eq!(messages[0].status, "interrupted");
    assert_eq!(messages[0].tool_calls[0].status, "error");
}

#[test]
fn session_lifecycle_is_persisted() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "Test chat",
            connection_id: "local-ollama",
            model_id: "qwen2.5-coder:7b",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &["external-test".into()],
            project_id: None,
        })
        .expect("session");
    assert_eq!(session.title, "Test chat");
    assert_eq!(session.message_count, 0);

    db.insert_message(&session.id, "user", "Hello", None, &[], "done")
        .expect("message");
    assert_eq!(db.messages(&session.id).expect("messages").len(), 1);

    db.set_pinned(&session.id, true).expect("pin");
    assert!(db.get_session(&session.id).expect("session").pinned);

    db.set_session_mcp(&session.id, &["external-test".into()])
        .expect("mcp");
    assert_eq!(
        db.get_session(&session.id).expect("session").mcp_ids,
        vec!["external-test".to_string()]
    );

    db.set_session_goal(&session.id, Some("Check weekly gaps"))
        .expect("goal");
    assert_eq!(
        db.get_session(&session.id)
            .expect("session")
            .goal
            .as_deref(),
        Some("Check weekly gaps")
    );
    db.set_session_goal(&session.id, None).expect("clear goal");
    assert!(db.get_session(&session.id).expect("session").goal.is_none());

    db.delete_session(&session.id).expect("delete");
    assert!(db.get_session(&session.id).is_err());
}

#[test]
fn rename_session_trims_and_rejects_an_empty_title() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "Auto title",
            connection_id: "local-ollama",
            model_id: "qwen2.5-coder:7b",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");

    db.set_session_title(&session.id, "  Weekly gaps  ")
        .expect("rename");
    assert_eq!(
        db.get_session(&session.id).expect("session").title,
        "Weekly gaps"
    );

    // An empty name must not blank a persisted chat or pretend to succeed.
    assert!(db.set_session_title(&session.id, "   ").is_err());
    assert_eq!(
        db.get_session(&session.id).expect("session").title,
        "Weekly gaps"
    );

    // A stale row id is an error, not a silent no-op.
    assert!(db.set_session_title("missing", "Name").is_err());
}

#[test]
fn side_questions_stay_out_of_message_history() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "Chat",
            connection_id: "local-ollama",
            model_id: "qwen2.5-coder:7b",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");
    let side = db
        .insert_side_question(
            &session.id,
            "What about the plan?",
            "Short answer",
            "local-ollama",
        )
        .expect("side");
    assert_eq!(side.session_id, session.id);
    assert_eq!(db.side_questions(&session.id).expect("side list").len(), 1);
    assert_eq!(db.messages(&session.id).expect("messages").len(), 0);
}

#[test]
fn stores_pi_session_path_and_leaf() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "t",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");
    assert_eq!(db.message_count(&session.id).expect("count"), 0);
    let other = db
        .insert_session(&NewSession {
            title: "other",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("other session");
    db.insert_message(&session.id, "user", "hi", None, &[], "done")
        .expect("message");
    assert_eq!(db.message_count(&session.id).expect("count"), 1);
    assert_eq!(db.message_count(&other.id).expect("count"), 0);
    assert_eq!(db.pi_leaf_id(&session.id).expect("leaf"), None);
    db.set_pi_session(&session.id, Some("C:/rt/s.jsonl"))
        .expect("path");
    db.set_pi_leaf(&session.id, Some("a0b1c2d3")).expect("leaf");
    assert_eq!(
        db.pi_session_path(&session.id).expect("path").as_deref(),
        Some("C:/rt/s.jsonl")
    );
    assert_eq!(
        db.pi_leaf_id(&session.id).expect("leaf").as_deref(),
        Some("a0b1c2d3")
    );
    db.set_pi_leaf(&session.id, None).expect("clear");
    assert_eq!(db.pi_leaf_id(&session.id).expect("leaf"), None);
    db.set_pi_session(&session.id, None).expect("clear path");
    assert_eq!(db.pi_session_path(&session.id).expect("path"), None);
}

#[test]
fn stores_first_kept_entry_id_and_defaults_it_for_old_rows() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "t",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");
    assert_eq!(db.first_kept_entry_id(&session.id).expect("defaults"), None);
    db.set_first_kept_entry_id(&session.id, "entry-7")
        .expect("entry");
    assert_eq!(
        db.first_kept_entry_id(&session.id).expect("entry"),
        Some("entry-7".to_string())
    );
}

#[test]
fn warm_spare_setting_is_off_by_default_and_opt_in() {
    let db = Db::open_in_memory().expect("db");
    assert!(!db.pi_warm_spare_enabled().expect("default is off"));
    db.set_setting(crate::pi_pool::WARM_SPARE_SETTING, "0")
        .expect("set 0");
    assert!(!db.pi_warm_spare_enabled().expect("0 keeps it off"));
    db.set_setting(crate::pi_pool::WARM_SPARE_SETTING, "true")
        .expect("set true");
    assert!(db.pi_warm_spare_enabled().expect("true turns it on"));
}

#[test]
fn only_a_finished_assistant_turn_counts_as_settled() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "t",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");
    assert!(!db.has_settled_turn(&session.id).expect("empty chat"));

    // A user row alone is not a turn.
    db.insert_message(&session.id, "user", "hi", None, &[], "done")
        .expect("user");
    assert!(!db.has_settled_turn(&session.id).expect("user only"));

    // The streaming placeholder of the first turn is not settled either:
    // pi may never have written anything to its session file.
    let assistant = db
        .insert_message(&session.id, "assistant", "", None, &[], "streaming")
        .expect("assistant");
    assert!(!db.has_settled_turn(&session.id).expect("streaming"));

    // A failed or stopped turn produced no replayable context.
    db.update_message(
        &assistant.id,
        MessageWrite {
            content: "boom",
            thinking: None,
            status: "error",
            timeline: &[],
        },
    )
    .expect("error row");
    assert!(!db.has_settled_turn(&session.id).expect("error"));

    db.update_message(
        &assistant.id,
        MessageWrite {
            content: "answer",
            thinking: None,
            status: "done",
            timeline: &[],
        },
    )
    .expect("done row");
    assert!(db.has_settled_turn(&session.id).expect("done"));

    // Another chat is judged on its own history.
    let other = db
        .insert_session(&NewSession {
            title: "other",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("other");
    assert!(!db.has_settled_turn(&other.id).expect("other chat"));
    assert_eq!(db.message_count(&session.id).expect("count"), 2);
}

#[test]
fn masking_policy_round_trips_per_project() {
    let db = Db::open_in_memory().expect("db");
    assert_eq!(
        db.project_masking(None).expect("global default"),
        MaskingPolicy::default()
    );

    let masked = db
        .insert_project(&CreateProjectInput {
            name: "Masked".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project");
    let other = db
        .insert_project(&CreateProjectInput {
            name: "Other".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("other project");
    assert_eq!(
        db.project_masking(Some(&masked.id)).expect("fresh project"),
        MaskingPolicy::default()
    );

    let policy = MaskingPolicy {
        secrets: false,
        email: true,
        phone: false,
        personal_id: true,
        reversible: true,
        smart_entities: false,
        enabled_packs: vec!["universal-financial".into(), "ru-152fz".into()],
    };
    db.set_project_masking(&masked.id, &policy)
        .expect("save project policy");
    assert_eq!(
        db.project_masking(Some(&masked.id)).expect("read project"),
        policy
    );
    assert_eq!(
        db.project_masking(Some(&other.id)).expect("other project"),
        MaskingPolicy::default(),
        "a project policy must not leak into another project"
    );
    assert_eq!(
        db.project_masking(None).expect("global untouched"),
        MaskingPolicy::default(),
        "a project policy must not leak into the global setting"
    );

    db.set_setting(
        MASKING_SETTING,
        &serde_json::to_string(&policy).expect("policy json"),
    )
    .expect("save global");
    assert_eq!(db.project_masking(None).expect("global read"), policy);
    assert_eq!(
        db.project_masking(Some(&other.id))
            .expect("unoverridden project inherits global"),
        policy
    );
    // A partial document fills the missing categories from the defaults.
    db.set_setting(MASKING_SETTING, r#"{"personalId":true}"#)
        .expect("partial global");
    let partial = db.project_masking(None).expect("partial read");
    assert!(partial.personal_id);
    assert_eq!(
        partial.enabled_packs,
        vec!["universal-financial".to_string()]
    );
}

#[test]
fn upsert_vault_entries_updates_canonical_original_for_existing_token() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "Vault upgrade test",
            project_id: None,
            connection_id: "c1",
            model_id: "m1",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
        })
        .expect("session");
    let initial = vec![crate::models::VaultEntry {
        session_id: session.id.clone(),
        token: "{{PERSON_1}}".into(),
        original: "Белоусов А.Г.".into(),
        category: "PERSON".into(),
        source: "ner".into(),
        created_at: now_iso(),
    }];
    db.insert_vault_entries(&initial).expect("insert initial");
    let upgraded = vec![crate::models::VaultEntry {
        session_id: session.id.clone(),
        token: "{{PERSON_1}}".into(),
        original: "Белоусов Аркадий Геннадьевич".into(),
        category: "PERSON".into(),
        source: "ner".into(),
        created_at: now_iso(),
    }];
    db.upsert_vault_entries(&upgraded).expect("upsert upgraded");
    let loaded = db.list_session_vault(&session.id).expect("list");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].token, "{{PERSON_1}}");
    assert_eq!(loaded[0].original, "Белоусов Аркадий Геннадьевич");
}

#[test]
fn vault_ttl_defaults_to_7_and_rejects_out_of_range() {
    let db = Db::open_in_memory().expect("db");
    assert_eq!(db.get_vault_ttl_days().expect("default ttl"), 7);
    assert_eq!(db.set_vault_ttl_days(0).expect("disable ttl"), 0);
    assert_eq!(db.get_vault_ttl_days().expect("read 0"), 0);
    assert_eq!(db.set_vault_ttl_days(30).expect("set 30"), 30);
    assert_eq!(db.get_vault_ttl_days().expect("read 30"), 30);
    assert!(db.set_vault_ttl_days(366).is_err());
}

#[test]
fn purge_expired_vault_entries_keeps_active_sessions_purges_idle_and_audits_without_pii() {
    let db = Db::open_in_memory().expect("db");
    let now = chrono::Utc::now();
    let active_updated =
        (now - chrono::Duration::days(1)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let old_created =
        (now - chrono::Duration::days(15)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let idle_updated =
        (now - chrono::Duration::days(10)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);

    let active_session = db
        .insert_session(&NewSession {
            title: "Active chat",
            project_id: None,
            connection_id: "c1",
            model_id: "m1",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
        })
        .expect("active");
    let idle_session = db
        .insert_session(&NewSession {
            title: "Idle chat",
            project_id: None,
            connection_id: "c1",
            model_id: "m1",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
        })
        .expect("idle");

    db.insert_vault_entries(&[
        crate::models::VaultEntry {
            session_id: active_session.id.clone(),
            token: "{{ORG_1}}".into(),
            original: "Секретная ООО".into(),
            category: "ORG".into(),
            source: "ner".into(),
            created_at: old_created.clone(),
        },
        crate::models::VaultEntry {
            session_id: idle_session.id.clone(),
            token: "{{PERSON_1}}".into(),
            original: "Иван Петров".into(),
            category: "PERSON".into(),
            source: "ner".into(),
            created_at: idle_updated.clone(),
        },
    ])
    .expect("seed vault");

    // Backdate sessions.updated_at directly to simulate real elapsed age.
    {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET updated_at = ?2 WHERE id = ?1",
            params![active_session.id, active_updated],
        )
        .expect("update active ts");
        conn.execute(
            "UPDATE sessions SET updated_at = ?2 WHERE id = ?1",
            params![idle_session.id, idle_updated],
        )
        .expect("update idle ts");
    }

    let purged = db.purge_expired_vault_entries(now).expect("purge");
    assert_eq!(purged, 1);
    assert_eq!(
        db.list_session_vault(&active_session.id)
            .expect("active")
            .len(),
        1
    );
    assert!(db
        .list_session_vault(&idle_session.id)
        .expect("idle")
        .is_empty());

    let events: Vec<_> = db
        .audit_events(10)
        .expect("audit")
        .into_iter()
        .filter(|e| e.kind == "vault_purged")
        .collect();
    assert_eq!(events.len(), 1);
    assert!(
        events[0].payload.contains("\"purgedEntries\":1"),
        "{}",
        events[0].payload
    );
    assert!(
        events[0].payload.contains("\"ttlDays\":7"),
        "{}",
        events[0].payload
    );
    assert!(!events[0].payload.contains("Иван Петров"));
    assert!(!events[0].payload.contains("Секретная ООО"));

    // TTL = 0 disables automatic expiration.
    db.set_vault_ttl_days(0).expect("disable ttl");
    assert_eq!(
        db.purge_expired_vault_entries(now + chrono::Duration::days(100))
            .expect("disabled purge"),
        0
    );
    assert_eq!(
        db.list_session_vault(&active_session.id)
            .expect("still kept")
            .len(),
        1
    );
}

#[test]
fn clear_session_vault_deletes_only_target_session_and_logs_count() {
    let db = Db::open_in_memory().expect("db");
    let s1 = db
        .insert_session(&NewSession {
            title: "S1",
            project_id: None,
            connection_id: "c1",
            model_id: "m1",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
        })
        .expect("s1");
    let s2 = db
        .insert_session(&NewSession {
            title: "S2",
            project_id: None,
            connection_id: "c1",
            model_id: "m1",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
        })
        .expect("s2");
    db.insert_vault_entries(&[
        crate::models::VaultEntry {
            session_id: s1.id.clone(),
            token: "{{TERM_1}}".into(),
            original: "AlphaSecret".into(),
            category: "TERM".into(),
            source: "manual".into(),
            created_at: now_iso(),
        },
        crate::models::VaultEntry {
            session_id: s2.id.clone(),
            token: "{{TERM_1}}".into(),
            original: "BetaSecret".into(),
            category: "TERM".into(),
            source: "manual".into(),
            created_at: now_iso(),
        },
    ])
    .expect("seed");

    let cleared = db.clear_session_vault(&s1.id).expect("clear s1");
    assert_eq!(cleared, 1);
    assert!(db.list_session_vault(&s1.id).expect("s1 empty").is_empty());
    assert_eq!(db.list_session_vault(&s2.id).expect("s2 intact").len(), 1);

    let events: Vec<_> = db
        .audit_events(10)
        .expect("audit")
        .into_iter()
        .filter(|e| e.kind == "vault_cleared" && e.session_id.as_deref() == Some(s1.id.as_str()))
        .collect();
    assert_eq!(events.len(), 1);
    assert!(events[0].payload.contains("\"clearedEntries\":1"));
    assert!(!events[0].payload.contains("AlphaSecret"));
}

#[test]
fn session_vault_persists_deduplicates_and_cascades_on_delete() {
    let db = Db::open_in_memory().expect("db");
    let session = db
        .insert_session(&NewSession {
            title: "Vault test",
            project_id: None,
            connection_id: "c1",
            model_id: "m1",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
        })
        .expect("session");
    let entries = vec![
        crate::models::VaultEntry {
            session_id: session.id.clone(),
            token: "{{PERSON_1}}".into(),
            original: "Анна Соколова".into(),
            category: "PERSON".into(),
            source: "ner".into(),
            created_at: now_iso(),
        },
        crate::models::VaultEntry {
            session_id: session.id.clone(),
            token: "{{ORG_1}}".into(),
            original: "ООО «Волга-Трейд»".into(),
            category: "ORG".into(),
            source: "ner".into(),
            created_at: now_iso(),
        },
    ];
    db.insert_vault_entries(&entries).expect("insert");
    db.insert_vault_entries(&entries).expect("re-insert");
    let loaded = db.list_session_vault(&session.id).expect("list");
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].original, "Анна Соколова");

    db.remove_vault_entry(&session.id, "{{ORG_1}}")
        .expect("remove one");
    assert_eq!(db.list_session_vault(&session.id).expect("list").len(), 1);

    db.delete_session(&session.id).expect("delete session");
    assert!(db
        .list_session_vault(&session.id)
        .expect("empty")
        .is_empty());
}

#[test]
fn malformed_masking_json_is_an_error() {
    let db = Db::open_in_memory().expect("db");
    let project = db
        .insert_project(&CreateProjectInput {
            name: "Broken".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project");

    // `MaskingPolicy.email` is a bool; a string is a malformed document.
    // A security setting must not degrade silently into the default.
    {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "UPDATE projects SET masking_json = ?2 WHERE id = ?1",
            params![project.id, r#"{"email":"yes"}"#],
        )
        .expect("write malformed project policy");
    }
    let error = db
        .project_masking(Some(&project.id))
        .expect_err("malformed project policy must be an error");
    let message = error.to_string();
    assert!(
        message.contains("project masking policy is invalid"),
        "{message}"
    );

    // The global setting goes through the same gate.
    db.set_setting(MASKING_SETTING, "{not json")
        .expect("write malformed global policy");
    let error = db
        .project_masking(None)
        .expect_err("malformed global policy must be an error");
    assert!(
        error
            .to_string()
            .contains("project masking policy is invalid"),
        "{error}"
    );
}

#[test]
fn masking_policy_rejects_unknown_fields() {
    let db = Db::open_in_memory().expect("db");
    // A typo in a security setting used to fall back to the defaults for
    // the misspelled category; it must fail like any other malformed policy.
    db.set_setting(MASKING_SETTING, r#"{"personalID":true}"#)
        .expect("write typo");
    let error = db
        .project_masking(None)
        .expect_err("unknown global field must be an error");
    let message = error.to_string();
    assert!(
        message.contains("project masking policy is invalid"),
        "{message}"
    );
    assert!(message.contains("personalID"), "{message}");

    let project = db
        .insert_project(&CreateProjectInput {
            name: "Typo".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project");
    {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "UPDATE projects SET masking_json = ?2 WHERE id = ?1",
            params![project.id, r#"{"personalID":true}"#],
        )
        .expect("write typo project policy");
    }
    let error = db
        .project_masking(Some(&project.id))
        .expect_err("unknown project field must be an error");
    assert!(error.to_string().contains("personalID"), "{error}");
}

fn empty_project_update() -> UpdateProjectInput {
    serde_json::from_str("{}").expect("empty update input")
}

fn insert_profile_project(db: &Db, name: &str) -> Project {
    db.insert_project(&CreateProjectInput {
        name: name.into(),
        description: String::new(),
        folders: Vec::new(),
        mcp_ids: Vec::new(),
    })
    .expect("project")
}

#[test]
fn project_profile_defaults_and_round_trip() {
    let db = Db::open_in_memory().expect("db");
    assert_eq!(db.global_rules_markdown().expect("unset rules"), "");

    let exact = "# Global rules\n\nKeep  this.\n";
    db.set_global_rules(exact).expect("set global rules");
    assert_eq!(db.global_rules_markdown().expect("stored rules"), exact);

    db.set_global_skill_enabled("global:seeded", true)
        .expect("seed global skill");
    let project = insert_profile_project(&db, "Profile");
    assert!(project.inherit_global_rules);
    assert!(project.disabled_rule_files.is_empty());
    assert!(project.builtin_overrides.is_empty());
    assert_eq!(project.enabled_skill_ids, vec!["global:seeded".to_string()]);
    assert_eq!(project.default_connection_id, None);
    assert_eq!(project.default_model_id, None);
    assert_eq!(project.default_thinking_level, None);
    assert_eq!(project.default_execution_mode, None);

    // Absent global enablement seeds an empty project list.
    db.set_global_skill_enabled("global:seeded", false)
        .expect("clear global skill");
    let unseeded = insert_profile_project(&db, "Unseeded");
    assert!(unseeded.enabled_skill_ids.is_empty());

    let overrides = std::collections::BTreeMap::from([
        ("search_sessions".to_string(), false),
        ("analyze_file".to_string(), true),
    ]);
    let updated = db
        .update_project(
            &project.id,
            &UpdateProjectInput {
                inherit_global_rules: Some(false),
                disabled_rule_files: Some(vec!["C:/rules/one.md".to_string()]),
                default_connection_id: Some(Some("conn-1".to_string())),
                default_model_id: Some(Some("model-1".to_string())),
                default_thinking_level: Some(Some("high".to_string())),
                default_execution_mode: Some(Some("auto".to_string())),
                builtin_overrides: Some(overrides.clone()),
                ..empty_project_update()
            },
        )
        .expect("update profile");
    assert!(!updated.inherit_global_rules);
    assert_eq!(
        updated.disabled_rule_files,
        vec!["C:/rules/one.md".to_string()]
    );
    assert_eq!(updated.builtin_overrides, overrides);
    assert_eq!(updated.default_connection_id.as_deref(), Some("conn-1"));
    assert_eq!(updated.default_model_id.as_deref(), Some("model-1"));
    assert_eq!(updated.default_thinking_level.as_deref(), Some("high"));
    assert_eq!(updated.default_execution_mode.as_deref(), Some("auto"));

    // An absent field is unchanged; an explicit null clears to "same as global".
    let cleared = db
        .update_project(
            &project.id,
            &UpdateProjectInput {
                default_connection_id: Some(None),
                default_thinking_level: Some(None),
                ..empty_project_update()
            },
        )
        .expect("clear profile defaults");
    assert_eq!(cleared.default_connection_id, None);
    assert_eq!(cleared.default_thinking_level, None);
    assert_eq!(cleared.default_model_id.as_deref(), Some("model-1"));
    assert_eq!(cleared.default_execution_mode.as_deref(), Some("auto"));
}

#[test]
fn ui_scale_defaults_round_trips_and_rejects_invalid_values() {
    let db = Db::open_in_memory().expect("db");
    assert_eq!(db.ui_scale().expect("default"), 1.0);

    assert_eq!(db.set_ui_scale(1.1).expect("set 1.1"), 1.1);
    assert_eq!(db.ui_scale().expect("stored 1.1"), 1.1);
    assert_eq!(
        db.get_setting(UI_SCALE_SETTING)
            .expect("raw setting")
            .as_deref(),
        Some("1.1")
    );

    for invalid in [0.84, 1.36, 1.333, 0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(
            db.set_ui_scale(invalid).is_err(),
            "{invalid} must be rejected"
        );
    }
    // A rejected write leaves the previous scale untouched.
    assert_eq!(db.ui_scale().expect("unchanged"), 1.1);

    assert_eq!(db.set_ui_scale(0.85).expect("min"), 0.85);
    assert_eq!(db.set_ui_scale(1.35).expect("max"), 1.35);
    assert_eq!(db.set_ui_scale(1.0).expect("reset"), 1.0);
}

#[test]
fn ui_scale_rejects_a_corrupt_stored_value() {
    let db = Db::open_in_memory().expect("db");
    db.set_setting(UI_SCALE_SETTING, "1.36")
        .expect("seed out-of-range value");
    assert!(db.ui_scale().is_err());

    db.set_setting(UI_SCALE_SETTING, "not-a-number")
        .expect("seed malformed value");
    assert!(db.ui_scale().is_err());
}

#[test]
fn ui_locale_defaults_round_trips_and_rejects_invalid_values() {
    let db = Db::open_in_memory().expect("db");
    assert_eq!(db.ui_locale().expect("default"), "en");

    for locale in ["ru", "zh-CN", "fr", "de", "es-ES", "es-419"] {
        assert_eq!(db.set_ui_locale(locale).expect("set locale"), locale);
        assert_eq!(db.ui_locale().expect("stored locale"), locale);
        assert_eq!(
            db.get_setting(UI_LOCALE_SETTING)
                .expect("raw setting")
                .as_deref(),
            Some(locale)
        );
    }

    for invalid in ["", "ja", "EN", "ru-RU", "zh", "es"] {
        assert!(
            db.set_ui_locale(invalid).is_err(),
            "{invalid} must be rejected"
        );
    }
    assert_eq!(db.ui_locale().expect("unchanged"), "es-419");

    assert_eq!(db.set_ui_locale("en").expect("set en"), "en");
    db.set_setting(UI_LOCALE_SETTING, "xx")
        .expect("seed corrupt value");
    assert!(db.ui_locale().is_err());
}

#[test]
fn project_profile_rule_file_toggle_dedupes_paths() {
    let db = Db::open_in_memory().expect("db");
    let project = insert_profile_project(&db, "Rules");

    db.set_project_rule_file_disabled(&project.id, "C:/rules/a.md", true)
        .expect("disable a");
    db.set_project_rule_file_disabled(&project.id, "C:/rules/a.md", true)
        .expect("deduplicate a");
    assert_eq!(
        db.project(&project.id).unwrap().disabled_rule_files,
        vec!["C:/rules/a.md".to_string()]
    );

    db.set_project_rule_file_disabled(&project.id, "C:/rules/b.md", true)
        .expect("disable b");
    db.set_project_rule_file_disabled(&project.id, "C:/rules/a.md", false)
        .expect("re-enable a");
    assert_eq!(
        db.project(&project.id).unwrap().disabled_rule_files,
        vec!["C:/rules/b.md".to_string()]
    );
    assert!(db
        .set_project_rule_file_disabled("missing", "C:/rules/a.md", true)
        .is_err());

    db.set_project_inherit_global_rules(&project.id, false)
        .expect("stop inheriting");
    assert!(!db.project(&project.id).unwrap().inherit_global_rules);
    db.set_project_inherit_global_rules(&project.id, true)
        .expect("inherit again");
    assert!(db.project(&project.id).unwrap().inherit_global_rules);
    assert!(db
        .set_project_inherit_global_rules("missing", false)
        .is_err());
}

#[test]
fn project_profile_invalid_json_is_an_error() {
    let db = Db::open_in_memory().expect("db");
    let project = insert_profile_project(&db, "Corrupt");

    {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "UPDATE projects SET disabled_rule_files = 'not json' WHERE id = ?1",
            params![project.id],
        )
        .expect("write corrupt rule files");
    }
    let error = db.project(&project.id).expect_err("corrupt rule files");
    assert!(
        error
            .to_string()
            .contains("disabled_rule_files is invalid JSON"),
        "{error}"
    );

    {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "UPDATE projects SET disabled_rule_files = '[]',
                builtin_overrides_json = '{\"flag\":\"yes\"}' WHERE id = ?1",
            params![project.id],
        )
        .expect("write corrupt overrides");
    }
    let error = db.project(&project.id).expect_err("corrupt overrides");
    assert!(
        error
            .to_string()
            .contains("builtin_overrides_json is invalid JSON"),
        "{error}"
    );
}

#[test]
fn project_profile_columns_are_added_to_old_databases() {
    let dir = std::env::temp_dir().join(format!("gh-profile-db-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("g-harness.db");
    {
        let conn = Connection::open(&path).expect("old db");
        conn.execute_batch(
            "CREATE TABLE projects (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                folders TEXT NOT NULL DEFAULT '[]',
                mcp_ids TEXT NOT NULL DEFAULT '[]',
                enabled_skill_ids TEXT NOT NULL DEFAULT '[]',
                rules_markdown TEXT NOT NULL DEFAULT '',
                rules_token_budget INTEGER NOT NULL DEFAULT 20000,
                customizations_token_budget INTEGER NOT NULL DEFAULT 20000,
                sort_order INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );",
        )
        .expect("old projects schema");
    }

    let db = Db::open(&path).expect("migrate old db");
    let project = insert_profile_project(&db, "Migrated");
    assert!(project.inherit_global_rules);
    assert!(project.disabled_rule_files.is_empty());
    assert!(project.builtin_overrides.is_empty());
    drop(db);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn api_key_rejects_non_ascii_and_internal_whitespace() {
    let db = Db::open_in_memory().expect("db");
    for bad in ["sk-test→arrow", "sk-test with space", "sk-test\nline2"] {
        let err = db
            .upsert_model_connection(&ModelConnectionInput {
                id: None,
                name: "Ollama Cloud".into(),
                provider: "ollama-cloud".into(),
                protocol: "openai-completions".into(),
                base_url: "https://ollama.com/v1".into(),
                api_key: Some(bad.into()),
                models: vec!["deepseek-v4.1-flash:1017".into()],
                default_model_id: Some("deepseek-v4.1-flash:1017".into()),
                context_window: None,
            })
            .expect_err("invalid api key must fail");
        assert!(
            err.to_string().contains("non-ASCII") || err.to_string().contains("spaces"),
            "{bad}: {err}"
        );
    }
}

#[test]
fn audit_events_filtered_supports_kind_scope_and_cyrillic_query() {
    let db = Db::open_in_memory().expect("db");
    db.log_audit(Some("s1"), Some("p1"), "dlp_masked", "Клиент Ромашка")
        .expect("log 1");
    db.log_audit(Some("s2"), Some("p2"), "project_created", "Alpha")
        .expect("log 2");
    db.log_audit(Some("s1"), Some("p1"), "dlp_masked", "Телефон скрыт")
        .expect("log 3");

    let kinds = db.audit_event_kinds().expect("kinds");
    assert_eq!(kinds, vec!["dlp_masked", "project_created"]);

    let by_kind = db
        .audit_events_filtered(Some("dlp_masked"), None, None, None, 50)
        .expect("by kind");
    assert_eq!(by_kind.len(), 2);

    let by_cyrillic = db
        .audit_events_filtered(None, Some("ромашка"), None, None, 50)
        .expect("by cyrillic");
    assert_eq!(by_cyrillic.len(), 1);
    assert_eq!(by_cyrillic[0].session_id.as_deref(), Some("s1"));

    let by_scope = db
        .audit_events_filtered(None, None, Some("s2"), Some("p2"), 50)
        .expect("by scope");
    assert_eq!(by_scope.len(), 1);
    assert_eq!(by_scope[0].kind, "project_created");
}

#[test]
fn fts5_search_indexes_cyrillic_english_syncs_updates_and_ignores_punctuation() {
    let db = Db::open_in_memory().expect("db");
    let proj = insert_profile_project(&db, "Финансы");
    let s1 = db
        .insert_session(&NewSession {
            title: "Отчет Q4",
            connection_id: "",
            model_id: "",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: Some(&proj.id),
        })
        .expect("s1");
    let s2 = db
        .insert_session(&NewSession {
            title: "Общий чат",
            connection_id: "",
            model_id: "",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("s2");

    let m1 = db
        .insert_message(
            &s1.id,
            "user",
            "Подготовь сводку по логистике и налогам",
            None,
            &[],
            "done",
        )
        .expect("m1");
    db.insert_message(
        &s2.id,
        "assistant",
        "Revenue forecast and logistics check",
        None,
        &[],
        "done",
    )
    .expect("m2");

    // Prefix + Cyrillic case-insensitive match
    let cyr_hits = db
        .search_messages_fts("логист", None, 20)
        .expect("cyr hits");
    assert_eq!(cyr_hits.len(), 1);
    assert_eq!(cyr_hits[0].message_id, m1.id);
    assert!(cyr_hits[0].snippet.contains("[["));

    // Project filter + punctuation safety
    let proj_hits = db
        .search_messages_fts("forecast: \"logistics\" (check)", Some(&proj.id), 20)
        .expect("project filter");
    assert!(proj_hits.is_empty());
    assert!(db
        .search_messages_fts("!!! ??? \"\" ()", None, 20)
        .expect("punctuation only")
        .is_empty());

    // Trigger sync on update
    db.update_message(
        &m1.id,
        MessageWrite {
            content: "Обновленный документ по поставкам",
            thinking: None,
            timeline: &[],
            status: "done",
        },
    )
    .expect("update msg");
    assert!(db
        .search_messages_fts("логист", None, 20)
        .expect("old text removed")
        .is_empty());
    assert_eq!(
        db.search_messages_fts("постав", None, 20)
            .expect("new text indexed")
            .len(),
        1
    );

    // Trigger sync on delete_session
    db.delete_session(&s1.id).expect("delete session");
    assert!(db
        .search_messages_fts("постав", None, 20)
        .expect("deleted session cleaned")
        .is_empty());
}

#[test]
fn fts5_backfills_messages_from_existing_database() {
    let dir = std::env::temp_dir().join(format!("gh-fts-backfill-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("g-harness.db");
    {
        let db = Db::open(&path).expect("open 1");
        let s = db
            .insert_session(&NewSession {
                title: "Legacy",
                connection_id: "",
                model_id: "",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");
        db.insert_message(
            &s.id,
            "user",
            "Старое сообщение для бэкфилла",
            None,
            &[],
            "done",
        )
        .expect("msg");
        let conn = db.conn.lock().unwrap();
        conn.execute_batch("DROP TRIGGER trg_messages_fts_ai; DROP TRIGGER trg_messages_fts_ad; DROP TRIGGER trg_messages_fts_au; DROP TABLE messages_fts;")
            .expect("simulate pre-fts db");
    }

    let reopened = Db::open(&path).expect("reopen with backfill");
    let hits = reopened
        .search_messages_fts("бэкфил", None, 10)
        .expect("backfilled search");
    assert_eq!(hits.len(), 1);
    drop(reopened);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn api_keys_and_vault_originals_are_encrypted_at_rest_and_migrated_on_open() {
    let dir = std::env::temp_dir().join(format!("gh-enc-db-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("g-harness.db");

    let conn_id;
    let sess_id;
    {
        let db = Db::open(&path).expect("open 1");
        let conn = db
            .upsert_model_connection(&ModelConnectionInput {
                id: None,
                name: "OpenAI".into(),
                provider: "openai".into(),
                protocol: "openai-responses".into(),
                base_url: "https://api.openai.com/v1".into(),
                api_key: Some("sk-plain-value-9876".into()),
                models: vec!["gpt-4.1".into()],
                default_model_id: Some("gpt-4.1".into()),
                context_window: None,
            })
            .expect("upsert");
        assert_eq!(conn.api_key, "sk-…9876");
        conn_id = conn.id.clone();

        let s = db
            .insert_session(&NewSession {
                title: "Vault enc",
                connection_id: &conn_id,
                model_id: "gpt-4.1",
                thinking_level: "medium",
                execution_mode: "smart",
                mcp_ids: &[],
                project_id: None,
            })
            .expect("session");
        sess_id = s.id.clone();
        db.insert_vault_entries(&[VaultEntry {
            session_id: sess_id.clone(),
            token: "{{CLIENT_1}}".into(),
            original: "ООО Секретный Клиент".into(),
            category: "CLIENT".into(),
            source: "manual".into(),
            created_at: now_iso(),
        }])
        .expect("insert vault");

        // Duplicate plaintext must still be deduplicated even with random nonces.
        db.insert_vault_entries(&[VaultEntry {
            session_id: sess_id.clone(),
            token: "{{CLIENT_2}}".into(),
            original: "ООО Секретный Клиент".into(),
            category: "CLIENT".into(),
            source: "manual".into(),
            created_at: now_iso(),
        }])
        .expect("dedupe vault");
        assert_eq!(db.list_session_vault(&sess_id).expect("vault").len(), 1);

        // Simulate a legacy plaintext row before migration.
        let raw_conn = db.conn.lock().unwrap();
        let stored_key: String = raw_conn
            .query_row(
                "SELECT api_key FROM model_connections WHERE id = ?1",
                params![conn_id],
                |row| row.get(0),
            )
            .expect("raw stored key");
        assert!(stored_key.starts_with(crate::secret_store::ENC_PREFIX));
        assert!(!stored_key.contains("sk-plain-value-9876"));

        let stored_orig: String = raw_conn
            .query_row(
                "SELECT original FROM session_vault WHERE session_id = ?1",
                params![sess_id],
                |row| row.get(0),
            )
            .expect("raw stored orig");
        assert!(stored_orig.starts_with(crate::secret_store::ENC_PREFIX));
        assert!(!stored_orig.contains("ООО Секретный Клиент"));

        raw_conn
            .execute(
                "UPDATE model_connections SET api_key = 'sk-legacy-plain-1111' WHERE id = ?1",
                params![conn_id],
            )
            .expect("legacy key");
        raw_conn
            .execute(
                "UPDATE session_vault SET original = 'Legacy Secret Co' WHERE session_id = ?1",
                params![sess_id],
            )
            .expect("legacy vault");
    }

    let reopened = Db::open(&path).expect("reopen migrates plaintext");
    assert_eq!(
        reopened.raw_api_key(&conn_id).expect("raw"),
        "sk-legacy-plain-1111"
    );
    let vault = reopened.list_session_vault(&sess_id).expect("vault");
    assert_eq!(vault[0].original, "Legacy Secret Co");

    let raw_conn = reopened.conn.lock().unwrap();
    let migrated_key: String = raw_conn
        .query_row(
            "SELECT api_key FROM model_connections WHERE id = ?1",
            params![conn_id],
            |row| row.get(0),
        )
        .expect("migrated key");
    assert!(migrated_key.starts_with(crate::secret_store::ENC_PREFIX));
    let migrated_orig: String = raw_conn
        .query_row(
            "SELECT original FROM session_vault WHERE session_id = ?1",
            params![sess_id],
            |row| row.get(0),
        )
        .expect("migrated orig");
    assert!(migrated_orig.starts_with(crate::secret_store::ENC_PREFIX));

    drop(raw_conn);
    drop(reopened);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn proxy_config_validates_urls_and_ca_bundle_and_round_trips() {
    let dir = std::env::temp_dir().join(format!("gh-proxy-db-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let ca = dir.join("corp-ca.pem");
    std::fs::write(
        &ca,
        "-----BEGIN CERTIFICATE-----\nMII\n-----END CERTIFICATE-----\n",
    )
    .expect("ca");

    let db = Db::open(&dir.join("g-harness.db")).expect("open");
    assert_eq!(
        db.get_proxy_config().expect("default"),
        ProxyConfig::default()
    );

    let bad_url = db.set_proxy_config(&ProxyConfig {
        http_proxy: "ftp://bad-proxy:8080".into(),
        ..ProxyConfig::default()
    });
    assert!(bad_url.is_err());

    let bad_ca = db.set_proxy_config(&ProxyConfig {
        ca_bundle_path: dir.join("missing.pem").display().to_string(),
        ..ProxyConfig::default()
    });
    assert!(bad_ca.is_err());

    let saved = db
        .set_proxy_config(&ProxyConfig {
            http_proxy: "http://proxy.corp:8080".into(),
            https_proxy: "http://proxy.corp:8443".into(),
            no_proxy: ".corp.local, 10.0.0.0/8".into(),
            ca_bundle_path: ca.display().to_string(),
        })
        .expect("save valid proxy");
    assert_eq!(db.get_proxy_config().expect("reload"), saved);

    drop(db);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn fork_truncate_checkpoints_and_usage_analytics_work_end_to_end() {
    let db = Db::open_in_memory().expect("db");
    let proj = insert_profile_project(&db, "Product");
    let s = db
        .insert_session(&NewSession {
            title: "Main Thread",
            connection_id: "c1",
            model_id: "gpt-4.1",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: Some(&proj.id),
        })
        .expect("session");
    let m1 = db
        .insert_message(&s.id, "user", "First prompt", None, &[], "done")
        .expect("m1");
    let m2 = db
        .insert_message(&s.id, "assistant", "First reply", None, &[], "done")
        .expect("m2");
    let m3 = db
        .insert_message(&s.id, "user", "Second prompt", None, &[], "done")
        .expect("m3");
    db.insert_vault_entries(&[VaultEntry {
        session_id: s.id.clone(),
        token: "{{CLIENT_1}}".into(),
        original: "Acme Corp".into(),
        category: "CLIENT".into(),
        source: "manual".into(),
        created_at: now_iso(),
    }])
    .expect("vault");

    let forked = db.fork_session(&s.id, &m2.id).expect("fork");
    assert_eq!(forked.title, "Main Thread (branch)");
    assert_eq!(db.messages(&forked.id).expect("fork msgs").len(), 2);
    assert_eq!(
        db.list_session_vault(&forked.id).expect("fork vault").len(),
        1
    );

    let removed = db
        .truncate_session_from_message(&s.id, &m3.id)
        .expect("truncate");
    assert_eq!(removed, 1);
    let remaining = db.messages(&s.id).expect("remaining");
    assert_eq!(remaining.len(), 2);
    assert_eq!(remaining[0].id, m1.id);

    let cp = crate::checkpoints::TurnCheckpoint {
        id: "cp-1".into(),
        session_id: s.id.clone(),
        message_id: m2.id.clone(),
        created_at: now_iso(),
        files: vec![crate::checkpoints::FileChange {
            path: "C:/proj/a.txt".into(),
            existed_before: true,
            before_content: Some("old".into()),
            after_content: Some("new".into()),
            diff: "-old\n+new".into(),
        }],
    };
    db.insert_turn_checkpoint(&cp).expect("insert cp");
    assert_eq!(
        db.list_session_checkpoints(&s.id).expect("list cp").len(),
        1
    );
    assert_eq!(
        db.get_turn_checkpoint("cp-1").expect("get cp").message_id,
        m2.id
    );

    assert!(!db.get_desktop_notifications().expect("notif default"));
    assert!(db.set_desktop_notifications(true).expect("notif set"));
    assert!(db.get_desktop_notifications().expect("notif get"));

    assert_eq!(
        db.set_monthly_budget(Some(25.5)).expect("budget"),
        Some(25.5)
    );
    assert!(db.set_monthly_budget(Some(-1.0)).is_err());

    db.record_usage(
        &s.id,
        &UsageDelta {
            input_tokens: 100,
            output_tokens: 50,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            total_tokens: 150,
            total_cost: Some(0.42),
            context_tokens: 150,
        },
    )
    .expect("usage");
    let analytics = db.usage_analytics().expect("analytics");
    assert_eq!(analytics.total_tokens, 150);
    assert!((analytics.total_cost - 0.42).abs() < 1e-6);
    assert_eq!(analytics.monthly_budget_usd, Some(25.5));
    assert_eq!(analytics.by_model[0].model_id, "gpt-4.1");
    assert_eq!(analytics.by_project[0].project_name, "Product");
}

#[test]
fn scheduled_jobs_crud_roundtrip() {
    let db = Db::open_in_memory().expect("db");
    let job = db
        .upsert_scheduled_job(&UpsertScheduledJobInput {
            id: None,
            name: "Nightly Lint".into(),
            project_id: None,
            command: "cargo clippy".into(),
            cwd: None,
            interval_minutes: 60,
            enabled: true,
        })
        .expect("create job");
    assert!(job.enabled);
    assert_eq!(db.list_scheduled_jobs().expect("list").len(), 1);

    let updated = db
        .upsert_scheduled_job(&UpsertScheduledJobInput {
            id: Some(job.id.clone()),
            name: "Hourly Lint".into(),
            project_id: None,
            command: "cargo test".into(),
            cwd: Some("C:/repo".into()),
            interval_minutes: 30,
            enabled: false,
        })
        .expect("update job");
    assert_eq!(updated.name, "Hourly Lint");
    assert_eq!(updated.interval_minutes, 30);
    assert!(!updated.enabled);

    db.mark_scheduled_job_run(&job.id, "2026-12-15T00:00:00Z", "triggered")
        .expect("mark run");
    let fetched = db.get_scheduled_job(&job.id).expect("get job");
    assert_eq!(fetched.last_status.as_deref(), Some("triggered"));
    assert_eq!(fetched.last_run_at.as_deref(), Some("2026-12-15T00:00:00Z"));

    db.delete_scheduled_job(&job.id).expect("delete job");
    assert!(db
        .list_scheduled_jobs()
        .expect("list after delete")
        .is_empty());
}

#[test]
fn clone_session_vault_copies_entries_to_target_session() {
    let db = Db::open_in_memory().expect("db");
    let source = db
        .insert_session(&NewSession {
            title: "Source",
            connection_id: "conn-1",
            model_id: "model-1",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("source session");
    let target = db
        .insert_session(&NewSession {
            title: "Target",
            connection_id: "conn-1",
            model_id: "model-1",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("target session");

    db.insert_vault_entries(&[crate::models::VaultEntry {
        session_id: source.id.clone(),
        token: "[EMAIL_1]".into(),
        original: "alice@corp.local".into(),
        category: "email".into(),
        source: "manual".into(),
        created_at: now_iso(),
    }])
    .expect("insert vault");

    let copied = db
        .clone_session_vault(&source.id, &target.id)
        .expect("clone vault");
    assert_eq!(copied, 1);

    let target_entries = db.list_session_vault(&target.id).expect("target vault");
    assert_eq!(target_entries.len(), 1);
    assert_eq!(target_entries[0].token, "[EMAIL_1]");
    assert_eq!(target_entries[0].original, "alice@corp.local");
}
