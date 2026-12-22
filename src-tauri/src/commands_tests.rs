use super::*;
use crate::db::{Db, NewSession};
use crate::models::CreateProjectInput;
use crate::pi_bridge::PiBridge;
use std::sync::Arc;

#[test]
fn describe_attachments_reports_files_and_rejections() {
    let root = std::env::temp_dir().join(format!("gh-describe-{}", std::process::id()));
    std::fs::create_dir_all(&root).expect("temp dir");
    let file = root.join("Release-Notes.PNG");
    std::fs::write(&file, b"12345").expect("file");
    let missing = root.join("gone.txt");

    let scan = describe_attachments(vec![
        file.display().to_string(),
        root.display().to_string(),
        missing.display().to_string(),
    ])
    .expect("scan");

    assert_eq!(
        scan.accepted.len(),
        1,
        "only the regular file is attachable"
    );
    assert_eq!(scan.accepted[0].name, "Release-Notes.PNG");
    assert_eq!(
        scan.accepted[0].size, 5,
        "the backend measures the real size"
    );
    assert_eq!(
        scan.accepted[0].kind, "png",
        "kind is the lowercased extension"
    );
    assert_eq!(scan.accepted[0].path, file.display().to_string());
    assert_eq!(
        scan.rejected.len(),
        2,
        "a directory and a missing path are both reported"
    );
    assert!(scan
        .rejected
        .iter()
        .any(|entry| entry.path == root.display().to_string()));
    std::fs::remove_dir_all(&root).ok();
}

fn test_state(db: Db) -> AppState {
    let config_dir = db.config_dir().to_path_buf();
    let db = Arc::new(db);
    let (bg_tasks, _listener) =
        crate::bg_tasks::BgTaskManager::bind(db.clone(), Arc::new(|_| {})).unwrap();
    AppState {
        db,
        bridge: Arc::new(PiBridge::default()),
        pool: Arc::new(pi_pool::PiPool::new()),
        bg_tasks,
        preview: Arc::new(crate::preview_server::PreviewServer::new_unstarted()),
        oauth: Arc::new(crate::oauth::OAuthManager::default()),
        pending_update: Arc::new(crate::updater::PendingUpdate::default()),
        config_dir: config_dir.clone(),
        runtime_dir: config_dir,
    }
}

fn local_session(db: &Db) -> Session {
    let connection = db
        .upsert_model_connection(&ModelConnectionInput {
            id: None,
            name: "Local".into(),
            provider: "ollama".into(),
            protocol: "openai-completions".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            api_key: None,
            models: vec!["test-model".into()],
            default_model_id: Some("test-model".into()),
            context_window: Some(1_000_000),
        })
        .expect("connection");
    db.insert_session(&NewSession {
        title: "Compact",
        connection_id: &connection.id,
        model_id: "test-model",
        thinking_level: "medium",
        execution_mode: "smart",
        mcp_ids: &[],
        project_id: None,
    })
    .expect("session")
}

fn scratch_project() -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("gh-open-{}", uuid::Uuid::new_v4()));
    let project = root.join("project");
    std::fs::create_dir_all(&project).expect("project dir");
    (root, project)
}

#[test]
fn fresh_database_starts_with_empty_mcp_catalog() {
    let db = Db::open_in_memory().expect("db");
    assert!(db.mcp_servers().expect("servers").is_empty());
}

#[test]
fn apply_learning_proposal_rejects_duplicate_and_foreign_messages() {
    let db = Db::open_in_memory().expect("db");
    let session = local_session(&db);
    let other = local_session(&db);
    let message = db
        .insert_message(&session.id, "assistant", "proposal", None, &[], "done")
        .expect("message");
    let json = serde_json::json!({
        "version": 1,
        "summary": "one rule",
        "items": [{
            "kind": "global_rule",
            "operation": "append",
            "content": "Durable rule.",
            "rationale": "the user corrected it",
            "validation": "the next prompt contains it"
        }]
    })
    .to_string();

    let report =
        apply_learning_proposal_once(&db, &session.id, &message.id, &json).expect("first apply");
    assert_eq!(report.applied, 1);
    assert_eq!(
        apply_learning_proposal_once(&db, &session.id, &message.id, &json)
            .expect_err("duplicate")
            .to_string(),
        "This learning proposal was already applied"
    );
    let foreign = apply_learning_proposal_once(&db, &other.id, &message.id, &json)
        .expect_err("foreign message");
    assert!(foreign.to_string().contains("does not belong"), "{foreign}");
    assert_eq!(db.global_rules_markdown().unwrap(), "Durable rule.");
}

#[test]
fn ui_scale_helper_persists_and_rejects_bad_steps() {
    let db = Db::open_in_memory().expect("db");
    assert_eq!(save_ui_scale(&db, 1.1).expect("save 1.1"), 1.1);
    assert_eq!(db.ui_scale().expect("stored"), 1.1);

    assert!(save_ui_scale(&db, 1.333).is_err());
    assert!(save_ui_scale(&db, 1.36).is_err());
    assert_eq!(db.ui_scale().expect("unchanged"), 1.1);
}

#[test]
fn ui_locale_helper_persists_and_rejects_unknown() {
    let db = Db::open_in_memory().expect("db");
    assert_eq!(db.ui_locale().expect("default"), "en");
    for locale in ["ru", "zh-CN", "fr", "de", "es-ES", "es-419"] {
        assert_eq!(save_ui_locale(&db, locale).expect("save locale"), locale);
        assert_eq!(db.ui_locale().expect("stored"), locale);
    }
    assert!(save_ui_locale(&db, "ja").is_err());
    assert_eq!(db.ui_locale().expect("unchanged"), "es-419");
}

