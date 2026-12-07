use std::path::Path;

use tauri::{AppHandle, Emitter, State};

use crate::builtin;
use crate::customizations;
use crate::error::AppError;
use crate::local_tools;
use crate::masking;
use crate::mcp_registry;
use crate::models::*;
use crate::pi_bridge::{self, GenerationContext};
use crate::pi_pool;
use crate::slash;
use crate::AppState;

#[tauri::command]
pub fn get_bootstrap(state: State<'_, AppState>) -> Result<Bootstrap, AppError> {
    let projects = state.db.projects()?;
    let folders: Vec<String> = projects
        .iter()
        .flat_map(|project| project.folders.iter().cloned())
        .collect();
    // Sync the MCP catalog from real on-disk configs before reading the list.
    mcp_registry::sync_external(&state.db, &folders)?;
    let servers = state.db.mcp_servers()?;
    let sessions = state.db.list_sessions(None, None)?;
    let templates = state.db.templates()?;
    let skills = crate::skills::discover_all(&projects);
    let model_connections = state.db.model_connections()?;
    let active_connection_id = state
        .db
        .active_connection_id()?
        .or_else(|| {
            model_connections
                .first()
                .map(|connection| connection.id.clone())
        })
        .unwrap_or_default();
    let active_connection = model_connections
        .iter()
        .find(|connection| connection.id == active_connection_id);
    let active_model_id = state
        .db
        .get_setting("active_model_id")?
        .filter(|model| {
            active_connection
                .map(|connection| connection.models.iter().any(|item| item == model))
                .unwrap_or(false)
        })
        .or_else(|| active_connection.and_then(|connection| connection.default_model_id.clone()))
        .or_else(|| active_connection.and_then(|connection| connection.models.first().cloned()))
        .unwrap_or_default();
    let btw_model_id = state
        .db
        .get_setting("btw_model")?
        .filter(|id| {
            model_connections
                .iter()
                .any(|connection| &connection.id == id)
        })
        .unwrap_or_default();
    let truncate_head_lines = state
        .db
        .get_setting("truncate_head_lines")?
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(80);
    let truncate_tail_lines = state
        .db
        .get_setting("truncate_tail_lines")?
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(120);
    let user_name = state
        .db
        .get_setting("user_name")?
        .unwrap_or_else(|| "User".into());
    let user_role = state
        .db
        .get_setting("user_role")?
        .unwrap_or_else(|| "Local profile".into());

    Ok(Bootstrap {
        sessions,
        templates,
        mcp_servers: servers,
        builtin_tools: builtin::list(&state.db)?,
        model_connections,
        pi: pi_bridge::detect_status_for(&state.db, &active_connection_id),
        active_connection_id,
        active_model_id,
        btw_model_id,
        truncate_head_lines,
        truncate_tail_lines,
        user_name,
        user_role,
        projects,
        skills,
        db_path: state.config_dir.join("g-harness.db").display().to_string(),
    })
}

#[tauri::command]
pub fn list_sessions(
    state: State<'_, AppState>,
    query: Option<String>,
    mcp: Option<String>,
) -> Result<Vec<Session>, AppError> {
    state.db.list_sessions(query.as_deref(), mcp.as_deref())
}

#[tauri::command]
pub fn get_messages(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<ChatMessage>, AppError> {
    state.db.messages(&session_id)
}

/// Current context composition for the session, based on the last real pi usage.
#[tauri::command]
pub fn get_session_context_stats(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<ContextStats, AppError> {
    build_context_stats(&state.db, &session_id)
}

/// Prompt weight before a session exists, so the composer always has context data.
#[tauri::command]
pub fn get_context_preview(
    state: State<'_, AppState>,
    input: ContextPreviewInput,
) -> Result<ContextStats, AppError> {
    build_context_preview(&state.db, &input)
}

/// How this chat's pi session has to be (re)opened. A chat with history but no
/// reachable session file cannot be resumed and must not be silently restarted.
fn bootstrap_for_session(
    state: &AppState,
    session_id: &str,
) -> Result<pi_pool::Bootstrap, AppError> {
    pi_pool::bootstrap_plan(
        &state.runtime_dir,
        session_id,
        state.db.pi_session_path(session_id)?.as_deref(),
        state.db.message_count(session_id)?,
    )
}

/// Manual `/compact`: forwards pi's native command to the pooled process,
/// waking it first when the chat has no live process.
#[tauri::command]
pub async fn compact_session_context(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), AppError> {
    let db = state.db.clone();
    bootstrap_for_session(&state, &session_id)?;
    state.bridge.compact(&session_id, &db, &app).await?;
    let _ = db.log_audit(Some(&session_id), None, "context_compaction_requested", "");
    Ok(())
}

#[tauri::command]
pub fn create_session(
    state: State<'_, AppState>,
    input: CreateSessionInput,
) -> Result<Session, AppError> {
    let connection = state.db.model_connection(&input.connection_id)?;
    if !connection
        .models
        .iter()
        .any(|model| model == &input.model_id)
    {
        return Err(AppError::Other(
            "Selected model is not part of this connection".into(),
        ));
    }
    if !THINKING_LEVELS.contains(&input.thinking_level.as_str()) {
        return Err(AppError::Other("Unknown thinking level".into()));
    }
    if !EXECUTION_MODES.contains(&input.execution_mode.as_str()) {
        return Err(AppError::Other("Unknown execution mode".into()));
    }

    let project = match input.project_id.as_deref() {
        Some(project_id) => Some(state.db.project(project_id)?),
        None => None,
    };

    let mut mcp_ids = input.mcp_ids;
    if mcp_ids.is_empty() {
        if let Some(project) = &project {
            mcp_ids = project.mcp_ids.clone();
        }
    }

    let title = input
        .title
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| "New chat".to_string());
    let session = state.db.insert_session(&crate::db::NewSession {
        title: &title,
        connection_id: &input.connection_id,
        model_id: &input.model_id,
        thinking_level: &input.thinking_level,
        execution_mode: &input.execution_mode,
        mcp_ids: &mcp_ids,
        project_id: project.as_ref().map(|project| project.id.as_str()),
    })?;
    let _ = state.db.log_audit(
        Some(&session.id),
        project.as_ref().map(|project| project.id.as_str()),
        "session_created",
        &serde_json::json!({
            "connection": input.connection_id,
            "model": input.model_id,
            "thinking": input.thinking_level,
            "execution": input.execution_mode,
            "mcp": mcp_ids
        })
        .to_string(),
    );
    Ok(session)
}

#[tauri::command]
pub fn toggle_pin(
    state: State<'_, AppState>,
    session_id: String,
    pinned: bool,
) -> Result<(), AppError> {
    state.db.set_pinned(&session_id, pinned)
}

#[tauri::command]
pub fn delete_session(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), AppError> {
    // A spare belongs to a working directory, not to a chat. Deleting this chat
    // must only retire the spare it prepared; a spare another chat in the same
    // folder can adopt stays. A chat without a project runs in its own fallback
    // workspace, so that directory can only hold this chat's spare.
    let working_dir = state
        .db
        .get_session(&session_id)
        .ok()
        .and_then(|session| session.project_id)
        .and_then(|project_id| customizations::build(&state.db, &project_id).ok())
        .and_then(|snapshot| snapshot.working_dir);

    // A turn may still be streaming on the process about to die; close it first
    // so neither the UI nor SQLite is left with a message that never finishes.
    state.bridge.abandon_turn(
        &app,
        &state.db,
        &state.pool,
        &session_id,
        "the chat was deleted",
    );
    state.bridge.clear(&session_id);
    state.pool.drop_session(&session_id);
    if let Some(dir) = working_dir.as_deref() {
        state.pool.drop_spare_for(dir);
    } else {
        // A project-less chat runs in its own fallback workspace, so a spare
        // keyed to that directory can only belong to this chat.
        let dir = state
            .runtime_dir
            .join("pi")
            .join(pi_pool::safe_session_key(&session_id))
            .join("workspace");
        state.pool.drop_spare_for(&dir);
    }

    state.db.delete_session(&session_id)?;

    // pi session files live outside SQLite; remove this chat's runtime dir only
    // after the row is gone, so a failed delete leaves the history recoverable.
    let dir = state
        .runtime_dir
        .join("pi")
        .join(pi_pool::safe_session_key(&session_id));
    if dir.exists() {
        if let Err(err) = std::fs::remove_dir_all(&dir) {
            eprintln!(
                "[g-harness] runtime dir {} was not removed: {err}",
                dir.display()
            );
        }
    }
    Ok(())
}

#[tauri::command]
pub fn set_session_model(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    connection_id: String,
    model_id: String,
) -> Result<(), AppError> {
    let connection = state.db.model_connection(&connection_id)?;
    if !connection.models.iter().any(|model| model == &model_id) {
        return Err(AppError::Other(
            "Selected model is not part of this connection".into(),
        ));
    }
    let current = state.db.get_session(&session_id)?;
    // The model is baked into the spawn-time configuration; a changed one is a
    // new revision, so the warm process can no longer serve this chat.
    if current.connection_id != connection_id || current.model_id != model_id {
        state.bridge.abandon_turn(
            &app,
            &state.db,
            &state.pool,
            &session_id,
            "the model was switched",
        );
        state.pool.drop_session(&session_id);
        state.pool.drop_spare();
    }
    state
        .db
        .set_session_model_selection(&session_id, &connection_id, &model_id)
}

#[tauri::command]
pub fn set_session_thinking(
    state: State<'_, AppState>,
    session_id: String,
    level: String,
) -> Result<(), AppError> {
    if !THINKING_LEVELS.contains(&level.as_str()) {
        return Err(AppError::Other("Unknown thinking level".into()));
    }
    state.db.set_session_thinking(&session_id, &level)
}

#[tauri::command]
pub fn set_session_execution_mode(
    state: State<'_, AppState>,
    session_id: String,
    mode: String,
) -> Result<(), AppError> {
    if !EXECUTION_MODES.contains(&mode.as_str()) {
        return Err(AppError::Other("Unknown execution mode".into()));
    }
    state.db.set_session_execution_mode(&session_id, &mode)
}

#[tauri::command]
pub fn set_default_model(
    state: State<'_, AppState>,
    connection_id: String,
    model_id: String,
) -> Result<(), AppError> {
    let connection = state.db.model_connection(&connection_id)?;
    if !connection.models.iter().any(|model| model == &model_id) {
        return Err(AppError::Other(
            "Selected model is not part of this connection".into(),
        ));
    }
    state.db.set_setting("active_model", &connection_id)?;
    state.db.set_setting("active_model_id", &model_id)
}

#[tauri::command]
pub fn set_session_mcp(
    state: State<'_, AppState>,
    session_id: String,
    mcp_ids: Vec<String>,
) -> Result<(), AppError> {
    state.db.set_session_mcp(&session_id, &mcp_ids)
}

#[tauri::command]
pub fn move_session_to_project(
    state: State<'_, AppState>,
    session_id: String,
    project_id: Option<String>,
) -> Result<(), AppError> {
    if let Some(project_id) = &project_id {
        let _ = state.db.project(project_id)?;
    }
    state
        .db
        .set_session_project(&session_id, project_id.as_deref())?;
    state.db.log_audit(
        Some(&session_id),
        project_id.as_deref(),
        "session_moved",
        "",
    )
}

#[tauri::command]
pub fn create_project(
    state: State<'_, AppState>,
    input: CreateProjectInput,
) -> Result<Project, AppError> {
    if input.name.trim().is_empty() {
        return Err(AppError::Other("Project name cannot be empty".into()));
    }
    let folders = validate_folders(&input.folders)?;
    let project = state.db.insert_project(&CreateProjectInput {
        name: input.name.trim().to_string(),
        description: input.description,
        folders,
        mcp_ids: input.mcp_ids,
    })?;
    state
        .db
        .log_audit(None, Some(&project.id), "project_created", &project.name)?;
    Ok(project)
}

#[tauri::command]
pub fn update_project(
    state: State<'_, AppState>,
    project_id: String,
    input: UpdateProjectInput,
) -> Result<Project, AppError> {
    let project = state.db.update_project(&project_id, &input)?;
    state.db.log_audit(
        None,
        Some(&project.id),
        "project_updated",
        &serde_json::json!({
            "rulesChars": project.rules_markdown.chars().count(),
            "rulesBudget": project.rules_token_budget,
            "customizationsBudget": project.customizations_token_budget
        })
        .to_string(),
    )?;
    Ok(project)
}

#[tauri::command]
pub fn delete_project(state: State<'_, AppState>, project_id: String) -> Result<(), AppError> {
    state.db.delete_project(&project_id)?;
    state
        .db
        .log_audit(None, None, "project_deleted", &project_id)
}

#[tauri::command]
pub fn add_project_folder(
    state: State<'_, AppState>,
    project_id: String,
    folder_path: String,
) -> Result<Project, AppError> {
    let folder = normalize_folder(&folder_path)?;
    let project = state.db.add_project_folder(&project_id, &folder)?;
    state
        .db
        .log_audit(None, Some(&project_id), "folder_added", &folder)?;
    Ok(project)
}

#[tauri::command]
pub fn remove_project_folder(
    state: State<'_, AppState>,
    project_id: String,
    folder_path: String,
) -> Result<Project, AppError> {
    state.db.remove_project_folder(&project_id, &folder_path)
}

#[tauri::command]
pub fn get_project_customizations(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<ProjectContextBreakdown, AppError> {
    Ok(customizations::build(&state.db, &project_id)?.breakdown)
}

#[tauri::command]
pub fn list_skills(state: State<'_, AppState>, project_id: String) -> Result<Vec<Skill>, AppError> {
    let project = state.db.project(&project_id)?;
    Ok(crate::skills::discover(Some(&project)))
}

#[tauri::command]
pub fn list_all_skills(state: State<'_, AppState>) -> Result<Vec<Skill>, AppError> {
    let projects = state.db.projects()?;
    Ok(crate::skills::discover_all(&projects))
}

#[tauri::command]
pub fn toggle_project_skill(
    state: State<'_, AppState>,
    project_id: String,
    skill_id: String,
    enabled: bool,
) -> Result<(), AppError> {
    let project = state.db.project(&project_id)?;
    let known = crate::skills::discover(Some(&project));
    if !known.iter().any(|skill| skill.id == skill_id) {
        return Err(AppError::denied(format!(
            "Skill {skill_id} was not found on disk"
        )));
    }
    state
        .db
        .toggle_project_skill(&project_id, &skill_id, enabled)
}

#[tauri::command]
pub fn create_project_skill(
    state: State<'_, AppState>,
    input: CreateSkillInput,
) -> Result<Skill, AppError> {
    if input.name.trim().is_empty() || input.instructions.trim().is_empty() {
        return Err(AppError::Other(
            "Project skill name and instructions are required".into(),
        ));
    }
    let project = state.db.project(&input.project_id)?;
    let skill = crate::skills::create_project_skill(
        &project,
        input.name.trim(),
        input.description.trim(),
        input.instructions.trim(),
    )?;
    state
        .db
        .toggle_project_skill(&input.project_id, &skill.id, true)?;
    state
        .db
        .log_audit(None, Some(&input.project_id), "skill_created", &skill.name)?;
    let project = state.db.project(&input.project_id)?;
    crate::skills::discover(Some(&project))
        .into_iter()
        .find(|item| item.id == skill.id)
        .ok_or_else(|| AppError::Other("Skill was not found after writing to disk".into()))
}

#[tauri::command]
pub fn list_audit_events(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<AuditEvent>, AppError> {
    state.db.audit_events(limit.unwrap_or(200).min(1000))
}

#[tauri::command]
pub fn set_mcp_enabled(
    state: State<'_, AppState>,
    server_id: String,
    enabled: bool,
) -> Result<(), AppError> {
    state.db.set_mcp_enabled(&server_id, enabled)
}

#[tauri::command]
pub async fn mcp_healthcheck(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<McpServer, AppError> {
    let db = state.db.clone();
    mcp_registry::healthcheck(&db, &server_id).await
}

#[tauri::command]
pub fn upsert_mcp_server(
    state: State<'_, AppState>,
    input: McpServerInput,
) -> Result<McpServer, AppError> {
    let server = state.db.upsert_mcp_server(&input)?;
    state.db.log_audit(None, None, "mcp_saved", &server.id)?;
    Ok(server)
}

#[tauri::command]
pub fn delete_mcp_server(state: State<'_, AppState>, server_id: String) -> Result<(), AppError> {
    state.db.delete_mcp_server(&server_id)?;
    state.db.log_audit(None, None, "mcp_deleted", &server_id)
}

#[tauri::command]
pub fn set_builtin_tool_enabled(
    state: State<'_, AppState>,
    tool_id: String,
    enabled: bool,
) -> Result<(), AppError> {
    builtin::set_enabled(&state.db, &tool_id, enabled)?;
    state
        .db
        .log_audit(None, None, "builtin_tool", &format!("{tool_id}: {enabled}"))
}

#[tauri::command]
pub fn get_pi_status(state: State<'_, AppState>) -> Result<PiStatus, AppError> {
    let connection_id = state.db.active_connection_id()?.unwrap_or_default();
    Ok(pi_bridge::detect_status_for(&state.db, &connection_id))
}

#[tauri::command]
pub fn set_btw_model(state: State<'_, AppState>, model_id: String) -> Result<(), AppError> {
    let model_id = model_id.trim();
    if !model_id.is_empty() && state.db.model_connection(model_id).is_err() {
        return Err(AppError::Other("Model connection not found".into()));
    }
    state.db.set_setting("btw_model", model_id)?;
    state
        .db
        .log_audit(None, None, "btw_model_updated", model_id)
}

#[tauri::command]
pub fn set_truncation(
    state: State<'_, AppState>,
    head_lines: u32,
    tail_lines: u32,
) -> Result<(), AppError> {
    if !(1..=500).contains(&head_lines) || !(1..=500).contains(&tail_lines) {
        return Err(AppError::Other(
            "Head and tail line limits must be between 1 and 500".into(),
        ));
    }
    state
        .db
        .set_setting("truncate_head_lines", &head_lines.to_string())?;
    state
        .db
        .set_setting("truncate_tail_lines", &tail_lines.to_string())?;
    state.db.log_audit(
        None,
        None,
        "truncation_updated",
        &format!("{head_lines}/{tail_lines}"),
    )
}

#[tauri::command]
pub fn upsert_model_connection(
    state: State<'_, AppState>,
    input: ModelConnectionInput,
) -> Result<ModelConnection, AppError> {
    let connection = state.db.upsert_model_connection(&input)?;
    state
        .db
        .log_audit(None, None, "model_connection_saved", &connection.id)?;
    Ok(connection)
}

#[tauri::command]
pub fn delete_model_connection(
    state: State<'_, AppState>,
    connection_id: String,
) -> Result<(), AppError> {
    state.db.delete_model_connection(&connection_id)?;
    state
        .db
        .log_audit(None, None, "model_connection_deleted", &connection_id)
}

#[tauri::command]
pub async fn fetch_remote_models(
    state: State<'_, AppState>,
    base_url: String,
    api_key: String,
    protocol: String,
    connection_id: Option<String>,
) -> Result<Vec<String>, AppError> {
    // Editing an existing connection never re-renders its key, so an empty
    // field must load models with the key that is already stored.
    let key = if api_key.trim().is_empty() {
        connection_id
            .and_then(|id| state.db.model_connection_with_key(&id).ok())
            .map(|connection| connection.api_key)
            .unwrap_or_default()
    } else {
        api_key
    };
    crate::connections::fetch_remote_models(&base_url, &key, &protocol).await
}

#[tauri::command]
pub fn list_slash_commands(
    state: State<'_, AppState>,
    project_id: Option<String>,
) -> Result<Vec<SlashCommand>, AppError> {
    slash::list(&state.db, project_id.as_deref())
}

#[tauri::command]
pub fn set_session_goal(
    state: State<'_, AppState>,
    session_id: String,
    goal: Option<String>,
) -> Result<Session, AppError> {
    let goal = goal
        .map(|goal| goal.trim().chars().take(500).collect::<String>())
        .filter(|goal| !goal.is_empty());
    state.db.set_session_goal(&session_id, goal.as_deref())?;
    let session = state.db.get_session(&session_id)?;
    state.db.log_audit(
        Some(&session_id),
        session.project_id.as_deref(),
        "session_goal",
        goal.as_deref().unwrap_or(""),
    )?;
    Ok(session)
}

#[tauri::command]
pub fn list_side_questions(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<SideQuestion>, AppError> {
    state.db.side_questions(&session_id)
}

/// `/btw` answers from project context without touching the main history.
#[tauri::command]
pub async fn run_side_question(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    question: String,
) -> Result<SideQuestion, AppError> {
    let masked = masking::mask(question.trim());
    let question = masked.text.trim().to_string();
    if question.is_empty() {
        return Err(AppError::Other("Empty side question".into()));
    }
    let db = state.db.clone();
    let session = db.get_session(&session_id)?;
    let project = match session.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    let btw_connection_id = db
        .get_setting("btw_model")?
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| session.connection_id.clone());
    let btw_connection = db.model_connection(&btw_connection_id)?;
    let btw_model_id = btw_connection
        .default_model_id
        .clone()
        .or_else(|| btw_connection.models.first().cloned())
        .ok_or_else(|| AppError::Other("Side-question connection has no models".into()))?;
    pi_bridge::validate_ready(&db, &btw_connection_id, &btw_model_id)?;
    let builtin_policy = builtin::policy(&db)?;
    let (system_addendum, project_folders) = match &project {
        Some(project) => {
            let snapshot = customizations::build(&db, &project.id)?;
            (snapshot.system_prompt, project.folders.clone())
        }
        None => (String::new(), Vec::new()),
    };
    let project_name = project.as_ref().map(|project| project.name.clone());

    let mut mcp_ids = session.mcp_ids.clone();
    if mcp_ids.is_empty() {
        if let Some(project) = &project {
            mcp_ids = project.mcp_ids.clone();
        }
    }
    let servers = mcp_registry::active_servers(&db, &mcp_ids)?;
    let history = recent_history(&db, &session_id)?;

    let answer = pi_bridge::run_side_question(pi_bridge::SideQuestionContext {
        app,
        session_id: session_id.clone(),
        connection_id: btw_connection_id.clone(),
        model_id: btw_model_id.clone(),
        thinking_level: session.thinking_level.clone(),
        question: question.clone(),
        history,
        servers,
        system_addendum,
        project_folders,
        goal: session.goal.clone(),
        builtin: builtin_policy,
    })
    .await?;

    let side = db.insert_side_question(&session_id, &question, &answer, &btw_model_id)?;
    let _ = db.log_audit(
        Some(&session_id),
        session.project_id.as_deref(),
        "side_question",
        &serde_json::json!({
            "chars": question.chars().count(),
            "masked": masked.count,
            "project": project_name,
            "mode": "rpc"
        })
        .to_string(),
    );
    Ok(side)
}

#[tauri::command]
pub async fn send_prompt(
    app: AppHandle,
    state: State<'_, AppState>,
    input: SendPromptInput,
) -> Result<SendPromptResult, AppError> {
    let masked = masking::mask(input.text.trim());
    let text = masked.text.trim().to_string();
    if text.is_empty() {
        return Err(AppError::Other("Empty request".into()));
    }
    let db = state.db.clone();
    let session = db.get_session(&input.session_id)?;
    let connection = state.db.model_connection(&session.connection_id)?;
    if !connection
        .models
        .iter()
        .any(|model| model == &session.model_id)
    {
        return Err(AppError::Other(
            "Session model is not part of its connection".into(),
        ));
    }
    // Fail before saving messages or spawning pi when the runtime is not ready.
    pi_bridge::validate_ready(&db, &session.connection_id, &session.model_id)?;
    // A legacy chat whose pi session file is gone cannot be resumed; refuse
    // before anything is written.
    bootstrap_for_session(&state, &session.id)?;
    let builtin_policy = builtin::policy(&db)?;

    let project = match session.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };

    let (mut system_addendum, working_dir) = match &project {
        Some(project) => {
            let snapshot = customizations::build(&db, &project.id)?;
            (snapshot.system_prompt, snapshot.working_dir)
        }
        None => (String::new(), None),
    };
    // `/skill:` injects the active skill above the project context; only arguments
    // are sent as the prompt.
    let mut prompt_text = text.clone();
    if let Some(rest) = text.strip_prefix("/skill:") {
        let mut parts = rest.splitn(2, char::is_whitespace);
        let slug = parts.next().unwrap_or_default().trim();
        let args = parts.next().unwrap_or_default().trim();
        if let Some(project) = &project {
            let skill = crate::skills::discover(Some(project))
                .into_iter()
                .find(|skill| skill.enabled && slash::slugify(&skill.name) == slash::slugify(slug));
            if let Some(skill) = skill {
                system_addendum.push_str(&format!(
                    "\n\n## Activated skill: {}\n{}\n",
                    skill.name, skill.instructions
                ));
                prompt_text = if args.is_empty() {
                    format!("Apply the \"{}\" skill to the current task.", skill.name)
                } else {
                    args.to_string()
                };
            }
        }
    }
    let project_folders = project
        .as_ref()
        .map(|project| project.folders.clone())
        .unwrap_or_default();

    let mut mcp_ids = session.mcp_ids.clone();
    if mcp_ids.is_empty() {
        if let Some(project) = &project {
            mcp_ids = project.mcp_ids.clone();
        }
    }
    let servers = mcp_registry::active_servers(&db, &mcp_ids)?;

    // Abort the previous run before anything is written. A process that does not
    // acknowledge the abort (10 s timeout included) is a hard error: sending a
    // prompt into an agent that may still be streaming would be a lie.
    state.bridge.cancel(&state.pool, &session.id).await?;

    // The bootstrap decision needs the history count *before* this turn's rows
    // exist: after the inserts a brand-new chat would look like a legacy session
    // with messages but no pi session file.
    let history_messages = db.message_count(&session.id)?;

    let user_message =
        db.insert_message(&session.id, "user", &text, None, &input.attachments, "done")?;
    let assistant = db.insert_message(&session.id, "assistant", "", None, &[], "streaming")?;

    // Built-in local analysis works without external MCP.
    let analyses = if builtin_policy.enabled(builtin::ANALYZE_FILE) {
        local_tools::analyze_candidates(&project_folders, &text, &input.attachments)
    } else {
        Vec::new()
    };
    for analysis in &analyses {
        let call = ToolCall {
            id: format!("local-tool-{}", uuid::Uuid::new_v4()),
            server_id: "builtin".into(),
            server_name: "Runtime tools".into(),
            tool_name: "analyze_file".into(),
            args: serde_json::json!({
                "file": analysis.path,
                "name": analysis.name,
                "kind": analysis.kind,
                "masked": analysis.masked
            }),
            result: Some(analysis.result.clone()),
            status: "success".into(),
            duration_ms: Some(0),
            created_at: crate::db::now_iso(),
        };
        db.insert_tool_call(&assistant.id, &session.id, &call)?;
        emit_pi(
            &app,
            &session.id,
            PiEvent::ToolCallStart {
                tool_call: call.clone(),
            },
        );
        emit_pi(
            &app,
            &session.id,
            PiEvent::ToolCallResult {
                tool_call_id: call.id.clone(),
                result: analysis.result.clone(),
                status: "success".into(),
                duration_ms: 0,
            },
        );
    }

    let title = if session.message_count <= 1 {
        Some(derive_title(&text))
    } else {
        None
    };
    let preview: String = text.chars().take(160).collect();
    db.touch_session(&session.id, Some(&preview), title.as_deref())?;
    let session = db.get_session(&session.id)?;

    let generated_prompt = format!(
        "{prompt_text}{}",
        local_tools::analysis_prompt_suffix(&analyses)
    );
    let project_id = project.as_ref().map(|project| project.id.clone());
    let analysis_count = analyses.len();
    let _ = db.log_audit(
        Some(&session.id),
        project_id.as_deref(),
        "prompt",
        &serde_json::json!({
            "chars": text.chars().count(),
            "masked": masked.count,
            "maskRules": masked.rules,
            "localFiles": analysis_count
        })
        .to_string(),
    );
    for analysis in &analyses {
        let _ = db.log_audit(
            Some(&session.id),
            project_id.as_deref(),
            "local_file_analysis",
            &serde_json::json!({
                "file": analysis.path,
                "summary": analysis.summary,
                "masked": analysis.masked
            })
            .to_string(),
        );
    }

    let cancel = state.bridge.register(&session.id);
    let outcome = state
        .bridge
        .send(
            GenerationContext {
                app,
                session_id: session.id.clone(),
                assistant_message_id: assistant.id.clone(),
                connection_id: session.connection_id.clone(),
                model_id: session.model_id.clone(),
                thinking_level: session.thinking_level.clone(),
                execution_mode: session.execution_mode.clone(),
                prompt: generated_prompt,
                attachments: input.attachments,
                servers,
                cancel,
                system_addendum,
                working_dir,
                project_folders,
                project_id: project_id.clone(),
                goal: session.goal.clone(),
                builtin: builtin_policy,
                history_messages,
            },
            db.clone(),
        )
        .await;
    if let Err(err) = outcome {
        // The command rejects so the UI shows the reason; the placeholder row
        // must not stay "streaming" in the database, and a save failure must not
        // be swallowed as if the message had been stored.
        if let Err(save) = db.update_message(&assistant.id, &err.to_string(), None, "error") {
            return Err(AppError::Other(format!(
                "{err}. The assistant message could not be saved: {save}"
            )));
        }
        return Err(err);
    }

    Ok(SendPromptResult {
        user_message,
        assistant_message_id: assistant.id,
        session,
        mode: "rpc".to_string(),
    })
}

#[tauri::command]
pub async fn cancel_generation(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), AppError> {
    // Surface an abort pi did not acknowledge instead of pretending the run is
    // stopped: the UI must not leave the chat in a "stopping" limbo.
    state.bridge.cancel(&state.pool, &session_id).await
}

#[tauri::command]
pub async fn respond_tool_approval(
    state: State<'_, AppState>,
    session_id: String,
    approval_id: String,
    approved: bool,
) -> Result<(), AppError> {
    if !state.bridge.take_approval(&session_id, &approval_id) {
        return Err(AppError::Other(
            "Tool approval is no longer active for this session".into(),
        ));
    }
    state
        .bridge
        .respond_confirmation(&state.pool, &session_id, &approval_id, approved)
}

fn emit_pi(app: &AppHandle, session_id: &str, event: PiEvent) {
    let _ = app.emit(
        "pi://event",
        PiEventEnvelope {
            session_id: session_id.to_string(),
            event,
        },
    );
}

fn normalize_folder(path: &str) -> Result<String, AppError> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err(AppError::Other(
            "An absolute folder path is required".into(),
        ));
    }
    if !path.is_dir() {
        return Err(AppError::Other(format!(
            "Folder not found: {}",
            path.display()
        )));
    }
    Ok(std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string())
}

fn validate_folders(folders: &[String]) -> Result<Vec<String>, AppError> {
    folders
        .iter()
        .map(|folder| normalize_folder(folder))
        .collect()
}

/// Recent main-chat turns are the only context for `/btw`.
fn recent_history(db: &crate::db::Db, session_id: &str) -> Result<String, AppError> {
    let messages = db.messages(session_id)?;
    let recent: Vec<&ChatMessage> = messages
        .iter()
        .filter(|message| !message.content.trim().is_empty() && message.status != "streaming")
        .collect();
    let start = recent.len().saturating_sub(8);
    let mut text = String::new();
    for message in &recent[start..] {
        let role = if message.role == "user" {
            "User"
        } else {
            "Assistant"
        };
        let content: String = message.content.chars().take(1200).collect();
        text.push_str(&format!("{role}: {content}\n\n"));
        if text.chars().count() > 6000 {
            break;
        }
    }
    Ok(text.trim().to_string())
}

fn estimate_tokens(text: &str) -> u64 {
    pi_bridge::estimate_tokens(text)
}

/// Reconstructs the prompt that the last run sent when no provider usage exists yet.
fn fallback_prompt_components(
    db: &crate::db::Db,
    session: &Session,
) -> Result<(u64, u64, u64), AppError> {
    let project = match session.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    let (addendum, execution_servers) = match &project {
        Some(project) => {
            let snapshot = customizations::build(db, &project.id)?;
            (snapshot.system_prompt, project.mcp_ids.clone())
        }
        None => (String::new(), Vec::new()),
    };
    let mut mcp_ids = session.mcp_ids.clone();
    if mcp_ids.is_empty() {
        mcp_ids = execution_servers;
    }
    let servers = mcp_registry::active_servers(db, &mcp_ids)?;
    let builtin_policy = builtin::policy(db)?;
    let system_text = pi_bridge::build_system_text(
        &servers,
        &addendum,
        session.goal.as_deref(),
        &builtin_policy,
        &session.execution_mode,
    );
    let (system, skills, tools) = pi_bridge::estimate_prompt_components(&system_text, &addendum);
    Ok((system, skills, tools))
}

fn tool_result_length(result: &ToolResult) -> u64 {
    let mut length = result
        .text
        .as_deref()
        .map(|text| text.chars().count() as u64)
        .unwrap_or(0);
    for row in &result.rows {
        for cell in row {
            length += cell.to_string().chars().count() as u64;
        }
    }
    length
}

fn tool_path(args: &serde_json::Value) -> Option<String> {
    for key in ["path", "file", "file_path", "target", "dir", "cwd"] {
        if let Some(value) = args.get(key).and_then(serde_json::Value::as_str) {
            if !value.trim().is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

fn collect_context_items(
    db: &crate::db::Db,
    session_id: &str,
) -> Result<Vec<ContextItem>, AppError> {
    let mut items = Vec::new();
    for message in db.messages(session_id)? {
        let mut text = message.content.clone();
        if let Some(thinking) = &message.thinking {
            text.push_str(thinking);
        }
        let characters = text.chars().count() as u64;
        if characters > 0 {
            let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let label: String = flat.chars().take(80).collect();
            items.push(ContextItem {
                label,
                source: "message".into(),
                tokens: estimate_tokens(&text),
                characters,
                path: None,
            });
        }
        for call in &message.tool_calls {
            let Some(result) = &call.result else {
                continue;
            };
            let characters = tool_result_length(result)
                + serde_json::to_string(&call.args)
                    .map(|args| args.chars().count() as u64)
                    .unwrap_or(0);
            if characters == 0 {
                continue;
            }
            let path = tool_path(&call.args);
            let label = path
                .as_deref()
                .and_then(|value| value.rsplit(['\\', '/']).next())
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(&call.tool_name)
                .to_string();
            items.push(ContextItem {
                label,
                source: "tool".into(),
                tokens: estimate_tokens(&call.tool_name) + (characters / 4).max(1) as u64,
                characters,
                path,
            });
        }
    }
    items.sort_by_key(|item| std::cmp::Reverse(item.tokens));
    items.truncate(12);
    Ok(items)
}

fn build_context_stats(db: &crate::db::Db, session_id: &str) -> Result<ContextStats, AppError> {
    let session = db.get_session(session_id)?;
    let connection = db.model_connection(&session.connection_id)?;
    let mut usage = db.session_usage(session_id)?;
    let records = db.messages(session_id)?;

    let mut estimated = usage.last_context_tokens.is_none();
    let mut system_tokens = usage.system_prompt_tokens;
    let mut skills_tokens = usage.skills_tokens;
    let mut tools_tokens = usage.tools_tokens;
    if system_tokens == 0 && skills_tokens == 0 && tools_tokens == 0 {
        let (system, skills, tools) = fallback_prompt_components(db, &session)?;
        system_tokens = system;
        skills_tokens = skills;
        tools_tokens = tools;
    }

    // Before the first assistant response only the latest user turn is in flight.
    let last_prompt_tokens = records
        .iter()
        .rev()
        .find(|message| message.role == "user")
        .map(|message| estimate_tokens(&message.content))
        .unwrap_or(0);
    let estimated_messages = last_prompt_tokens;
    let used_tokens = match usage.last_context_tokens {
        Some(tokens) if tokens > 0 => tokens,
        _ => {
            estimated = true;
            system_tokens + skills_tokens + tools_tokens + estimated_messages
        }
    };
    let messages_tokens = if estimated {
        estimated_messages
    } else {
        used_tokens
            .saturating_sub(system_tokens)
            .saturating_sub(skills_tokens)
            .saturating_sub(tools_tokens)
    };

    let context_window = usage.context_window.or(connection.context_window);
    usage.context_window = context_window;
    usage.system_prompt_tokens = system_tokens;
    usage.skills_tokens = skills_tokens;
    usage.tools_tokens = tools_tokens;
    let reserve = usage.compaction_reserve_tokens;

    Ok(assemble_context_stats(
        session_id,
        usage,
        context_window,
        reserve,
        used_tokens,
        messages_tokens,
        system_tokens,
        skills_tokens,
        tools_tokens,
        estimated,
        collect_context_items(db, session_id)?,
    ))
}

fn build_context_preview(
    db: &crate::db::Db,
    input: &ContextPreviewInput,
) -> Result<ContextStats, AppError> {
    // The system prompt exists before a connection is configured, so the
    // preview must still return the prompt weight in that state.
    let connection = if input.connection_id.trim().is_empty() {
        None
    } else {
        let connection = db.model_connection(&input.connection_id)?;
        if !input.model_id.trim().is_empty()
            && !connection
                .models
                .iter()
                .any(|model| model == &input.model_id)
        {
            return Err(AppError::Other(
                "Preview model is not part of its connection".into(),
            ));
        }
        Some(connection)
    };
    let project = match input.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    let (addendum, project_mcp_ids) = match &project {
        Some(project) => {
            let snapshot = customizations::build(db, &project.id)?;
            (snapshot.system_prompt, project.mcp_ids.clone())
        }
        None => (String::new(), Vec::new()),
    };
    let mut mcp_ids = input.mcp_ids.clone();
    if mcp_ids.is_empty() {
        mcp_ids = project_mcp_ids;
    }
    let servers = mcp_registry::active_servers(db, &mcp_ids)?;
    let builtin_policy = builtin::policy(db)?;
    let system_text = pi_bridge::build_system_text(
        &servers,
        &addendum,
        None,
        &builtin_policy,
        &input.execution_mode,
    );
    let (system_tokens, skills_tokens, tools_tokens) =
        pi_bridge::estimate_prompt_components(&system_text, &addendum);
    let reserve = crate::models::default_reserve_tokens();
    let used_tokens = system_tokens + skills_tokens + tools_tokens;
    let context_window = connection.as_ref().and_then(|item| item.context_window);
    let usage = SessionUsage {
        context_window,
        compaction_reserve_tokens: reserve,
        system_prompt_tokens: system_tokens,
        skills_tokens,
        tools_tokens,
        updated_at: crate::db::now_iso(),
        ..SessionUsage::default()
    };

    Ok(assemble_context_stats(
        "preview",
        usage,
        context_window,
        reserve,
        used_tokens,
        0,
        system_tokens,
        skills_tokens,
        tools_tokens,
        true,
        Vec::new(),
    ))
}

#[allow(clippy::too_many_arguments)]
fn assemble_context_stats(
    session_id: &str,
    mut usage: SessionUsage,
    context_window: Option<u64>,
    reserve: u64,
    used_tokens: u64,
    messages_tokens: u64,
    system_tokens: u64,
    skills_tokens: u64,
    tools_tokens: u64,
    estimated: bool,
    top_items: Vec<ContextItem>,
) -> ContextStats {
    usage.context_window = context_window;
    usage.compaction_reserve_tokens = reserve;
    usage.system_prompt_tokens = system_tokens;
    usage.skills_tokens = skills_tokens;
    usage.tools_tokens = tools_tokens;

    // Without a window only the used prompt can be compared; the reserve is
    // reported in tokens but has no honest percentage in that state.
    let denominator = context_window.unwrap_or_else(|| used_tokens.max(1));
    let share = |tokens: u64| Some((tokens as f64 / denominator as f64) * 100.0);
    let reserve_share = if context_window.is_some() {
        share(reserve)
    } else {
        None
    };
    let mut segments = vec![
        ContextSegment {
            key: "messages".into(),
            tokens: messages_tokens,
            percent: share(messages_tokens),
        },
        ContextSegment {
            key: "tools".into(),
            tokens: tools_tokens,
            percent: share(tools_tokens),
        },
        ContextSegment {
            key: "system".into(),
            tokens: system_tokens,
            percent: share(system_tokens),
        },
        ContextSegment {
            key: "skills".into(),
            tokens: skills_tokens,
            percent: share(skills_tokens),
        },
        ContextSegment {
            key: "compaction".into(),
            tokens: reserve,
            percent: reserve_share,
        },
    ];
    if let Some(window) = context_window {
        let free = window.saturating_sub(used_tokens).saturating_sub(reserve);
        segments.push(ContextSegment {
            key: "free".into(),
            tokens: free,
            percent: share(free),
        });
    }

    ContextStats {
        session_id: session_id.to_string(),
        context_window,
        used_tokens,
        percent: context_window.map(|window| (used_tokens as f64 / window as f64) * 100.0),
        compaction_reserve_tokens: reserve,
        estimated,
        segments,
        top_items,
        usage,
    }
}

fn derive_title(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let limit = 56;
    if flat.chars().count() <= limit {
        return flat;
    }
    let truncated: String = flat.chars().take(limit).collect();
    match truncated.rsplit_once(' ') {
        Some((head, _)) => format!("{head}…"),
        None => format!("{truncated}…"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{Db, NewSession};
    use crate::pi_bridge::PiBridge;
    use std::sync::Arc;

    fn test_state(db: Db) -> AppState {
        AppState {
            db: Arc::new(db),
            bridge: Arc::new(PiBridge::default()),
            pool: Arc::new(pi_pool::PiPool::new()),
            config_dir: std::path::PathBuf::from("C:/rt"),
            runtime_dir: std::path::PathBuf::from("C:/rt"),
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
        // `send_prompt` snapshots the count before inserting this turn's rows.
        let before_turn = db.message_count(&session.id).expect("count");
        assert_eq!(before_turn, 0);
        db.insert_message(&session.id, "user", "hello", None, &[], "done")
            .expect("user row");
        db.insert_message(&session.id, "assistant", "", None, &[], "streaming")
            .expect("assistant row");
        assert_eq!(db.message_count(&session.id).expect("count"), 2);

        let plan = pi_pool::bootstrap_plan(
            &std::path::PathBuf::from("C:/rt"),
            &session.id,
            None,
            before_turn,
        )
        .expect("a first turn must create a session");
        assert!(matches!(plan, pi_pool::Bootstrap::Create { .. }));
        // The regression guard: re-reading the count here would refuse the chat.
        assert!(
            pi_pool::bootstrap_plan(&std::path::PathBuf::from("C:/rt"), &session.id, None, 2)
                .is_err()
        );
    }

    #[test]
    fn compact_is_refused_for_a_legacy_session_without_history_file() {
        let db = Db::open_in_memory().expect("db");
        let session = local_session(&db);
        db.insert_message(&session.id, "user", "hello", None, &[], "done")
            .expect("message");
        assert_eq!(db.message_count(&session.id).expect("count"), 1);
        assert_eq!(db.pi_session_path(&session.id).expect("path"), None);
        let state = test_state(db);
        let error = bootstrap_for_session(&state, &session.id).expect_err("legacy");
        assert!(error.to_string().contains("создайте новый чат"), "{error}");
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
}