#[test]
fn open_guard_rejects_paths_outside_project_folders() {
    let (root, project) = scratch_project();
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).expect("outside dir");
    let note = project.join("note.md");
    std::fs::write(&note, "x").expect("note");
    let stray = outside.join("note.md");
    std::fs::write(&stray, "x").expect("stray");
    let folders = std::slice::from_ref(&project);

    assert!(check_openable(&note, folders).is_ok());

    let error = check_openable(&stray, folders).expect_err("outside folder");
    assert!(
        error
            .to_string()
            .contains("path is outside project folders"),
        "{error}"
    );

    // `starts_with` compares path components: a sibling whose name merely
    // shares the prefix must not inherit the project's trust.
    let sibling = root.join("project2");
    std::fs::create_dir_all(&sibling).expect("sibling dir");
    let sibling_note = sibling.join("note.md");
    std::fs::write(&sibling_note, "x").expect("sibling note");
    assert!(check_openable(&sibling_note, folders).is_err());

    // No registered folders is not a licence to open anything.
    let error = check_openable(&note, &[]).expect_err("no project folders");
    assert!(
        error
            .to_string()
            .contains("path is outside project folders"),
        "{error}"
    );

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn open_guard_refuses_extensions_outside_the_allow_list() {
    let (root, project) = scratch_project();
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).expect("outside dir");
    let folders = std::slice::from_ref(&project);

    // A deny-list used to miss every one of these: the shell association is
    // enough to run code from a single click.
    for name in [
        "evil.EXE",
        "run.cmd",
        "trap.Ps1",
        "click.lnk",
        "setup.msi",
        "shell.sh",
        "page.hta",
        "panel.cpl",
        "console.msc",
        "bundle.msix",
        "tweak.reg",
        "steps.ps1xml",
        "bookmark.url",
        "shortcut.desktop",
        "addin.xll",
        "macro.xlsm",
    ] {
        let file = project.join(name);
        std::fs::write(&file, "x").expect("write");
        let error = check_openable(&file, folders).expect_err(name);
        assert!(
            error.to_string().contains("file type cannot be opened"),
            "{name}: {error}"
        );
        // The ban is about the file, not its location.
        let stray = outside.join(name);
        std::fs::write(&stray, "x").expect("write stray");
        let error = check_openable(&stray, folders).expect_err(name);
        assert!(
            error.to_string().contains("file type cannot be opened"),
            "{name}: {error}"
        );
    }

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn open_guard_refuses_extensionless_and_hta_files() {
    let (root, project) = scratch_project();
    let folders = std::slice::from_ref(&project);

    // No extension is no permission: the guard cannot prove what the file is.
    let script = project.join("README");
    std::fs::write(&script, "x").expect("write");
    let error = check_openable(&script, folders).expect_err("extensionless");
    let message = error.to_string();
    assert!(message.contains("no extension"), "{message}");
    assert!(message.contains("README"), "{message}");

    let hta = project.join("payload.hta");
    std::fs::write(&hta, "x").expect("write");
    let error = check_openable(&hta, folders).expect_err("hta");
    let message = error.to_string();
    assert!(
        message.contains(".hta"),
        "the refused format is named: {message}"
    );

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_chat_can_only_open_files_from_its_own_project() {
    let db = Db::open_in_memory().expect("db");
    let root = std::env::temp_dir().join(format!("gh-scope-{}", uuid::Uuid::new_v4()));
    let project_a = root.join("a");
    let project_b = root.join("b");
    std::fs::create_dir_all(&project_a).expect("a");
    std::fs::create_dir_all(&project_b).expect("b");
    std::fs::write(project_a.join("note.md"), "# a").expect("note a");
    std::fs::write(project_b.join("note.md"), "# b").expect("note b");

    let a = db
        .insert_project(&CreateProjectInput {
            name: "A".into(),
            description: String::new(),
            folders: vec![project_a.to_string_lossy().into_owned()],
            mcp_ids: Vec::new(),
        })
        .expect("project a");
    let b = db
        .insert_project(&CreateProjectInput {
            name: "B".into(),
            description: String::new(),
            folders: vec![project_b.to_string_lossy().into_owned()],
            mcp_ids: Vec::new(),
        })
        .expect("project b");
    let session_a = db
        .insert_session(&NewSession {
            title: "a",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: Some(&a.id),
        })
        .expect("session a");
    let session_plain = db
        .insert_session(&NewSession {
            title: "plain",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session without a project");

    // The same relative name exists in both projects: the chat's own folder
    // decides which file is opened.
    let folders = folders_for_session(&db, &session_a.id).expect("folders");
    assert_eq!(
        folders,
        vec![project_a.clone()],
        "a chat must not see another project's folders"
    );
    let resolved = resolve_openable(Path::new("note.md"), &folders).expect("resolved");
    assert!(resolved.starts_with(std::fs::canonicalize(&project_a).expect("canonical a")));

    // The other project's chat resolves the same relative path to its file.
    let folders_b = folders_for_session(&db, &session_plain.id);
    assert!(folders_b.is_err(), "no project means no openable folders");
    assert!(folders_b
        .expect_err("denied")
        .to_string()
        .contains("no project"));
    let _ = b;

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn open_guard_accepts_documents_and_source_files() {
    let (root, project) = scratch_project();
    let folders = std::slice::from_ref(&project);
    for name in [
        "note.md",
        "guide.markdown",
        "notes.txt",
        "data.json",
        "config.yaml",
        "setup.toml",
        "main.rs",
        "app.tsx",
        "app.js",
        "tool.py",
        "page.html",
        "feed.xml",
        "Cargo.lock",
        ".gitignore",
        ".env.example",
    ] {
        let file = project.join(name);
        std::fs::write(&file, "x").expect("write");
        assert!(check_openable(&file, folders).is_ok(), "{name} was refused");
    }

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn strip_verbatim_unwraps_local_and_network_paths() {
    // `canonicalize` on Windows returns `\\?\C:\…`, which the shell launcher
    // rejects.
    assert_eq!(
        strip_verbatim(Path::new(r"\\?\C:\work\note.md")),
        PathBuf::from(r"C:\work\note.md")
    );
    assert_eq!(
        strip_verbatim(Path::new(r"\\?\UNC\server\share\note.md")),
        PathBuf::from(r"\\server\share\note.md")
    );
    // A path without the prefix, and a name that merely contains `?`, stay.
    assert_eq!(
        strip_verbatim(Path::new(r"C:\work\note.md")),
        PathBuf::from(r"C:\work\note.md")
    );
    assert_eq!(
        strip_verbatim(Path::new("note?.md")),
        PathBuf::from("note?.md")
    );
}

#[test]
fn open_guard_accepts_a_markdown_file_inside_a_project_folder() {
    let (root, project) = scratch_project();
    let note = project.join("note.md");
    std::fs::write(&note, "# note").expect("note");
    let folders = std::slice::from_ref(&project);
    assert!(check_openable(&note, folders).is_ok());

    // Markdown references name paths relative to the project root, and the
    // process working directory is not that root in a packaged build.
    assert!(check_openable(Path::new("note.md"), folders).is_ok());
    assert!(check_openable(Path::new("./note.md"), folders).is_ok());
    let error = check_openable(Path::new("missing.md"), folders).expect_err("absent");
    assert!(error.to_string().contains("file not found"), "{error}");

    // A nested document is still inside the project folder.
    let nested = project.join("docs").join("deep.md");
    std::fs::create_dir_all(nested.parent().expect("parent")).expect("docs dir");
    std::fs::write(&nested, "# deep").expect("deep");
    assert!(check_openable(&nested, folders).is_ok());

    // A missing path fails with the not-found reason.
    let missing = project.join("gone.md");
    let error = check_openable(&missing, folders).expect_err("missing");
    assert!(error.to_string().contains("file not found"), "{error}");

    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn warm_spare_setting_round_trips() {
    let db = Db::open_in_memory().expect("db");
    let pool = pi_pool::PiPool::new();
    assert!(!db.pi_warm_spare_enabled().expect("off by default"));
    assert!(write_warm_spare(&db, &pool, true).expect("enable"));
    assert!(db.pi_warm_spare_enabled().expect("stored on"));
    assert!(!write_warm_spare(&db, &pool, false).expect("disable"));
    assert!(!db.pi_warm_spare_enabled().expect("stored off"));
    // Only `1`/`true` opt in: a hand-edited row cannot switch the spare on.
    db.set_setting(pi_pool::WARM_SPARE_SETTING, "yes")
        .expect("raw value");
    assert!(!db.pi_warm_spare_enabled().expect("only 1/true enable"));
}

fn test_skill(name: &str, instructions: &str) -> crate::models::Skill {
    crate::models::Skill {
        id: format!("skill-{name}"),
        slug: slash::slugify(name),
        name: name.to_string(),
        description: format!("{name} skill"),
        instructions: instructions.to_string(),
        scope: "project".into(),
        project_id: None,
        token_estimate: 10,
        enabled: true,
        path: None,
        modified_at: None,
    }
}

#[test]
fn skill_block_is_prepended_to_the_turn_prompt_not_the_system_addendum() {
    let addendum = String::from("## Project rules\nbe terse");
    let skills = vec![test_skill("Review", "Check every claim.")];
    let (block, user_args) = skill_turn("/skill:review src/lib.rs", &skills).expect("skill");
    assert_eq!(user_args, "src/lib.rs");
    assert_eq!(
        block,
        "## Activated skill: Review\nCheck every claim.\n\nsrc/lib.rs\n"
    );
    // The prompt the model sees is the block; the addendum stays untouched.
    let generated_prompt = format!("{block}{}", local_tools::analysis_prompt_suffix(&[]));
    assert!(generated_prompt.starts_with("## Activated skill: Review"));
    assert!(!addendum.contains("## Activated skill"), "{addendum}");

    // Without arguments the skill still asks to be applied.
    let (block, user_args) = skill_turn("/skill:review", &skills).expect("skill");
    assert_eq!(user_args, "Apply the \"Review\" skill to the current task.");
    assert!(block.ends_with(&format!("{user_args}\n")));
    // An unknown skill is not a skill turn: the text goes through as is.
    assert!(skill_turn("/skill:missing x", &skills).is_none());
    assert!(skill_turn("/skill:../review x", &skills).is_none());
}

#[test]
fn skill_turn_resolves_project_then_repo_then_global_by_slug() {
    let mut global = test_skill("Shared", "Global body.");
    global.scope = "global".into();
    global.slug = "shared".into();
    let mut project = test_skill("Shared", "Project body.");
    project.scope = "project".into();
    project.slug = "shared".into();
    let mut repo = test_skill("Shared", "Repo body.");
    repo.scope = "repo".into();
    repo.slug = "shared".into();
    let mut skills = vec![global.clone(), project.clone(), repo.clone()];

    let (block, _) = skill_turn("/skill:shared", &skills).expect("project wins");
    assert!(block.contains("Project body."), "{block}");

    skills[1].enabled = false;
    let (block, _) = skill_turn("/skill:shared", &skills).expect("repo second");
    assert!(block.contains("Repo body."), "{block}");

    skills[2].enabled = false;
    let (block, _) = skill_turn("/skill:shared", &skills).expect("global last");
    assert!(block.contains("Global body."), "{block}");

    // The slash name is the stored slug, not a slugified display name.
    let mut renamed = test_skill("Reviewer", "Body.");
    renamed.slug = "code-review".into();
    let (_, _) = skill_turn("/skill:code-review", &[renamed]).expect("slug wins");
}

#[test]
fn skill_turn_matches_stored_repo_slugs_without_revalidating() {
    // Discovery takes the folder name verbatim; `MySkill` and `a_b` are
    // discoverable repo slugs even though create() would reject them.
    let mut mixed = test_skill("MySkill", "Mixed-case repo body.");
    mixed.scope = "repo".into();
    mixed.slug = "MySkill".into();
    let mut underscored = test_skill("a_b", "Underscore repo body.");
    underscored.scope = "repo".into();
    underscored.slug = "a_b".into();
    let skills = vec![mixed, underscored];

    let (block, _) = skill_turn("/skill:MySkill go", &skills).expect("mixed-case repo slug");
    assert!(block.contains("Mixed-case repo body."), "{block}");
    let (block, _) = skill_turn("/skill:a_b go", &skills).expect("underscore repo slug");
    assert!(block.contains("Underscore repo body."), "{block}");
    assert!(
        skill_turn("/skill:myskill go", &skills).is_none(),
        "matching stays exact and case-sensitive"
    );
    assert!(
        skill_turn("/skill:a-b go", &skills).is_none(),
        "matching stays exact and case-sensitive"
    );
}

#[test]
fn no_project_skill_turn_resolves_an_enabled_global_skill() {
    let db = Db::open_in_memory().expect("db");
    let skill = crate::skills::create(
        db.config_dir(),
        "global",
        None,
        "global-one",
        "Global One",
        "Global desc",
        "Global body.",
    )
    .expect("create");
    assert!(
        resolve_skill_turn(&db, None, "/skill:global-one now")
            .expect("resolve")
            .is_none(),
        "a disabled global skill must not resolve"
    );
    db.set_global_skill_enabled(&skill.id, true)
        .expect("enable");

    let (block, args) = resolve_skill_turn(&db, None, "/skill:global-one now")
        .expect("resolve")
        .expect("enabled global skill");
    assert_eq!(args, "now");
    assert_eq!(
        block,
        "## Activated skill: Global One\nGlobal body.\n\nnow\n"
    );
    assert!(resolve_skill_turn(&db, None, "plain text")
        .expect("resolve")
        .is_none());

    let config = db.config_dir().to_path_buf();
    drop(db);
    let _ = std::fs::remove_dir_all(config);
}

fn insert_test_project(db: &Db, folder: &Path) -> crate::models::Project {
    db.insert_project(&CreateProjectInput {
        name: "Test".into(),
        description: String::new(),
        folders: vec![folder.display().to_string()],
        mcp_ids: Vec::new(),
    })
    .expect("project")
}

fn empty_project_update() -> UpdateProjectInput {
    serde_json::from_str("{}").expect("empty update input")
}

fn profile_connection(db: &Db, models: &[&str], default_model: &str) -> ModelConnection {
    db.upsert_model_connection(&ModelConnectionInput {
        id: None,
        name: "Profile".into(),
        provider: "ollama".into(),
        protocol: "openai-completions".into(),
        base_url: "http://127.0.0.1:11434/v1".into(),
        api_key: None,
        models: models.iter().map(|model| model.to_string()).collect(),
        default_model_id: Some(default_model.into()),
        context_window: Some(1_000_000),
    })
    .expect("connection")
}

#[test]
fn create_project_seeds_enabled_skills_from_the_global_defaults() {
    let db = Db::open_in_memory().expect("db");
    db.set_global_skill_enabled("global:default", true)
        .expect("enable default skill");

    let project = create_project_for(
        &db,
        CreateProjectInput {
            name: " Seeded ".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        },
    )
    .expect("project");
    assert_eq!(project.name, "Seeded");
    assert_eq!(
        project.enabled_skill_ids,
        vec!["global:default".to_string()]
    );

    db.set_global_skill_enabled("global:default", false)
        .expect("clear default skill");
    let unseeded = create_project_for(
        &db,
        CreateProjectInput {
            name: "Unseeded".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        },
    )
    .expect("unseeded project");
    assert!(unseeded.enabled_skill_ids.is_empty());

    assert!(create_project_for(
        &db,
        CreateProjectInput {
            name: "   ".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        },
    )
    .is_err());
}

#[test]
fn project_delete_storage_removes_only_the_owned_project_tree() {
    let db = Db::open_in_memory().expect("db");
    let project = insert_test_project(&db, Path::new("."));
    let config = db.config_dir().to_path_buf();
    let project_dir = config.join("projects").join(&project.id);
    std::fs::create_dir_all(project_dir.join("skills/review")).expect("project skill dir");
    std::fs::write(project_dir.join("skills/review/SKILL.md"), "# Review").expect("skill");
    std::fs::create_dir_all(project_dir.join("prompts")).expect("prompt dir");
    std::fs::write(project_dir.join("prompts/deploy.md"), "# Deploy").expect("prompt");
    let sibling = config.join("projects").join("keep-me");
    std::fs::create_dir_all(&sibling).expect("sibling");

    remove_project_storage(&config, &project.id);

    assert!(
        !project_dir.exists(),
        "the deleted project's skills and prompts must not survive on disk"
    );
    assert!(sibling.exists(), "unrelated project storage must stay");

    remove_project_storage(&config, "..");
    assert!(
        sibling.exists(),
        "an invalid id must not escape the projects root"
    );
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn create_session_resolves_project_defaults_then_global_defaults() {
    let db = Db::open_in_memory().expect("db");
    let connection = profile_connection(&db, &["project-model", "global-model"], "project-model");
    db.set_setting("active_model", &connection.id)
        .expect("active connection");
    db.set_setting("active_model_id", "global-model")
        .expect("active model");
    let project = insert_test_project(&db, Path::new("."));
    db.update_project(
        &project.id,
        &UpdateProjectInput {
            default_connection_id: Some(Some(connection.id.clone())),
            default_model_id: Some(Some("project-model".into())),
            default_thinking_level: Some(Some("high".into())),
            default_execution_mode: Some(Some("auto".into())),
            ..empty_project_update()
        },
    )
    .expect("project defaults");

    let session = create_session_for(
        &db,
        CreateSessionInput {
            title: None,
            connection_id: String::new(),
            model_id: String::new(),
            thinking_level: String::new(),
            execution_mode: String::new(),
            mcp_ids: None,
            project_id: Some(project.id.clone()),
        },
    )
    .expect("project defaults resolve");
    assert_eq!(session.connection_id, connection.id);
    assert_eq!(session.model_id, "project-model");
    assert_eq!(session.thinking_level, "high");
    assert_eq!(session.execution_mode, "auto");

    let plain = create_session_for(
        &db,
        CreateSessionInput {
            title: None,
            connection_id: String::new(),
            model_id: String::new(),
            thinking_level: String::new(),
            execution_mode: String::new(),
            mcp_ids: None,
            project_id: None,
        },
    )
    .expect("global defaults resolve");
    assert_eq!(plain.connection_id, connection.id);
    assert_eq!(
        plain.model_id, "global-model",
        "the active global model wins over the connection default"
    );
    assert_eq!(plain.thinking_level, "medium");
    assert_eq!(plain.execution_mode, "smart");

    let explicit = create_session_for(
        &db,
        CreateSessionInput {
            title: None,
            connection_id: connection.id.clone(),
            model_id: "global-model".into(),
            thinking_level: "low".into(),
            execution_mode: "manual".into(),
            mcp_ids: None,
            project_id: Some(project.id),
        },
    )
    .expect("explicit input wins");
    assert_eq!(explicit.model_id, "global-model");
    assert_eq!(explicit.thinking_level, "low");
    assert_eq!(explicit.execution_mode, "manual");
}

#[test]
fn create_session_copies_project_mcp_defaults_only_for_omitted_input() {
    let db = Db::open_in_memory().expect("db");
    let connection = profile_connection(&db, &["only-model"], "only-model");
    let project = db
        .insert_project(&CreateProjectInput {
            name: "MCP".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: vec!["mcp-one".into(), "mcp-two".into()],
        })
        .expect("project");
    let input = |mcp_ids: Option<Vec<String>>| CreateSessionInput {
        title: None,
        connection_id: connection.id.clone(),
        model_id: "only-model".into(),
        thinking_level: "medium".into(),
        execution_mode: "smart".into(),
        mcp_ids,
        project_id: Some(project.id.clone()),
    };

    let defaulted = create_session_for(&db, input(None)).expect("defaults");
    assert_eq!(
        defaulted.mcp_ids,
        vec!["mcp-one".to_string(), "mcp-two".to_string()],
        "a new chat with no initial selection inherits the project MCP defaults"
    );

    let explicit_empty = create_session_for(&db, input(Some(Vec::new()))).expect("explicit empty");
    assert!(
        explicit_empty.mcp_ids.is_empty(),
        "an explicit empty selection must not fall back to the project MCP defaults"
    );

    let explicit = create_session_for(&db, input(Some(vec!["mcp-two".into()]))).expect("explicit");
    assert_eq!(
        explicit.mcp_ids,
        vec!["mcp-two".to_string()],
        "an initial selection is stored verbatim"
    );
}

#[test]
fn empty_session_mcp_selection_spawns_no_project_servers() {
    let db = Db::open_in_memory().expect("db");
    let (project, session) =
        mcp_project_chat(&db, &["mcp-one", "mcp-two"], &["mcp-one", "mcp-two"], &[]);
    let baseline = baseline_tool_tokens(&db);

    let (_, _, runtime_tools) =
        fallback_prompt_components(&db, &session).expect("runtime estimate");
    assert_eq!(
        runtime_tools, baseline,
        "a stored empty selection must not fall back to project MCP at prompt time"
    );

    let preview = build_context_preview(
        &db,
        &ContextPreviewInput {
            connection_id: String::new(),
            model_id: String::new(),
            project_id: Some(project.id.clone()),
            mcp_ids: Vec::new(),
            execution_mode: "smart".into(),
        },
    )
    .expect("preview");
    assert_eq!(
        preview.usage.tools_tokens, baseline,
        "an empty explicit preview selection must name no MCP servers"
    );

    let context =
        customizations::build_session(&db, Some(&project), &session.mcp_ids).expect("context");
    assert!(
        context.breakdown.mcp_tools.items.is_empty(),
        "the context breakdown must have no MCP entries: {:?}",
        context.breakdown.mcp_tools.items
    );
}

#[test]
fn one_session_mcp_id_uses_only_that_server() {
    let db = Db::open_in_memory().expect("db");
    let (project, session) = mcp_project_chat(
        &db,
        &["mcp-one", "mcp-two"],
        &["mcp-one", "mcp-two"],
        &["mcp-one", "mcp-two"],
    );
    let baseline = baseline_tool_tokens(&db);
    let (_, _, both_tools) =
        fallback_prompt_components(&db, &session).expect("two-server estimate");
    assert!(both_tools > baseline);

    db.set_session_mcp(&session.id, &["mcp-one".to_string()])
        .expect("select one");
    let session = db.get_session(&session.id).expect("reload");
    let (_, _, one_tools) = fallback_prompt_components(&db, &session).expect("one estimate");
    assert!(
        one_tools > baseline && one_tools < both_tools,
        "the run must expose one server, not the two project defaults: {one_tools} vs {baseline}/{both_tools}"
    );

    let preview = build_context_preview(
        &db,
        &ContextPreviewInput {
            connection_id: String::new(),
            model_id: String::new(),
            project_id: Some(project.id.clone()),
            mcp_ids: vec!["mcp-one".into()],
            execution_mode: "smart".into(),
        },
    )
    .expect("preview");
    assert_eq!(preview.usage.tools_tokens, one_tools);

    let context =
        customizations::build_session(&db, Some(&project), &session.mcp_ids).expect("context");
    let labels: Vec<&str> = context
        .breakdown
        .mcp_tools
        .items
        .iter()
        .map(|item| item.label.as_str())
        .collect();
    assert_eq!(labels, vec!["mcp-one server"]);
}

#[test]
fn create_session_rejects_invalid_resolved_defaults() {
    let db = Db::open_in_memory().expect("db");
    let error = create_session_for(
        &db,
        CreateSessionInput {
            title: None,
            connection_id: String::new(),
            model_id: String::new(),
            thinking_level: String::new(),
            execution_mode: String::new(),
            mcp_ids: None,
            project_id: None,
        },
    )
    .expect_err("no connection");
    assert!(error.to_string().contains("No model connection"), "{error}");

    let connection = profile_connection(&db, &["only-model"], "only-model");
    let project = insert_test_project(&db, Path::new("."));
    db.update_project(
        &project.id,
        &UpdateProjectInput {
            default_connection_id: Some(Some(connection.id.clone())),
            default_model_id: Some(Some("missing-model".into())),
            default_thinking_level: Some(Some("high".into())),
            default_execution_mode: Some(Some("smart".into())),
            ..empty_project_update()
        },
    )
    .expect("invalid model default");

    let error = create_session_for(&db, create_session_input_for_project(&project.id))
        .expect_err("model must belong to the connection");
    assert!(
        error
            .to_string()
            .contains("Selected model is not part of this connection"),
        "{error}"
    );

    db.update_project(
        &project.id,
        &UpdateProjectInput {
            default_model_id: Some(None),
            default_thinking_level: Some(Some("ultra".into())),
            ..empty_project_update()
        },
    )
    .expect("invalid thinking default");
    let error = create_session_for(&db, create_session_input_for_project(&project.id))
        .expect_err("unknown thinking level");
    assert!(
        error.to_string().contains("Unknown thinking level"),
        "{error}"
    );

    db.update_project(
        &project.id,
        &UpdateProjectInput {
            default_thinking_level: Some(Some("high".into())),
            default_execution_mode: Some(Some("warp".into())),
            ..empty_project_update()
        },
    )
    .expect("invalid execution default");
    let error = create_session_for(&db, create_session_input_for_project(&project.id))
        .expect_err("unknown execution mode");
    assert!(
        error.to_string().contains("Unknown execution mode"),
        "{error}"
    );

    // Explicit input is validated for itself and is not overridden by a
    // broken project default.
    let explicit = create_session_for(
        &db,
        CreateSessionInput {
            title: None,
            connection_id: connection.id,
            model_id: "only-model".into(),
            thinking_level: "low".into(),
            execution_mode: "manual".into(),
            mcp_ids: None,
            project_id: Some(project.id),
        },
    )
    .expect("explicit values win");
    assert_eq!(explicit.thinking_level, "low");
    assert_eq!(explicit.execution_mode, "manual");
}

fn create_session_input_for_project(project_id: &str) -> CreateSessionInput {
    CreateSessionInput {
        title: None,
        connection_id: String::new(),
        model_id: String::new(),
        thinking_level: String::new(),
        execution_mode: String::new(),
        mcp_ids: None,
        project_id: Some(project_id.to_string()),
    }
}

/// An enabled MCP catalog entry plus a project naming `project_mcp_ids` and
/// a chat whose stored selection is `session_mcp_ids`.
fn mcp_project_chat(
    db: &Db,
    server_ids: &[&str],
    project_mcp_ids: &[&str],
    session_mcp_ids: &[&str],
) -> (crate::models::Project, Session) {
    for id in server_ids {
        db.upsert_mcp_server(&McpServerInput {
            id: Some((*id).into()),
            name: format!("{id} server"),
            transport: "stdio".into(),
            command: Some("node".into()),
            args: Vec::new(),
            url: None,
            env: serde_json::json!({}),
            headers: serde_json::json!({}),
            enabled: true,
            exposure: None,
        })
        .expect("server");
    }
    let project = db
        .insert_project(&CreateProjectInput {
            name: "MCP project".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: project_mcp_ids.iter().map(|id| id.to_string()).collect(),
        })
        .expect("project");
    let stored: Vec<String> = session_mcp_ids.iter().map(|id| id.to_string()).collect();
    let session = db
        .insert_session(&NewSession {
            title: "MCP chat",
            connection_id: "local",
            model_id: "test-model",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &stored,
            project_id: Some(&project.id),
        })
        .expect("session");
    (project, session)
}

/// Tool tokens of the same prompt machinery with no MCP servers at all.
fn baseline_tool_tokens(db: &Db) -> u64 {
    let empty_overrides = std::collections::BTreeMap::new();
    let policy = builtin::policy_for(db, &empty_overrides).expect("policy");
    let tools = pi_bridge::tools_for_mode("smart", &policy).expect("tools");
    let prompt = pi_bridge::build_system_text(&[], "", None, &policy, "smart", &tools, None);
    pi_bridge::estimate_prompt_components(&prompt, "").2
}

#[test]
fn toggle_global_skill_writes_a_json_array_and_lists_enabled() {
    let db = Db::open_in_memory().expect("db");
    let skill = crate::skills::create(
        db.config_dir(),
        "global",
        None,
        "review",
        "Review",
        "Checks",
        "Body.",
    )
    .expect("create");

    toggle_global_skill_for(&db, &skill.id, true).expect("enable");
    assert_eq!(
        db.get_setting("global_enabled_skill_ids")
            .expect("setting")
            .as_deref(),
        Some("[\"global:review\"]")
    );
    let listed = list_skills_for(&db, None).expect("list");
    assert!(
        listed
            .iter()
            .find(|item| item.id == "global:review")
            .expect("listed")
            .enabled
    );

    toggle_global_skill_for(&db, &skill.id, false).expect("disable");
    assert_eq!(
        db.get_setting("global_enabled_skill_ids")
            .expect("setting")
            .as_deref(),
        Some("[]")
    );
    assert!(toggle_global_skill_for(&db, "global:missing", true).is_err());

    let config = db.config_dir().to_path_buf();
    drop(db);
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn toggle_project_skill_accepts_only_discovered_ids() {
    let db = Db::open_in_memory().expect("db");
    let folder = std::env::temp_dir().join(format!("gh-toggle-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("folder");
    let project = insert_test_project(&db, &folder);
    let global = crate::skills::create(
        db.config_dir(),
        "global",
        None,
        "global-one",
        "Global One",
        "",
        "Global body.",
    )
    .expect("global");
    let repo_dir = folder.join(".g-harness/skills/repo-one");
    std::fs::create_dir_all(&repo_dir).expect("repo dir");
    std::fs::write(
        repo_dir.join("SKILL.md"),
        "---\nname: Repo One\n---\n\nRepo body.\n",
    )
    .expect("repo skill");
    let repo = crate::skills::discover(db.config_dir(), Some(&project))
        .into_iter()
        .find(|skill| skill.scope == "repo")
        .expect("repo skill");

    toggle_project_skill_for(&db, &project.id, &global.id, true).expect("global toggle");
    toggle_project_skill_for(&db, &project.id, &repo.id, true).expect("repo toggle");
    let enabled = db.project(&project.id).expect("project").enabled_skill_ids;
    assert!(enabled.contains(&global.id), "{enabled:?}");
    assert!(enabled.contains(&repo.id), "{enabled:?}");

    assert!(
        toggle_project_skill_for(&db, &project.id, "skill-file:C:/anywhere/SKILL.md", true)
            .is_err(),
        "a dead skill-file ID must never be accepted"
    );
    assert!(toggle_project_skill_for(&db, &project.id, "global:missing", true).is_err());
    assert!(toggle_project_skill_for(&db, "missing-project", &global.id, true).is_err());

    let config = db.config_dir().to_path_buf();
    drop(db);
    let _ = std::fs::remove_dir_all(folder);
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn fork_skill_disables_the_global_id_and_enables_the_project_copy() {
    let db = Db::open_in_memory().expect("db");
    let folder = std::env::temp_dir().join(format!("gh-fork-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("folder");
    let project = insert_test_project(&db, &folder);
    let global = crate::skills::create(
        db.config_dir(),
        "global",
        None,
        "review",
        "Review",
        "",
        "Body.",
    )
    .expect("global");
    toggle_project_skill_for(&db, &project.id, &global.id, true).expect("enable global");

    let forked = fork_skill_to_project_for(&db, &global.id, &project.id).expect("fork");
    assert_eq!(forked.id, format!("project:{}:review", project.id));
    assert!(forked.enabled);
    let enabled = db.project(&project.id).expect("project").enabled_skill_ids;
    assert!(!enabled.contains(&global.id), "{enabled:?}");
    assert!(enabled.contains(&forked.id), "{enabled:?}");

    let config = db.config_dir().to_path_buf();
    drop(db);
    let _ = std::fs::remove_dir_all(folder);
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn delete_skill_removes_the_id_from_enablement() {
    let db = Db::open_in_memory().expect("db");
    let folder = std::env::temp_dir().join(format!("gh-delete-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("folder");
    let project = insert_test_project(&db, &folder);
    let global = crate::skills::create(
        db.config_dir(),
        "global",
        None,
        "review",
        "Review",
        "",
        "Body.",
    )
    .expect("global");
    toggle_global_skill_for(&db, &global.id, true).expect("enable global");

    delete_skill_for(&db, &global.id).expect("delete global");
    assert_eq!(
        db.get_setting("global_enabled_skill_ids")
            .expect("setting")
            .as_deref(),
        Some("[]")
    );
    assert!(!db.config_dir().join("skills/review").exists());

    let local = crate::skills::create(
        db.config_dir(),
        "project",
        Some(&project.id),
        "local",
        "Local",
        "",
        "Body.",
    )
    .expect("project skill");
    toggle_project_skill_for(&db, &project.id, &local.id, true).expect("enable project");
    delete_skill_for(&db, &local.id).expect("delete project");
    assert!(db
        .project(&project.id)
        .expect("project")
        .enabled_skill_ids
        .is_empty());

    let config = db.config_dir().to_path_buf();
    drop(db);
    let _ = std::fs::remove_dir_all(folder);
    let _ = std::fs::remove_dir_all(config);
}

#[test]
fn learn_command_parses_focus_without_swallowing_similar_names() {
    assert_eq!(learn_focus("/learn"), Some(String::new()));
    assert_eq!(learn_focus(" /learn  be terse "), Some("be terse".into()));
    assert_eq!(learn_focus("/learned"), None);
    assert_eq!(learn_focus("/skills learn"), None);
}

#[test]
fn a_skill_turn_keeps_the_same_revision() {
    let addendum = String::from("## Project rules\nbe terse");
    let skills = vec![test_skill("Review", "Check every claim.")];
    let empty: [String; 0] = [];
    fn revision_inputs<'a>(rules: &'a str, empty: &'a [String]) -> pi_pool::RevisionInputs<'a> {
        pi_pool::RevisionInputs {
            connection_id: "conn-1",
            provider: "ollama",
            base_url: "http://127.0.0.1:11434/v1",
            protocol: "openai-completions",
            api_key: "",
            model_id: "test-model",
            thinking_level: "medium",
            execution_mode: "smart",
            goal: None,
            builtin_ids: empty,
            project_folders: empty,
            mcp_json: "",
            rules_text: rules,
            skills_fingerprint: "review|5|10|18",
            prompts_fingerprint: "review.md|C:/prompts/review.md|1",
        }
    }
    let before = pi_pool::config_revision(&revision_inputs(&addendum, &empty));
    let (_, _) = skill_turn("/skill:review fix it", &skills).expect("skill");
    let after = pi_pool::config_revision(&revision_inputs(&addendum, &empty));
    assert_eq!(
        before, after,
        "a skill turn must not change the spawn-time revision"
    );
    // The old behaviour injected the skill into `rules_text`; that is what
    // replaced the process twice per skill turn.
    let injected = format!("{addendum}\n\n## Activated skill: Review\nCheck every claim.\n");
    assert_ne!(
        before,
        pi_pool::config_revision(&revision_inputs(&injected, &empty)),
        "the test would not catch a regression if the revision ignored the addendum"
    );
}

/// A long-lived child, so a registered runtime is genuinely alive.
fn idle_runtime(session_id: &str) -> pi_pool::PiRuntime {
    use std::process::Stdio;
    #[cfg(windows)]
    let mut command = {
        let mut command = tokio::process::Command::new("cmd");
        command
            .arg("/C")
            .arg("ping")
            .arg("-n")
            .arg("30")
            .arg("127.0.0.1");
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = tokio::process::Command::new("sleep");
        command.arg("30");
        command
    };
    #[cfg(windows)]
    command.creation_flags(pi_pool::CREATE_NO_WINDOW);
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("spawn idle child");
    let stdin = child.stdin.take().expect("stdin");
    pi_pool::PiRuntime::new(
        child,
        stdin,
        pi_pool::ConfigRevision(1),
        std::path::PathBuf::from("C:/rt/pi/s1/sessions"),
        session_id.to_string(),
    )
}

#[test]
fn affected_sessions_follow_the_project_scope() {
    let db = Db::open_in_memory().expect("db");
    let project = db
        .insert_project(&CreateProjectInput {
            name: "Scope".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project");
    let in_project = db
        .insert_session(&NewSession {
            title: "In project",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: Some(&project.id),
        })
        .expect("session");
    let global = db
        .insert_session(&NewSession {
            title: "Global",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");
    let sessions = db.list_sessions(None, None).expect("sessions");

    let mut project_scoped = affected_session_ids(&sessions, Some(&project.id));
    project_scoped.sort();
    assert_eq!(project_scoped, vec![in_project.id.clone()]);
    let mut all = affected_session_ids(&sessions, None);
    all.sort();
    let mut expected = vec![in_project.id, global.id];
    expected.sort();
    assert_eq!(all, expected);
}

#[test]
fn connection_changes_target_only_sessions_on_that_connection() {
    let db = Db::open_in_memory().expect("db");
    let insert = |title: &str, connection_id: &str| {
        db.insert_session(&NewSession {
            title,
            connection_id,
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session")
    };
    let first = insert("First", "conn-a");
    let second = insert("Second", "conn-a");
    let other = insert("Other", "conn-b");
    let sessions = db.list_sessions(None, None).expect("sessions");

    let mut ids = affected_connection_session_ids(&sessions, "conn-a");
    ids.sort();
    let mut expected = vec![first.id, second.id];
    expected.sort();
    assert_eq!(ids, expected, "only sessions on the saved connection");
    assert!(!ids.contains(&other.id));
    assert!(affected_connection_session_ids(&sessions, "conn-missing").is_empty());
}

#[test]
fn invalidation_falls_back_to_live_sessions_when_the_list_fails() {
    // An unreadable session table must not leave warm processes on the old
    // configuration: every live chat is restarted instead.
    let ids = invalidation_session_ids(
        Err(AppError::Other("session list unavailable".into())),
        || vec!["live-a".to_string(), "live-b".to_string()],
        Some("project"),
    );
    assert_eq!(ids, vec!["live-a", "live-b"]);

    let db = Db::open_in_memory().expect("db");
    let project = db
        .insert_project(&CreateProjectInput {
            name: "Fallback".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project");
    let session = db
        .insert_session(&NewSession {
            title: "Listed",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: Some(&project.id),
        })
        .expect("session");
    let sessions = db.list_sessions(None, None).expect("sessions");
    let ids = invalidation_session_ids(
        Ok(sessions),
        || panic!("fallback must be lazy"),
        Some(&project.id),
    );
    assert_eq!(ids, vec![session.id]);
}

#[test]
fn invalidation_is_a_noop_without_live_sessions() {
    let db = Db::open_in_memory().expect("db");
    let project = db
        .insert_project(&CreateProjectInput {
            name: "Idle".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project");
    db.insert_session(&NewSession {
        title: "Idle",
        connection_id: "c",
        model_id: "m",
        thinking_level: "medium",
        execution_mode: "smart",
        mcp_ids: &[],
        project_id: Some(&project.id),
    })
    .expect("session");
    let state = test_state(db);
    let mut restarted = Vec::new();
    invalidate_live_context_sessions(&state, Some(&project.id), |id| {
        restarted.push(id.to_string())
    });
    invalidate_live_context_sessions(&state, None, |id| restarted.push(id.to_string()));
    assert!(restarted.is_empty(), "{restarted:?}");
}

#[tokio::test]
async fn invalidation_targets_only_live_sessions() {
    let db = Db::open_in_memory().expect("db");
    let project = db
        .insert_project(&CreateProjectInput {
            name: "Live".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project");
    let live = db
        .insert_session(&NewSession {
            title: "Live",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: Some(&project.id),
        })
        .expect("session");
    let cold = db
        .insert_session(&NewSession {
            title: "Cold",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: Some(&project.id),
        })
        .expect("session");
    let state = test_state(db);
    state.pool.register(&live.id, idle_runtime(&live.id));

    let mut restarted = Vec::new();
    invalidate_live_context_sessions(&state, Some(&project.id), |id| {
        restarted.push(id.to_string())
    });
    assert_eq!(restarted, vec![live.id.clone()]);
    assert!(!state.pool.is_alive(&cold.id));

    state.pool.drop_session(&live.id);
}

#[test]
fn session_mcp_selection_does_not_fall_back_to_project_defaults() {
    let db = Db::open_in_memory().expect("db");
    let server = db
        .upsert_mcp_server(&McpServerInput {
            id: Some("srv-project".into()),
            name: "AcmeUniqueMcpServer".into(),
            transport: "stdio".into(),
            command: Some("echo".into()),
            args: vec![],
            url: None,
            env: serde_json::json!({}),
            headers: serde_json::json!({}),
            enabled: true,
            exposure: None,
        })
        .expect("server");
    let project = db
        .insert_project(&CreateProjectInput {
            name: "With MCP".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: vec![server.id.clone()],
        })
        .expect("project");
    // An explicitly empty session mcp_ids list must stay empty even when
    // the parent project enables a default MCP server.
    let session = db
        .insert_session(&NewSession {
            title: "No MCP",
            connection_id: "c",
            model_id: "m",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: Some(&project.id),
        })
        .expect("session");
    assert!(session.mcp_ids.is_empty());
    let active = mcp_registry::active_servers(&db, &session.mcp_ids).expect("active");
    assert!(active.is_empty());
    let snapshot =
        customizations::build_session(&db, Some(&project), &session.mcp_ids).expect("snapshot");
    assert!(snapshot.breakdown.mcp_tools.items.is_empty());
    assert!(!snapshot.system_prompt.contains(&server.name));
}

/// The ordering is enforced once here: a failed audit cannot skip the
/// restart because the invalidation closure runs first and the audit error
/// is swallowed.
#[test]
fn invalidation_runs_before_a_failed_audit() {
    let order = std::cell::RefCell::new(Vec::new());
    invalidate_then_audit(
        || order.borrow_mut().push("invalidate"),
        || {
            order.borrow_mut().push("audit");
            Err(AppError::Other("audit store unavailable".into()))
        },
    );
    assert_eq!(*order.borrow(), ["invalidate", "audit"]);
}

#[tokio::test]
async fn compact_is_rejected_while_a_turn_is_streaming() {
    let db = Db::open_in_memory().expect("db");
    let session = local_session(&db);
    let before = db.message_count(&session.id).expect("count");
    let state = test_state(db);
    state.pool.register(&session.id, idle_runtime(&session.id));
    assert!(ensure_not_busy(&state.pool, &session.id).is_ok());

    // `/compact` checks busy before `bridge.cancel` and before any insert:
    // a rejected request must leave SQLite untouched.
    state.pool.mark_busy(&session.id, "assistant-1");
    let error = ensure_not_busy(&state.pool, &session.id).expect_err("busy");
    assert!(error.to_string().contains("busy in session"), "{error}");
    assert!(
        error.to_string().contains("turn is still streaming"),
        "the error names the reason: {error}"
    );
    assert_eq!(
        state.db.message_count(&session.id).expect("count"),
        before,
        "a rejected compact writes no rows"
    );

    state.pool.mark_settled(&session.id, "assistant-1");
    assert!(ensure_not_busy(&state.pool, &session.id).is_ok());
    state.pool.drop_session(&session.id);
}

#[test]
fn compact_without_a_session_requires_an_existing_context() {
    let db = Db::open_in_memory().expect("db");
    let session = local_session(&db);
    assert_eq!(db.message_count(&session.id).expect("count"), 0);
    let state = test_state(db);
    let plan = bootstrap_for_session(&state, &session.id).expect("bootstrap");
    assert!(matches!(plan, pi_pool::Bootstrap::Create { .. }));
}

#[test]
fn a_new_chat_bootstraps_even_after_its_first_rows_are_written() {
    let db = Db::open_in_memory().expect("db");
    let session = local_session(&db);
    db.insert_message(&session.id, "user", "hello", None, &[], "done")
        .expect("user row");
    let assistant = db
        .insert_message(&session.id, "assistant", "", None, &[], "streaming")
        .expect("assistant row");
    assert_eq!(db.message_count(&session.id).expect("count"), 2);

    let plan = pi_pool::bootstrap_plan(
        &std::path::PathBuf::from("C:/rt"),
        &session.id,
        None,
        db.has_settled_turn(&session.id).expect("settled"),
    )
    .expect("a first turn must create a session");
    assert!(matches!(plan, pi_pool::Bootstrap::Create { .. }));

    // The regression guard: once a turn really settled, the same chat
    // without a session file is history loss and must be refused.
    db.update_message(
        &assistant.id,
        MessageWrite {
            content: "answer",
            thinking: None,
            status: "done",
            timeline: &[],
        },
    )
    .expect("settle the row");
    let error = pi_pool::bootstrap_plan(
        &std::path::PathBuf::from("C:/rt"),
        &session.id,
        None,
        db.has_settled_turn(&session.id).expect("settled"),
    )
    .expect_err("settled history cannot restart silently");
    assert!(error.to_string().contains("start a new chat"), "{error}");
}

#[test]
fn compact_is_refused_for_a_legacy_session_without_history_file() {
    let db = Db::open_in_memory().expect("db");
    let session = local_session(&db);
    db.insert_message(&session.id, "user", "hello", None, &[], "done")
        .expect("message");
    db.insert_message(&session.id, "assistant", "answer", None, &[], "done")
        .expect("assistant message");
    assert_eq!(db.message_count(&session.id).expect("count"), 2);
    assert_eq!(db.pi_session_path(&session.id).expect("path"), None);
    let state = test_state(db);
    let error = bootstrap_for_session(&state, &session.id).expect_err("legacy");
    assert!(error.to_string().contains("start a new chat"), "{error}");
}

#[test]
fn context_stats_fall_back_to_a_prompt_estimate() {
    let db = Db::open_in_memory().expect("db");
    let connection = db
        .upsert_model_connection(&ModelConnectionInput {
            id: None,
            name: "Local".into(),
            provider: "ollama".into(),
            protocol: "openai-completions".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            api_key: None,
            models: vec!["test-model".into()],
            default_model_id: Some("test-model".into()),
            context_window: Some(1_000_000),
        })
        .expect("connection");
    let session = db
        .insert_session(&NewSession {
            title: "Context",
            connection_id: &connection.id,
            model_id: "test-model",
            thinking_level: "medium",
            execution_mode: "smart",
            mcp_ids: &[],
            project_id: None,
        })
        .expect("session");
    db.insert_message(&session.id, "user", "hello world", None, &[], "done")
        .expect("message");

    let stats = build_context_stats(&db, &session.id).expect("stats");
    assert!(stats.estimated);
    assert_eq!(stats.context_window, Some(1_000_000));
    assert!(stats.used_tokens > 0);
    assert!(stats.segments.iter().any(|segment| segment.key == "free"));
    assert_eq!(stats.top_items.len(), 1);
}

#[test]
fn context_preview_works_before_a_session_exists() {
    let db = Db::open_in_memory().expect("db");
    let connection = db
        .upsert_model_connection(&ModelConnectionInput {
            id: None,
            name: "Local".into(),
            provider: "ollama".into(),
            protocol: "openai-completions".into(),
            base_url: "http://127.0.0.1:11434/v1".into(),
            api_key: None,
            models: vec!["test-model".into()],
            default_model_id: Some("test-model".into()),
            context_window: Some(1_000_000),
        })
        .expect("connection");

    let stats = build_context_preview(
        &db,
        &ContextPreviewInput {
            connection_id: connection.id,
            model_id: "test-model".into(),
            project_id: None,
            mcp_ids: Vec::new(),
            execution_mode: "smart".into(),
        },
    )
    .expect("preview");
    assert_eq!(stats.session_id, "preview");
    assert!(stats.estimated);
    assert!(stats.used_tokens > 0);
    assert_eq!(stats.context_window, Some(1_000_000));
    assert!(stats.top_items.is_empty());
    assert!(stats.segments.iter().any(|segment| segment.key == "free"));
}

#[test]
fn context_preview_shows_base_prompt_without_a_model() {
    let db = Db::open_in_memory().expect("db");
    let stats = build_context_preview(
        &db,
        &ContextPreviewInput {
            connection_id: String::new(),
            model_id: String::new(),
            project_id: None,
            mcp_ids: Vec::new(),
            execution_mode: "smart".into(),
        },
    )
    .expect("preview");
    assert!(stats.estimated);
    assert!(stats.used_tokens > 0);
    assert_eq!(stats.context_window, None);
    assert!(!stats.segments.iter().any(|segment| segment.key == "free"));
}

#[test]
fn import_mcp_json_appends_managed_enabled_servers() {
    let db = Db::open_in_memory().expect("db");
    let project = db
        .insert_project(&CreateProjectInput {
            name: "Import".into(),
            description: String::new(),
            folders: Vec::new(),
            mcp_ids: Vec::new(),
        })
        .expect("project");
    let session = local_session(&db);
    let json = r#"{"mcpServers":{"alpha":{"command":"node","args":["a.js"]},"beta":{"url":"https://example.test/mcp"}}}"#;

    let first = import_mcp_json_for(&db, json).expect("first import");
    assert_eq!(first.len(), 2, "{first:#?}");
    assert!(first.iter().all(|server| server.id.starts_with("mcp-")));
    assert!(first.iter().all(|server| server.enabled));
    assert!(first
        .iter()
        .all(|server| server.category.as_deref() == Some("managed")));
    let first_ids: Vec<String> = first.iter().map(|server| server.id.clone()).collect();

    let second = import_mcp_json_for(&db, json).expect("second import");
    assert_eq!(second.len(), 2);
    for server in &second {
        assert!(!first_ids.contains(&server.id), "reused id {}", server.id);
        assert!(server.enabled);
        assert_eq!(server.category.as_deref(), Some("managed"));
    }

    let all = db.mcp_servers().expect("servers");
    assert_eq!(all.len(), 4);
    assert!(all
        .iter()
        .all(|server| server.enabled && server.category.as_deref() == Some("managed")));
    assert!(
        first_ids
            .iter()
            .all(|id| all.iter().any(|server| &server.id == id)),
        "the first import must not be replaced"
    );

    assert!(db.project(&project.id).expect("project").mcp_ids.is_empty());
    assert!(db
        .get_session(&session.id)
        .expect("session")
        .mcp_ids
        .is_empty());
}

#[test]
fn import_mcp_json_rejects_malformed_and_accepts_an_empty_map() {
    let db = Db::open_in_memory().expect("db");
    assert!(import_mcp_json_for(&db, "{").is_err());
    assert!(db.mcp_servers().expect("servers").is_empty());

    let imported = import_mcp_json_for(&db, r#"{"mcpServers":{}}"#).expect("empty import");
    assert!(imported.is_empty());
    assert!(db.mcp_servers().expect("servers").is_empty());

    let error = import_mcp_json_for(&db, r#"{"mcpServers":{"broken":{"description":"x"}}}"#)
        .expect_err("no transport");
    assert!(error.to_string().contains("broken"), "{error}");
    assert!(db.mcp_servers().expect("servers").is_empty());
}

#[test]
fn resolve_role_model_handles_unset_valid_and_deleted_connections() {
    let db = Db::open_in_memory().expect("db");
    let conn = db
        .upsert_model_connection(&ModelConnectionInput {
            id: None,
            name: "Fast Conn".into(),
            provider: "custom".into(),
            protocol: "openai-completions".into(),
            base_url: "http://127.0.0.1:8080/v1".into(),
            api_key: Some("k".into()),
            models: vec!["fast-1".into(), "fast-2".into()],
            default_model_id: Some("fast-1".into()),
            context_window: None,
        })
        .expect("insert conn");

    // Unset -> falls back to session connection/model
    assert_eq!(
        resolve_role_model(&db, "fast_model", "sess-conn", "sess-model").unwrap(),
        ("sess-conn".to_string(), "sess-model".to_string())
    );

    // Valid conn::model
    save_role_model_spec(
        &db,
        "fast_model",
        "fast_model_updated",
        &format!("{}::fast-2", conn.id),
    )
    .expect("save fast model");
    assert_eq!(
        resolve_role_model(&db, "fast_model", "sess-conn", "sess-model").unwrap(),
        (conn.id.clone(), "fast-2".to_string())
    );

    // Deleted connection -> cleanly falls back to session connection/model
    db.delete_model_connection(&conn.id).expect("delete conn");
    assert_eq!(
        resolve_role_model(&db, "fast_model", "sess-conn", "sess-model").unwrap(),
        ("sess-conn".to_string(), "sess-model".to_string())
    );
}
