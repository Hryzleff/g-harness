use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, State};

use crate::builtin;
use crate::customizations;
use crate::db::{Db, MessageWrite};
use crate::error::AppError;
use crate::learn;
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
    let servers = state.db.mcp_servers()?;
    let sessions = state.db.list_sessions(None, None)?;
    let templates = state.db.templates()?;
    let skills = crate::skills::discover_all(state.db.config_dir(), &projects);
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
    let warm_spare = state.db.pi_warm_spare_enabled()?;
    let user_name = state
        .db
        .get_setting("user_name")?
        .unwrap_or_else(|| "User".into());
    let user_role = state
        .db
        .get_setting("user_role")?
        .unwrap_or_else(|| "Local profile".into());
    let global_rules_markdown = state.db.global_rules_markdown()?;
    let ui_scale = state.db.ui_scale()?;
    let ui_locale = state.db.ui_locale()?;

    Ok(Bootstrap {
        sessions,
        templates,
        mcp_servers: servers,
        builtin_tools: builtin::list(&state.db)?,
        model_connections,
        pi: pi_bridge::detect_status_for(
            &state.db,
            &active_connection_id,
            &pi_bridge::probe_agent_dir(state.db.config_dir()),
        ),
        active_connection_id,
        active_model_id,
        btw_model_id,
        truncate_head_lines,
        truncate_tail_lines,
        warm_spare,
        user_name,
        user_role,
        ui_scale,
        ui_locale,
        projects,
        skills,
        global_rules_markdown,
        applied_proposals: state.db.applied_proposals()?,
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

fn load_session_messages(db: &Db, session_id: &str) -> Result<SessionMessages, AppError> {
    Ok(SessionMessages {
        messages: db.messages(session_id)?,
        applied_proposals: db.applied_proposals_for_session(session_id)?,
    })
}

#[tauri::command]
pub fn get_messages(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<ChatMessage>, AppError> {
    state.db.messages(&session_id)
}

/// Transcript plus the applied-proposal state for one chat. The older
/// `get_messages` command keeps its plain transcript response.
#[tauri::command]
pub fn get_session_messages(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<SessionMessages, AppError> {
    load_session_messages(&state.db, &session_id)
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

/// How this chat's pi session has to be (re)opened. A chat that already settled
/// a turn but whose session file is unreachable cannot be resumed and must not be
/// silently restarted; a chat that never finished a turn may start over.
fn bootstrap_for_session(
    state: &AppState,
    session_id: &str,
) -> Result<pi_pool::Bootstrap, AppError> {
    pi_pool::bootstrap_plan(
        &state.runtime_dir,
        session_id,
        state.db.pi_session_path(session_id)?.as_deref(),
        state.db.has_settled_turn(session_id)?,
    )
}

/// Refuse work when a turn or a compaction already owns the chat's process.
///
/// Both `/compact` and `send_prompt` run this before `bridge.cancel` and before
/// any SQLite insert, so a rejected request leaves no half-written turn behind.
fn ensure_not_busy(pool: &pi_pool::PiPool, session_id: &str) -> Result<(), AppError> {
    match pool.busy_reason(session_id) {
        Some(reason) => Err(AppError::Other(format!(
            "pi is busy in session {session_id}: {reason}; wait for it to finish before starting another request"
        ))),
        None => Ok(()),
    }
}

/// Session ids touched by a configuration change: one project's sessions, or
/// every session for a global change.
pub(crate) fn affected_session_ids(sessions: &[Session], project_id: Option<&str>) -> Vec<String> {
    sessions
        .iter()
        .filter(|session| match project_id {
            Some(project_id) => session.project_id.as_deref() == Some(project_id),
            None => true,
        })
        .map(|session| session.id.clone())
        .collect()
}

/// Session ids bound to one model connection. Its URL, key, protocol, and
/// model list are spawn-time inputs, so saving or deleting it invalidates them.
pub(crate) fn affected_connection_session_ids(
    sessions: &[Session],
    connection_id: &str,
) -> Vec<String> {
    sessions
        .iter()
        .filter(|session| session.connection_id == connection_id)
        .map(|session| session.id.clone())
        .collect()
}

/// Ids an invalidation has to restart. A failed session read falls back to
/// every live process: an unreadable list must never leave warm context on the
/// old configuration.
fn invalidation_session_ids(
    sessions: Result<Vec<Session>, AppError>,
    live_ids: impl FnOnce() -> Vec<String>,
    project_id: Option<&str>,
) -> Vec<String> {
    match sessions {
        Ok(sessions) => affected_session_ids(&sessions, project_id),
        Err(_) => live_ids(),
    }
}

fn invalidate_live_context_sessions(
    state: &AppState,
    project_id: Option<&str>,
    mut restart: impl FnMut(&str),
) {
    let session_ids = invalidation_session_ids(
        state.db.list_sessions(None, None),
        || state.pool.live_session_ids(),
        project_id,
    );
    for session_id in session_ids {
        if state.pool.is_alive(&session_id) {
            restart(&session_id);
        }
    }
}

/// Drop an idle warm process and tell the UI why its context restarted.
/// Never kills an active turn mid-flight: when a turn is streaming or compacting,
/// it finishes cleanly and the next turn's `ConfigRevision` check respawns pi
/// against the updated configuration.
fn restart_session_context(app: &AppHandle, state: &AppState, session_id: &str, reason: &str) {
    if state.pool.drop_session_if_idle(session_id, &state.bridge) {
        pi_bridge::emit_now(
            app,
            session_id,
            PiEvent::ContextRestarted {
                reason: reason.into(),
            },
        );
    }
}

fn invalidate_session_ids(
    app: &AppHandle,
    state: &AppState,
    session_ids: impl IntoIterator<Item = String>,
) {
    for session_id in session_ids {
        if state.pool.is_alive(&session_id) {
            restart_session_context(app, state, &session_id, "configuration changed");
        }
    }
}

fn invalidate_session_context(app: &AppHandle, state: &AppState, session_id: &str) {
    if state.pool.is_alive(session_id) {
        restart_session_context(app, state, session_id, "configuration changed");
    }
}

/// A model connection's fields are spawn-time inputs; every live chat bound to
/// it restarts. The fallback mirrors project invalidation: if the session list
/// is unreadable, every live chat is restarted rather than left stale.
fn invalidate_connection_context(app: &AppHandle, state: &AppState, connection_id: &str) {
    let session_ids = match state.db.list_sessions(None, None) {
        Ok(sessions) => affected_connection_session_ids(&sessions, connection_id),
        Err(_) => state.pool.live_session_ids(),
    };
    invalidate_session_ids(app, state, session_ids);
}

/// Honest invalidation after a model-visible configuration change. A project
/// change closes that project's live chats; `None` closes every live chat.
pub(crate) fn invalidate_project_context(
    app: &AppHandle,
    state: &AppState,
    project_id: Option<&str>,
) {
    invalidate_live_context_sessions(state, project_id, |session_id| {
        restart_session_context(app, state, session_id, "configuration changed")
    });
}

/// Runs after a model-visible mutation is persisted: restart the live context
/// first, then write the audit row at most once. Auditing is diagnostics; a
/// failed insert must neither fail the command nor delay the restart that makes
/// the new configuration take effect.
fn invalidate_then_audit(invalidate: impl FnOnce(), audit: impl FnOnce() -> Result<(), AppError>) {
    invalidate();
    let _ = audit();
}

/// Prompt block of one `/skill:` turn: the activated skill sits above the user's
/// arguments in the turn prompt. It must never go into the spawn-time context:
/// that text is hashed into `ConfigRevision` (`rules_text`), so a skill there
/// would replace the process once when the skill arrives and again on the next
/// turn.
pub fn skill_prompt_block(skill_name: &str, instructions: &str, user_args: &str) -> String {
    format!("## Activated skill: {skill_name}\n{instructions}\n\n{user_args}\n")
}

/// Resolve `/skill:<slug> [args]` against the enabled skills of the project.
/// Returns the prompt block and the user arguments; anything else (unknown
/// slash text, a disabled skill) is an ordinary prompt for the caller.
///
/// The slug is matched exactly against the stored `Skill.slug`, without
/// re-validating it: discovery accepts repo folder names such as `MySkill` or
/// `a_b`, and those must remain activatable. Collisions resolve in the spec's
/// order: project store, repo store, then global. The caller's discovery list
/// may be sorted however it likes; this function owns the precedence.
pub fn skill_turn(text: &str, skills: &[crate::models::Skill]) -> Option<(String, String)> {
    let rest = text.strip_prefix("/skill:")?;
    let mut parts = rest.splitn(2, char::is_whitespace);
    let slug = parts.next().unwrap_or_default().trim();
    let args = parts.next().unwrap_or_default().trim();
    let skill = ["project", "repo", "global"].iter().find_map(|scope| {
        skills
            .iter()
            .find(|skill| skill.enabled && skill.slug == slug && skill.scope == *scope)
    })?;
    let user_args = if args.is_empty() {
        format!("Apply the \"{}\" skill to the current task.", skill.name)
    } else {
        args.to_string()
    };
    let block = skill_prompt_block(&skill.name, &skill.instructions, &user_args);
    Some((block, user_args))
}

/// The DB-backed half of `/skill:` resolution: enabled skills for the chat's
/// project, or enabled global skills when the chat has no project. `send_prompt`
/// and its tests share this path, so no-project resolution is testable without
/// spawning pi.
fn resolve_skill_turn(
    db: &Db,
    project: Option<&crate::models::Project>,
    text: &str,
) -> Result<Option<(String, String)>, AppError> {
    if !text.starts_with("/skill:") {
        return Ok(None);
    }
    let skills = list_skills_for(db, project)?;
    Ok(skill_turn(text, &skills))
}

/// Manual `/compact`: forwards pi's native command to the pooled process,
/// waking it first when the chat has no live process.
#[tauri::command]
pub async fn compact_session_context(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> Result<(), AppError> {
    // A process that is streaming or already compacting cannot take `/compact`:
    // the request would either be refused by pi or trample the running turn.
    ensure_not_busy(&state.pool, &session_id)?;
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
    create_session_for(&state.db, input)
}

fn non_empty(value: &str) -> Option<String> {
    if value.trim().is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

/// Resolves empty selections from the project profile, then the global
/// defaults. `pi` is started per session, so this decision belongs here, before
/// any row is written; an explicit non-empty selection always wins.
fn create_session_for(db: &Db, input: CreateSessionInput) -> Result<Session, AppError> {
    let project = match input.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };

    let connection_id = if let Some(value) = non_empty(&input.connection_id) {
        value
    } else if let Some(value) = project
        .as_ref()
        .and_then(|project| project.default_connection_id.clone())
    {
        value
    } else {
        db.active_connection_id()?.unwrap_or_default()
    };
    if connection_id.is_empty() {
        return Err(AppError::Other("No model connection is available".into()));
    }
    let connection = db.model_connection(&connection_id)?;

    let model_id = if let Some(value) = non_empty(&input.model_id) {
        value
    } else if let Some(value) = project
        .as_ref()
        .and_then(|project| project.default_model_id.clone())
    {
        value
    } else {
        db.get_setting("active_model_id")?
            .filter(|model| connection.models.iter().any(|item| item == model))
            .or_else(|| connection.default_model_id.clone())
            .or_else(|| connection.models.first().cloned())
            .unwrap_or_default()
    };
    if model_id.is_empty() {
        return Err(AppError::Other("No model is available".into()));
    }
    if !connection.models.iter().any(|model| model == &model_id) {
        return Err(AppError::Other(
            "Selected model is not part of this connection".into(),
        ));
    }

    let thinking_level = non_empty(&input.thinking_level)
        .or_else(|| {
            project
                .as_ref()
                .and_then(|project| project.default_thinking_level.clone())
        })
        .unwrap_or_else(default_thinking_level);
    let execution_mode = non_empty(&input.execution_mode)
        .or_else(|| {
            project
                .as_ref()
                .and_then(|project| project.default_execution_mode.clone())
        })
        .unwrap_or_else(default_execution_mode);
    if !THINKING_LEVELS.contains(&thinking_level.as_str()) {
        return Err(AppError::Other("Unknown thinking level".into()));
    }
    if !EXECUTION_MODES.contains(&execution_mode.as_str()) {
        return Err(AppError::Other("Unknown execution mode".into()));
    }

    // `None` is the only value that inherits project defaults. An explicit
    // empty list means the user turned every MCP pill off and must stay empty.
    let mcp_ids = match input.mcp_ids {
        Some(mcp_ids) => mcp_ids,
        None => project
            .as_ref()
            .map(|project| project.mcp_ids.clone())
            .unwrap_or_default(),
    };

    let title = input
        .title
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| "New chat".to_string());
    let session = db.insert_session(&crate::db::NewSession {
        title: &title,
        connection_id: &connection_id,
        model_id: &model_id,
        thinking_level: &thinking_level,
        execution_mode: &execution_mode,
        mcp_ids: &mcp_ids,
        project_id: project.as_ref().map(|project| project.id.as_str()),
    })?;
    let _ = db.log_audit(
        Some(&session.id),
        project.as_ref().map(|project| project.id.as_str()),
        "session_created",
        &serde_json::json!({
            "connection": connection_id,
            "model": model_id,
            "thinking": thinking_level,
            "execution": execution_mode,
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
    state.bg_tasks.kill_session(&session_id);
    state.pool.drop_session(&session_id);

    state.db.delete_session(&session_id)?;

    // No spare may outlive the runtime tree this delete is about to remove: a
    // spare is a live process with its own agent dir, and killing every spare
    // before the removal is cheap compared with a process whose files vanish
    // underneath it. The spare is only an optimisation and restarts on demand.
    state.pool.drop_spare();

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
pub fn rename_session(
    state: State<'_, AppState>,
    session_id: String,
    title: String,
) -> Result<(), AppError> {
    let title = title.trim();
    if title.chars().count() > 120 {
        return Err(AppError::Other(
            "Session title is longer than 120 characters".into(),
        ));
    }
    state.db.set_session_title(&session_id, title)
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
    let changed = current.connection_id != connection_id || current.model_id != model_id;
    state
        .db
        .set_session_model_selection(&session_id, &connection_id, &model_id)?;
    if changed {
        if state.pool.is_alive(&session_id) {
            restart_session_context(&app, &state, &session_id, "the model was switched");
        } else {
            // Still remove a dead registration: the next prompt starts clean.
            state.pool.drop_session(&session_id);
        }
        state.pool.drop_spare();
    }
    Ok(())
}

#[tauri::command]
pub fn set_session_thinking(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    level: String,
) -> Result<(), AppError> {
    if !THINKING_LEVELS.contains(&level.as_str()) {
        return Err(AppError::Other("Unknown thinking level".into()));
    }
    state.db.set_session_thinking(&session_id, &level)?;
    invalidate_session_context(&app, &state, &session_id);
    Ok(())
}

#[tauri::command]
pub fn set_session_execution_mode(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    mode: String,
) -> Result<(), AppError> {
    if !EXECUTION_MODES.contains(&mode.as_str()) {
        return Err(AppError::Other("Unknown execution mode".into()));
    }
    state.db.set_session_execution_mode(&session_id, &mode)?;
    // Update the live sandbox document immediately so the very next tool call
    // inside an active turn takes the new mode without interrupting the turn.
    if let Some(runtime) = state.pool.get(&session_id) {
        crate::sandbox::update_execution_mode(&runtime.sandbox_file(), &mode)?;
    }
    invalidate_session_context(&app, &state, &session_id);
    Ok(())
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
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    mcp_ids: Vec<String>,
) -> Result<(), AppError> {
    let before = state.db.get_session(&session_id)?.mcp_ids;
    state.db.set_session_mcp(&session_id, &mcp_ids)?;
    if before != mcp_ids {
        invalidate_session_context(&app, &state, &session_id);
    }
    Ok(())
}

#[tauri::command]
pub fn move_session_to_project(
    app: AppHandle,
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
    invalidate_then_audit(
        || invalidate_session_context(&app, &state, &session_id),
        || {
            state.db.log_audit(
                Some(&session_id),
                project_id.as_deref(),
                "session_moved",
                "",
            )
        },
    );
    Ok(())
}

#[tauri::command]
pub fn create_project(
    state: State<'_, AppState>,
    input: CreateProjectInput,
) -> Result<Project, AppError> {
    let project = create_project_for(&state.db, input)?;
    state
        .db
        .log_audit(None, Some(&project.id), "project_created", &project.name)?;
    Ok(project)
}

fn create_project_for(db: &Db, input: CreateProjectInput) -> Result<Project, AppError> {
    if input.name.trim().is_empty() {
        return Err(AppError::Other("Project name cannot be empty".into()));
    }
    let folders = validate_folders(&input.folders)?;
    db.insert_project(&CreateProjectInput {
        name: input.name.trim().to_string(),
        description: input.description,
        folders,
        mcp_ids: input.mcp_ids,
    })
}

#[tauri::command]
pub fn update_project(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    input: UpdateProjectInput,
) -> Result<Project, AppError> {
    if let Some(Some(level)) = &input.default_thinking_level {
        if !THINKING_LEVELS.contains(&level.as_str()) {
            return Err(AppError::Other("Unknown thinking level".into()));
        }
    }
    if let Some(Some(mode)) = &input.default_execution_mode {
        if !EXECUTION_MODES.contains(&mode.as_str()) {
            return Err(AppError::Other("Unknown execution mode".into()));
        }
    }
    if let Some(Some(connection_id)) = &input.default_connection_id {
        state.db.model_connection(connection_id)?;
    }
    let project = state.db.update_project(&project_id, &input)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, Some(&project.id)),
        || {
            state.db.log_audit(
                None,
                Some(&project.id),
                "project_updated",
                &serde_json::json!({
                    "rulesChars": project.rules_markdown.chars().count(),
                    "rulesBudget": project.rules_token_budget,
                    "customizationsBudget": project.customizations_token_budget,
                    "inheritGlobalRules": project.inherit_global_rules
                })
                .to_string(),
            )
        },
    );
    Ok(project)
}

#[tauri::command]
pub fn get_global_rules(state: State<'_, AppState>) -> Result<String, AppError> {
    state.db.global_rules_markdown()
}

#[tauri::command]
pub fn get_ui_scale(state: State<'_, AppState>) -> Result<f64, AppError> {
    state.db.ui_scale()
}

/// Persists the requested scale; the returned value is what the database holds.
#[tauri::command]
pub fn set_ui_scale(state: State<'_, AppState>, scale: f64) -> Result<f64, AppError> {
    save_ui_scale(&state.db, scale)
}

fn save_ui_scale(db: &Db, scale: f64) -> Result<f64, AppError> {
    let stored = db.set_ui_scale(scale)?;
    // UI scale is not model-visible: no context revision, no pi restart.
    db.log_audit(None, None, "ui_scale_updated", &stored.to_string())?;
    Ok(stored)
}

#[tauri::command]
pub fn get_ui_locale(state: State<'_, AppState>) -> Result<String, AppError> {
    state.db.ui_locale()
}

/// Persists the requested UI locale (`"en"` or `"ru"`).
#[tauri::command]
pub fn set_ui_locale(state: State<'_, AppState>, locale: String) -> Result<String, AppError> {
    save_ui_locale(&state.db, &locale)
}

fn save_ui_locale(db: &Db, locale: &str) -> Result<String, AppError> {
    let stored = db.set_ui_locale(locale)?;
    // UI locale is not model-visible: no context revision, no runtime restart.
    db.log_audit(None, None, "ui_locale_updated", &stored)?;
    Ok(stored)
}

#[tauri::command]
pub fn set_global_rules(
    app: AppHandle,
    state: State<'_, AppState>,
    markdown: String,
) -> Result<(), AppError> {
    state.db.set_global_rules(&markdown)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, None),
        || {
            state.db.log_audit(
                None,
                None,
                "global_rules_updated",
                &serde_json::json!({ "chars": markdown.chars().count() }).to_string(),
            )
        },
    );
    Ok(())
}

#[tauri::command]
pub fn toggle_project_rule_file(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    path: String,
    enabled: bool,
) -> Result<(), AppError> {
    if path.trim().is_empty() {
        return Err(AppError::Other("A rule file path is required".into()));
    }
    state
        .db
        .set_project_rule_file_disabled(&project_id, &path, !enabled)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, Some(&project_id)),
        || {
            state.db.log_audit(
                None,
                Some(&project_id),
                "rule_file_toggled",
                &serde_json::json!({ "path": path, "enabled": enabled }).to_string(),
            )
        },
    );
    Ok(())
}

#[tauri::command]
pub fn set_project_inherit_global_rules(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    inherit: bool,
) -> Result<(), AppError> {
    state
        .db
        .set_project_inherit_global_rules(&project_id, inherit)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, Some(&project_id)),
        || {
            state.db.log_audit(
                None,
                Some(&project_id),
                "rules_inheritance_changed",
                if inherit { "1" } else { "0" },
            )
        },
    );
    Ok(())
}

/// Removes the owned storage tree for a deleted project. Best-effort: the
/// SQLite row is already gone, so a leftover directory must not fail the
/// command. The id is validated first so a hostile value cannot escape
/// `<config_dir>/projects`.
fn remove_project_storage(config_dir: &Path, project_id: &str) {
    let project_id = match crate::skills::validate_project_segment(project_id) {
        Ok(project_id) => project_id,
        Err(error) => {
            eprintln!("[g-harness] project storage was not removed: {error}");
            return;
        }
    };
    let dir = config_dir.join("projects").join(project_id);
    if dir.exists() {
        if let Err(err) = std::fs::remove_dir_all(&dir) {
            eprintln!(
                "[g-harness] project storage {} was not removed: {err}",
                dir.display()
            );
        }
    }
}

#[tauri::command]
pub fn delete_project(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
) -> Result<(), AppError> {
    // The FK clears `sessions.project_id`; collect the chats before the delete
    // so they can be restarted against the global profile. An unreadable session
    // list falls back to every live chat instead of restarting none.
    let affected = invalidation_session_ids(
        state.db.list_sessions(None, None),
        || state.pool.live_session_ids(),
        Some(&project_id),
    );
    state.db.delete_project(&project_id)?;
    // Project skills and prompts live outside SQLite; remove them only after
    // the row is gone, so a failed delete leaves the history recoverable.
    remove_project_storage(&state.config_dir, &project_id);
    invalidate_then_audit(
        || invalidate_session_ids(&app, &state, affected),
        || {
            state
                .db
                .log_audit(None, None, "project_deleted", &project_id)
        },
    );
    Ok(())
}

/// Turns dropped paths into attachments.
///
/// The OS drag event reports neither existence nor size, so the backend owns
/// both: a path that vanished between the drop and the read, or a dropped
/// folder, comes back as an explicit rejection instead of an empty attachment.
#[tauri::command]
pub fn describe_attachments(paths: Vec<String>) -> Result<DroppedFiles, AppError> {
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    for raw in paths {
        let path = Path::new(&raw);
        match std::fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| raw.clone());
                let kind = path
                    .extension()
                    .map(|extension| extension.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                accepted.push(Attachment {
                    name,
                    path: raw,
                    size: metadata.len(),
                    kind,
                });
            }
            Ok(_) => rejected.push(RejectedFile {
                path: raw,
                reason: "only files can be attached".into(),
            }),
            Err(error) => rejected.push(RejectedFile {
                path: raw,
                reason: error.to_string(),
            }),
        }
    }
    Ok(DroppedFiles { accepted, rejected })
}

#[tauri::command]
pub fn add_project_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    folder_path: String,
) -> Result<Project, AppError> {
    let folder = normalize_folder(&folder_path)?;
    let project = state.db.add_project_folder(&project_id, &folder)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, Some(&project_id)),
        || {
            state
                .db
                .log_audit(None, Some(&project_id), "folder_added", &folder)
        },
    );
    Ok(project)
}

#[tauri::command]
pub fn remove_project_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    folder_path: String,
) -> Result<Project, AppError> {
    let project = state.db.remove_project_folder(&project_id, &folder_path)?;
    invalidate_project_context(&app, &state, Some(&project_id));
    Ok(project)
}

#[tauri::command]
pub fn get_project_customizations(
    state: State<'_, AppState>,
    project_id: String,
) -> Result<ProjectContextBreakdown, AppError> {
    Ok(customizations::build(&state.db, &project_id)?.breakdown)
}

/// The command-visible skill list. Without a project this is the global store
/// with enablement from `global_enabled_skill_ids`; with a project discovery
/// already applies that project's `enabled_skill_ids`.
fn list_skills_for(db: &Db, project: Option<&Project>) -> Result<Vec<Skill>, AppError> {
    let mut skills = crate::skills::discover(db.config_dir(), project);
    if project.is_none() {
        let enabled = db.global_enabled_skill_ids()?;
        for skill in &mut skills {
            skill.enabled = enabled.iter().any(|id| id == &skill.id);
        }
    }
    Ok(skills)
}

/// Re-reads a just-written skill so the returned `enabled` flag reflects the
/// persisted setting instead of the engine's disk-only view.
fn with_enablement(db: &Db, skill: Skill) -> Result<Skill, AppError> {
    let id = skill.id.clone();
    let project = match skill.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    list_skills_for(db, project.as_ref())?
        .into_iter()
        .find(|candidate| candidate.id == id)
        .ok_or_else(|| AppError::Other(format!("Skill {id} was not found after writing to disk")))
}

fn toggle_global_skill_for(db: &Db, skill_id: &str, enabled: bool) -> Result<(), AppError> {
    let known = crate::skills::discover(db.config_dir(), None);
    if !known.iter().any(|skill| skill.id == skill_id) {
        return Err(AppError::denied(format!(
            "Skill {skill_id} was not found on disk"
        )));
    }
    db.set_global_skill_enabled(skill_id, enabled)
}

fn toggle_project_skill_for(
    db: &Db,
    project_id: &str,
    skill_id: &str,
    enabled: bool,
) -> Result<(), AppError> {
    let project = db.project(project_id)?;
    let known = crate::skills::discover(db.config_dir(), Some(&project));
    if !known.iter().any(|skill| skill.id == skill_id) {
        return Err(AppError::denied(format!(
            "Skill {skill_id} was not found on disk"
        )));
    }
    db.set_project_skill_enabled(project_id, skill_id, enabled)
}

fn delete_skill_for(db: &Db, skill_id: &str) -> Result<(), AppError> {
    let projects = db.projects()?;
    let (skill, _) = crate::skills::resolve_skill(db.config_dir(), &projects, skill_id)?;
    crate::skills::delete(db.config_dir(), &projects, skill_id)?;
    match skill.scope.as_str() {
        "global" => db.set_global_skill_enabled(skill_id, false)?,
        "project" => {
            if let Some(project_id) = skill.project_id.as_deref() {
                db.set_project_skill_enabled(project_id, skill_id, false)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn fork_skill_to_project_for(db: &Db, skill_id: &str, project_id: &str) -> Result<Skill, AppError> {
    let projects = db.projects()?;
    let forked = crate::skills::fork_to_project(db.config_dir(), &projects, skill_id, project_id)?;
    db.set_project_skill_enabled(project_id, skill_id, false)?;
    db.set_project_skill_enabled(project_id, &forked.id, true)?;
    with_enablement(db, forked)
}

#[tauri::command]
pub fn list_skills(
    state: State<'_, AppState>,
    project_id: Option<String>,
) -> Result<Vec<Skill>, AppError> {
    let project = match project_id.as_deref() {
        Some(project_id) => Some(state.db.project(project_id)?),
        None => None,
    };
    list_skills_for(&state.db, project.as_ref())
}

#[tauri::command]
pub fn list_all_skills(state: State<'_, AppState>) -> Result<Vec<Skill>, AppError> {
    let projects = state.db.projects()?;
    Ok(crate::skills::discover_all(
        state.db.config_dir(),
        &projects,
    ))
}

#[tauri::command]
pub fn create_skill(
    app: AppHandle,
    state: State<'_, AppState>,
    input: CreateSkillInput,
) -> Result<Skill, AppError> {
    let scope = input.scope.trim();
    if scope == "project" {
        let project_id = input
            .project_id
            .as_deref()
            .ok_or_else(|| AppError::Other("A project id is required".into()))?;
        state.db.project(project_id)?;
    }
    let skill = crate::skills::create(
        state.db.config_dir(),
        scope,
        input.project_id.as_deref(),
        &input.slug,
        &input.name,
        &input.description,
        &input.instructions,
    )?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, skill.project_id.as_deref()),
        || {
            state.db.log_audit(
                None,
                skill.project_id.as_deref(),
                "skill_created",
                &skill.name,
            )
        },
    );
    let skill = with_enablement(&state.db, skill)?;
    Ok(skill)
}

#[tauri::command]
pub fn update_skill(
    app: AppHandle,
    state: State<'_, AppState>,
    input: UpdateSkillInput,
) -> Result<Skill, AppError> {
    let projects = state.db.projects()?;
    let skill = crate::skills::update(
        state.db.config_dir(),
        &projects,
        &input.skill_id,
        &input.name,
        &input.description,
        &input.instructions,
    )?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, skill.project_id.as_deref()),
        || {
            state.db.log_audit(
                None,
                skill.project_id.as_deref(),
                "skill_updated",
                &skill.name,
            )
        },
    );
    let skill = with_enablement(&state.db, skill)?;
    Ok(skill)
}

#[tauri::command]
pub fn delete_skill(
    app: AppHandle,
    state: State<'_, AppState>,
    skill_id: String,
) -> Result<(), AppError> {
    let projects = state.db.projects()?;
    let (skill, _) = crate::skills::resolve_skill(state.db.config_dir(), &projects, &skill_id)?;
    delete_skill_for(&state.db, &skill_id)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, skill.project_id.as_deref()),
        || {
            state.db.log_audit(
                None,
                skill.project_id.as_deref(),
                "skill_deleted",
                &skill.name,
            )
        },
    );
    Ok(())
}

#[tauri::command]
pub fn duplicate_skill(
    app: AppHandle,
    state: State<'_, AppState>,
    skill_id: String,
    new_slug: String,
) -> Result<Skill, AppError> {
    let projects = state.db.projects()?;
    let skill = crate::skills::duplicate(state.db.config_dir(), &projects, &skill_id, &new_slug)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, skill.project_id.as_deref()),
        || {
            state.db.log_audit(
                None,
                skill.project_id.as_deref(),
                "skill_duplicated",
                &skill.name,
            )
        },
    );
    let skill = with_enablement(&state.db, skill)?;
    Ok(skill)
}

#[tauri::command]
pub fn import_skill_file(
    app: AppHandle,
    state: State<'_, AppState>,
    scope: String,
    project_id: Option<String>,
    source_path: String,
    slug: Option<String>,
) -> Result<Skill, AppError> {
    if scope.trim() == "project" {
        let project_id = project_id
            .as_deref()
            .ok_or_else(|| AppError::Other("A project id is required".into()))?;
        state.db.project(project_id)?;
    }
    let skill = crate::skills::import_file(
        state.db.config_dir(),
        scope.trim(),
        project_id.as_deref(),
        Path::new(&source_path),
        slug.as_deref(),
    )?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, skill.project_id.as_deref()),
        || {
            state.db.log_audit(
                None,
                skill.project_id.as_deref(),
                "skill_imported",
                &skill.name,
            )
        },
    );
    let skill = with_enablement(&state.db, skill)?;
    Ok(skill)
}

#[tauri::command]
pub fn fork_skill_to_project(
    app: AppHandle,
    state: State<'_, AppState>,
    skill_id: String,
    project_id: String,
) -> Result<Skill, AppError> {
    let skill = fork_skill_to_project_for(&state.db, &skill_id, &project_id)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, Some(&project_id)),
        || {
            state
                .db
                .log_audit(None, Some(&project_id), "skill_forked", &skill.name)
        },
    );
    Ok(skill)
}

#[tauri::command]
pub fn toggle_global_skill(
    app: AppHandle,
    state: State<'_, AppState>,
    skill_id: String,
    enabled: bool,
) -> Result<(), AppError> {
    toggle_global_skill_for(&state.db, &skill_id, enabled)?;
    invalidate_project_context(&app, &state, None);
    Ok(())
}

#[tauri::command]
pub fn toggle_project_skill(
    app: AppHandle,
    state: State<'_, AppState>,
    project_id: String,
    skill_id: String,
    enabled: bool,
) -> Result<(), AppError> {
    toggle_project_skill_for(&state.db, &project_id, &skill_id, enabled)?;
    invalidate_project_context(&app, &state, Some(&project_id));
    Ok(())
}

#[tauri::command]
pub fn list_prompts(
    state: State<'_, AppState>,
    project_id: Option<String>,
) -> Result<Vec<PromptRecord>, AppError> {
    let project = match project_id.as_deref() {
        Some(project_id) => Some(state.db.project(project_id)?),
        None => None,
    };
    Ok(crate::slash::list_prompts(
        state.db.config_dir(),
        project.as_ref(),
    ))
}

#[tauri::command]
pub fn create_prompt(
    app: AppHandle,
    state: State<'_, AppState>,
    input: CreatePromptInput,
) -> Result<PromptRecord, AppError> {
    let scope = input.scope.trim();
    if scope == "project" {
        let project_id = input
            .project_id
            .as_deref()
            .ok_or_else(|| AppError::Other("A project id is required".into()))?;
        state.db.project(project_id)?;
    }
    let prompt = crate::slash::create_prompt(
        state.db.config_dir(),
        scope,
        input.project_id.as_deref(),
        &input.slug,
        &input.description,
        input.argument_hint.as_deref(),
        &input.body,
    )?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, prompt.project_id.as_deref()),
        || {
            state.db.log_audit(
                None,
                prompt.project_id.as_deref(),
                "prompt_created",
                &prompt.name,
            )
        },
    );
    Ok(prompt)
}

#[tauri::command]
pub fn update_prompt(
    app: AppHandle,
    state: State<'_, AppState>,
    input: UpdatePromptInput,
) -> Result<PromptRecord, AppError> {
    let projects = state.db.projects()?;
    let prompt = crate::slash::update_prompt(
        state.db.config_dir(),
        &projects,
        &input.prompt_id,
        &input.description,
        input.argument_hint.as_deref(),
        &input.body,
    )?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, prompt.project_id.as_deref()),
        || {
            state.db.log_audit(
                None,
                prompt.project_id.as_deref(),
                "prompt_updated",
                &prompt.name,
            )
        },
    );
    Ok(prompt)
}

#[tauri::command]
pub fn delete_prompt(
    app: AppHandle,
    state: State<'_, AppState>,
    prompt_id: String,
) -> Result<(), AppError> {
    let projects = state.db.projects()?;
    let prompt = crate::slash::delete_prompt(state.db.config_dir(), &projects, &prompt_id)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, prompt.project_id.as_deref()),
        || {
            state.db.log_audit(
                None,
                prompt.project_id.as_deref(),
                "prompt_deleted",
                &prompt.name,
            )
        },
    );
    Ok(())
}

#[tauri::command]
pub fn get_proxy_config(state: State<'_, AppState>) -> Result<ProxyConfig, AppError> {
    state.db.get_proxy_config()
}

#[tauri::command]
pub fn set_proxy_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: ProxyConfig,
) -> Result<ProxyConfig, AppError> {
    let saved = state.db.set_proxy_config(&config)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, None),
        || {
            state.db.log_audit(
                None,
                None,
                "proxy_config_updated",
                &format!(
                    "http={}, https={}, ca={}",
                    !saved.http_proxy.is_empty(),
                    !saved.https_proxy.is_empty(),
                    !saved.ca_bundle_path.is_empty()
                ),
            )
        },
    );
    Ok(saved)
}

#[tauri::command]
pub async fn test_proxy_connection(
    state: State<'_, AppState>,
    url: Option<String>,
) -> Result<String, AppError> {
    let proxy = state.db.get_proxy_config()?;
    let target = url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://api.openai.com");
    crate::connections::test_proxy_connection(target, &proxy).await
}

#[tauri::command]
pub fn get_security_status(state: State<'_, AppState>) -> Result<SecurityStatus, AppError> {
    Ok(SecurityStatus {
        encryption_backend: state.db.encryption_backend().to_string(),
        os_confinement: crate::os_sandbox::confinement_label().to_string(),
        secrets_encrypted: true,
    })
}

#[tauri::command]
pub fn list_audit_events(
    state: State<'_, AppState>,
    limit: Option<usize>,
    kind: Option<String>,
    query: Option<String>,
    session_id: Option<String>,
    project_id: Option<String>,
) -> Result<Vec<AuditEvent>, AppError> {
    let capped = limit.unwrap_or(200).clamp(1, 5000);
    state.db.audit_events_filtered(
        kind.as_deref(),
        query.as_deref(),
        session_id.as_deref(),
        project_id.as_deref(),
        capped,
    )
}

#[tauri::command]
pub fn list_audit_kinds(state: State<'_, AppState>) -> Result<Vec<String>, AppError> {
    state.db.audit_event_kinds()
}

#[tauri::command]
pub fn export_audit_log(
    state: State<'_, AppState>,
    path: String,
    format: String,
    kind: Option<String>,
    query: Option<String>,
    limit: Option<usize>,
) -> Result<usize, AppError> {
    let trimmed_path = path.trim();
    if trimmed_path.is_empty() {
        return Err(AppError::Other("Export path cannot be empty".into()));
    }
    let fmt = format.trim().to_lowercase();
    if fmt != "csv" && fmt != "jsonl" {
        return Err(AppError::Other(format!(
            "Unsupported audit export format: {format}"
        )));
    }
    let capped = limit.unwrap_or(1000).clamp(1, 5000);
    let events =
        state
            .db
            .audit_events_filtered(kind.as_deref(), query.as_deref(), None, None, capped)?;
    let content = if fmt == "csv" {
        crate::export::format_audit_csv(&events)
    } else {
        crate::export::format_audit_jsonl(&events)?
    };
    crate::skills::atomic_write(Path::new(trimmed_path), &content)?;
    let count = events.len();
    let _ = state
        .db
        .log_audit(None, None, "audit_exported", &format!("{fmt} ({count})"));
    Ok(count)
}

#[tauri::command]
pub fn search_messages(
    state: State<'_, AppState>,
    query: String,
    project_id: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<SearchHit>, AppError> {
    state
        .db
        .search_messages_fts(&query, project_id.as_deref(), limit.unwrap_or(20))
}

#[tauri::command]
pub fn list_session_checkpoints(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<crate::checkpoints::TurnCheckpoint>, AppError> {
    state.db.list_session_checkpoints(&session_id)
}

#[tauri::command]
pub fn rollback_checkpoint(
    state: State<'_, AppState>,
    checkpoint_id: String,
) -> Result<usize, AppError> {
    let cp = state.db.get_turn_checkpoint(&checkpoint_id)?;
    let session = state.db.get_session(&cp.session_id)?;
    let folders = session
        .project_id
        .as_deref()
        .and_then(|pid| state.db.project(pid).ok())
        .map(|p| p.folders)
        .unwrap_or_default();
    let sandbox_paths = crate::sandbox::build(
        &state.config_dir,
        &state.runtime_dir,
        &session.id,
        &session.execution_mode,
        &folders,
        &[],
        &[],
    )?;
    let restored = crate::checkpoints::rollback_changes(
        &cp.files,
        &sandbox_paths.write_roots,
        &sandbox_paths.deny_roots,
    )?;
    let _ = state.db.log_audit(
        Some(&session.id),
        session.project_id.as_deref(),
        "checkpoint_rolled_back",
        &format!("{} ({restored} file(s))", cp.id),
    );
    Ok(restored)
}

#[tauri::command]
pub fn fork_session(
    state: State<'_, AppState>,
    session_id: String,
    message_id: String,
) -> Result<Session, AppError> {
    let forked = state.db.fork_session(&session_id, &message_id)?;
    let _ = state.db.log_audit(
        Some(&forked.id),
        forked.project_id.as_deref(),
        "session_forked",
        &format!("from {session_id} at {message_id}"),
    );
    Ok(forked)
}

#[tauri::command]
pub fn truncate_session_from_message(
    state: State<'_, AppState>,
    session_id: String,
    message_id: String,
) -> Result<usize, AppError> {
    state.pool.drop_session(&session_id);
    let deleted = state
        .db
        .truncate_session_from_message(&session_id, &message_id)?;
    let _ = state.db.log_audit(
        Some(&session_id),
        None,
        "session_truncated",
        &format!("from {message_id} ({deleted} deleted)"),
    );
    Ok(deleted)
}

#[tauri::command]
pub fn batch_dlp_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    folder_path: String,
    output_dir: String,
    mode: String,
) -> Result<serde_json::Value, AppError> {
    let session = state.db.get_session(&session_id)?;
    let deny_roots =
        crate::sandbox::forbidden_roots(&state.config_dir, &state.runtime_dir, &session.id);
    let in_path = Path::new(folder_path.trim());
    let out_path = Path::new(output_dir.trim());
    let safe_in = crate::os_sandbox::validate_task_cwd(in_path, &[], &deny_roots)?;
    let safe_out_parent = out_path.parent().unwrap_or(out_path);
    if safe_out_parent.exists() {
        let _ = crate::os_sandbox::validate_task_cwd(safe_out_parent, &[], &deny_roots)?;
    }

    let policy = state.db.project_masking(session.project_id.as_deref())?;
    let existing = state.db.list_session_vault(&session.id)?;
    let mut vault = masking::SessionVault::from_entries(&session.id, &existing);
    let result = crate::office_engine::batch_dlp_folder(
        &safe_in,
        out_path,
        mode.trim(),
        &policy,
        &mut vault,
    )?;
    let created = vault.take_new_entries();
    if !created.is_empty() {
        state.db.insert_vault_entries(&created)?;
        let all = state.db.list_session_vault(&session.id)?;
        let _ = tauri::Emitter::emit(
            &app,
            "session-vault-updated",
            serde_json::json!({
                "sessionId": session.id,
                "entries": all,
            }),
        );
    }
    let _ = state.db.log_audit(
        Some(&session.id),
        session.project_id.as_deref(),
        "batch_dlp_completed",
        &format!(
            "{}: {} file(s)",
            mode.trim(),
            result["processedFiles"].as_u64().unwrap_or(0)
        ),
    );
    Ok(result)
}

#[tauri::command]
pub fn get_usage_analytics(state: State<'_, AppState>) -> Result<UsageAnalytics, AppError> {
    state.db.usage_analytics()
}

#[tauri::command]
pub fn get_desktop_notifications(state: State<'_, AppState>) -> Result<bool, AppError> {
    state.db.get_desktop_notifications()
}

#[tauri::command]
pub fn set_desktop_notifications(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, AppError> {
    let saved = state.db.set_desktop_notifications(enabled)?;
    let _ = state.db.log_audit(
        None,
        None,
        "desktop_notifications_updated",
        if saved { "on" } else { "off" },
    );
    Ok(saved)
}

#[tauri::command]
pub fn get_monthly_budget(state: State<'_, AppState>) -> Result<Option<f64>, AppError> {
    state.db.get_monthly_budget()
}

#[tauri::command]
pub fn set_monthly_budget(
    state: State<'_, AppState>,
    budget: Option<f64>,
) -> Result<Option<f64>, AppError> {
    let saved = state.db.set_monthly_budget(budget)?;
    let _ = state.db.log_audit(
        None,
        None,
        "monthly_budget_updated",
        &saved
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "off".into()),
    );
    Ok(saved)
}

#[tauri::command]
pub fn export_session_markdown(
    state: State<'_, AppState>,
    session_id: String,
    path: String,
    unmask: bool,
) -> Result<usize, AppError> {
    let trimmed_path = path.trim();
    if trimmed_path.is_empty() {
        return Err(AppError::Other("Export path cannot be empty".into()));
    }
    let session = state.db.get_session(&session_id)?;
    let project_name = session
        .project_id
        .as_deref()
        .and_then(|pid| state.db.project(pid).ok())
        .map(|proj| proj.name);
    let messages = state.db.messages(&session.id)?;
    let vault = if unmask {
        let entries = state.db.list_session_vault(&session.id)?;
        Some(masking::SessionVault::from_entries(&session.id, &entries))
    } else {
        None
    };
    let markdown = crate::export::format_session_markdown(
        &session,
        project_name.as_deref(),
        &messages,
        vault.as_ref(),
    );
    crate::skills::atomic_write(Path::new(trimmed_path), &markdown)?;
    let mode_label = if unmask { "unmasked" } else { "masked" };
    let count = messages.len();
    let _ = state.db.log_audit(
        Some(&session.id),
        session.project_id.as_deref(),
        "session_exported",
        &format!("{mode_label} ({count} messages)"),
    );
    Ok(count)
}

#[tauri::command]
pub fn set_mcp_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: String,
    enabled: bool,
) -> Result<(), AppError> {
    state.db.set_mcp_enabled(&server_id, enabled)?;
    invalidate_project_context(&app, &state, None);
    Ok(())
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
    app: AppHandle,
    state: State<'_, AppState>,
    input: McpServerInput,
) -> Result<McpServer, AppError> {
    let server = state.db.upsert_mcp_server(&input)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, None),
        || state.db.log_audit(None, None, "mcp_saved", &server.id),
    );
    Ok(server)
}

#[tauri::command]
pub fn delete_mcp_server(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: String,
) -> Result<(), AppError> {
    state.db.delete_mcp_server(&server_id)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, None),
        || state.db.log_audit(None, None, "mcp_deleted", &server_id),
    );
    Ok(())
}

fn import_mcp_json_for(db: &Db, json: &str) -> Result<Vec<McpServer>, AppError> {
    let parsed = mcp_registry::parse_mcp_json(json)?;
    db.upsert_mcp_servers(&parsed)
}

/// Appends pasted MCP servers to the owned catalog. Every import gets fresh
/// `mcp-<uuid>` ids, stays enabled and managed, and touches no project or
/// session; existing rows are never replaced or deleted.
#[tauri::command]
pub fn import_mcp_json(
    app: AppHandle,
    state: State<'_, AppState>,
    json: String,
) -> Result<Vec<McpServer>, AppError> {
    let saved = import_mcp_json_for(&state.db, &json)?;
    if !saved.is_empty() {
        invalidate_then_audit(
            || invalidate_project_context(&app, &state, None),
            || {
                state.db.log_audit(
                    None,
                    None,
                    "mcp_imported",
                    &format!("{} server(s)", saved.len()),
                )
            },
        );
    }
    Ok(saved)
}

#[tauri::command]
pub fn set_builtin_tool_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
    enabled: bool,
) -> Result<(), AppError> {
    builtin::set_enabled(&state.db, &tool_id, enabled)?;
    invalidate_then_audit(
        || invalidate_project_context(&app, &state, None),
        || {
            state
                .db
                .log_audit(None, None, "builtin_tool", &format!("{tool_id}: {enabled}"))
        },
    );
    Ok(())
}

#[tauri::command]
pub async fn get_pi_status(state: State<'_, AppState>) -> Result<PiStatus, AppError> {
    // The first call probes the login shell (up to 4 s on unix) and runs
    // `pi --version`; keep it off the UI thread.
    let db = state.db.clone();
    let status = tauri::async_runtime::spawn_blocking(move || {
        let connection_id = db.active_connection_id()?.unwrap_or_default();
        Ok::<_, AppError>(pi_bridge::detect_status_for(
            &db,
            &connection_id,
            &pi_bridge::probe_agent_dir(db.config_dir()),
        ))
    })
    .await
    .map_err(|err| AppError::Other(format!("pi status task failed: {err}")))?;
    status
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
pub fn get_masking_policy(
    state: State<'_, AppState>,
    project_id: Option<String>,
) -> Result<masking::MaskingPolicy, AppError> {
    state.db.project_masking(project_id.as_deref())
}

#[tauri::command]
pub fn set_masking_policy(
    state: State<'_, AppState>,
    project_id: Option<String>,
    policy: masking::MaskingPolicy,
) -> Result<masking::MaskingPolicy, AppError> {
    match project_id.as_deref() {
        Some(project_id) => state.db.set_project_masking(project_id, &policy)?,
        None => state
            .db
            .set_setting(crate::db::MASKING_SETTING, &serde_json::to_string(&policy)?)?,
    }
    state.db.log_audit(
        None,
        project_id.as_deref(),
        "masking_updated",
        &serde_json::to_string(&policy)?,
    )?;
    Ok(policy)
}

#[tauri::command]
pub fn get_session_vault(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<crate::models::VaultEntry>, AppError> {
    state.db.list_session_vault(&session_id)
}

#[tauri::command]
pub fn add_vault_term(
    state: State<'_, AppState>,
    session_id: String,
    original: String,
    category: Option<String>,
) -> Result<Vec<crate::models::VaultEntry>, AppError> {
    let trimmed = original.trim();
    if trimmed.is_empty() {
        return Err(AppError::Other("Protected term cannot be empty".into()));
    }
    // Verify session exists before writing.
    let _ = state.db.get_session(&session_id)?;
    let existing = state.db.list_session_vault(&session_id)?;
    let mut vault = masking::SessionVault::from_entries(&session_id, &existing);
    let cat = category
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .unwrap_or("TERM");
    vault.token_for(trimmed, cat, "manual");
    let created = vault.take_new_entries();
    state.db.insert_vault_entries(&created)?;
    state.db.list_session_vault(&session_id)
}

#[tauri::command]
pub fn remove_vault_entry(
    state: State<'_, AppState>,
    session_id: String,
    token: String,
) -> Result<Vec<crate::models::VaultEntry>, AppError> {
    state.db.remove_vault_entry(&session_id, token.trim())?;
    state.db.list_session_vault(&session_id)
}

#[tauri::command]
pub fn get_smart_dlp_status(
    state: State<'_, AppState>,
) -> Result<crate::models::SmartDlpStatus, AppError> {
    Ok(crate::smart_dlp::status(&state.config_dir))
}

#[tauri::command]
pub async fn install_smart_dlp_model(
    app: AppHandle,
    state: State<'_, AppState>,
    model_id: Option<String>,
) -> Result<crate::models::SmartDlpStatus, AppError> {
    let config_dir = state.config_dir.clone();
    let app_handle = app.clone();
    let status =
        crate::smart_dlp::install_model(&config_dir, model_id.as_deref(), move |stage, percent| {
            let _ = tauri::Emitter::emit(
                &app_handle,
                "dlp-download-progress",
                serde_json::json!({ "stage": stage, "percent": percent }),
            );
        })
        .await?;
    let _ = state.db.log_audit(
        None,
        None,
        "smart_dlp_installed",
        &serde_json::json!({
            "modelId": status.active_model_id,
            "model": status.model_name,
            "diskBytes": status.disk_bytes,
        })
        .to_string(),
    );
    Ok(status)
}

#[tauri::command]
pub fn select_smart_dlp_model(
    state: State<'_, AppState>,
    model_id: String,
) -> Result<crate::models::SmartDlpStatus, AppError> {
    let status = crate::smart_dlp::select_model(&state.config_dir, &model_id)?;
    let _ = state.db.log_audit(
        None,
        None,
        "smart_dlp_selected",
        &serde_json::json!({ "modelId": status.active_model_id }).to_string(),
    );
    Ok(status)
}

#[tauri::command]
pub fn remove_smart_dlp_model(
    state: State<'_, AppState>,
    model_id: Option<String>,
) -> Result<crate::models::SmartDlpStatus, AppError> {
    let status = crate::smart_dlp::remove_model(&state.config_dir, model_id.as_deref())?;
    let _ = state.db.log_audit(
        None,
        None,
        "smart_dlp_removed",
        &serde_json::json!({ "modelId": model_id }).to_string(),
    );
    Ok(status)
}

#[tauri::command]
pub async fn import_local_smart_dlp_model(
    app: AppHandle,
    state: State<'_, AppState>,
    request: crate::models::ImportLocalDlpRequest,
) -> Result<crate::models::SmartDlpStatus, AppError> {
    let config_dir = state.config_dir.clone();
    let app_handle = app.clone();
    let status =
        crate::smart_dlp::import_local_model(&config_dir, request, move |stage, percent| {
            let _ = tauri::Emitter::emit(
                &app_handle,
                "dlp-download-progress",
                serde_json::json!({ "stage": stage, "percent": percent }),
            );
        })
        .await?;
    let _ = state.db.log_audit(
        None,
        None,
        "smart_dlp_imported_local",
        &serde_json::json!({ "modelId": status.active_model_id }).to_string(),
    );
    Ok(status)
}

#[tauri::command]
pub fn save_presidio_smart_dlp_endpoint(
    state: State<'_, AppState>,
    request: crate::models::SavePresidioEndpointRequest,
) -> Result<crate::models::SmartDlpStatus, AppError> {
    let status = crate::smart_dlp::save_presidio_endpoint(&state.config_dir, request)?;
    let _ = state.db.log_audit(
        None,
        None,
        "smart_dlp_saved_presidio",
        &serde_json::json!({ "modelId": status.active_model_id }).to_string(),
    );
    Ok(status)
}

#[tauri::command]
pub async fn test_smart_dlp_model(
    state: State<'_, AppState>,
    model_id: Option<String>,
    sample_text: String,
) -> Result<crate::models::DlpTestResult, AppError> {
    let config_dir = state.config_dir.clone();
    tokio::task::spawn_blocking(move || {
        crate::smart_dlp::test_model(&config_dir, model_id.as_deref(), &sample_text)
    })
    .await
    .map_err(|e| AppError::Other(format!("Smart DLP test task failed: {e}")))?
}

#[tauri::command]
pub fn get_warm_spare(state: State<'_, AppState>) -> Result<bool, AppError> {
    state.db.pi_warm_spare_enabled()
}

/// Turn the warm spare on or off. Turning it off also retires a spare that is
/// already running, so the setting takes effect without waiting for a turn.
#[tauri::command]
pub fn set_warm_spare(state: State<'_, AppState>, enabled: bool) -> Result<bool, AppError> {
    write_warm_spare(&state.db, &state.pool, enabled)
}

fn write_warm_spare(
    db: &crate::db::Db,
    pool: &pi_pool::PiPool,
    enabled: bool,
) -> Result<bool, AppError> {
    db.set_setting(pi_pool::WARM_SPARE_SETTING, if enabled { "1" } else { "0" })?;
    if !enabled {
        pool.drop_spare();
    }
    db.log_audit(None, None, "warm_spare", if enabled { "1" } else { "0" })?;
    Ok(enabled)
}

#[tauri::command]
pub fn upsert_model_connection(
    app: AppHandle,
    state: State<'_, AppState>,
    input: ModelConnectionInput,
) -> Result<ModelConnection, AppError> {
    let connection = state.db.upsert_model_connection(&input)?;
    invalidate_then_audit(
        || invalidate_connection_context(&app, &state, &connection.id),
        || {
            state
                .db
                .log_audit(None, None, "model_connection_saved", &connection.id)
        },
    );
    Ok(connection)
}

#[tauri::command]
pub fn delete_model_connection(
    app: AppHandle,
    state: State<'_, AppState>,
    connection_id: String,
) -> Result<(), AppError> {
    state.db.delete_model_connection(&connection_id)?;
    invalidate_then_audit(
        || invalidate_connection_context(&app, &state, &connection_id),
        || {
            state
                .db
                .log_audit(None, None, "model_connection_deleted", &connection_id)
        },
    );
    Ok(())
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
    let proxy = state.db.get_proxy_config().unwrap_or_default();
    crate::connections::fetch_remote_models_with_proxy(&base_url, &key, &protocol, Some(&proxy))
        .await
}

#[tauri::command]
pub fn start_provider_oauth(
    app: AppHandle,
    provider: String,
) -> Result<crate::oauth::OAuthEvent, AppError> {
    let state = app.state::<AppState>();
    let config_dir = state.db.config_dir().to_path_buf();
    let proxy = state.db.get_proxy_config().unwrap_or_default();
    crate::oauth::start(&app, &config_dir, &provider, &proxy)
}

#[tauri::command]
pub fn submit_provider_oauth(
    app: AppHandle,
    provider: String,
    value: String,
) -> Result<(), AppError> {
    crate::oauth::submit_value(&app, &provider, &value)
}

#[tauri::command]
pub fn cancel_provider_oauth(app: AppHandle, provider: String) -> Result<(), AppError> {
    crate::oauth::cancel(&app, &provider)
}

#[tauri::command]
pub async fn check_provider_auth(
    state: State<'_, AppState>,
    provider: String,
) -> Result<crate::oauth::OAuthStatus, AppError> {
    let proxy = state.db.get_proxy_config().unwrap_or_default();
    crate::oauth::check_provider_auth(state.db.config_dir(), &provider, &proxy).await
}

#[tauri::command]
pub fn logout_provider(state: State<'_, AppState>, provider: String) -> Result<(), AppError> {
    crate::oauth::logout(state.db.config_dir(), &provider)
}

#[tauri::command]
pub async fn discover_provider_models(
    state: State<'_, AppState>,
    connection_id: String,
) -> Result<Vec<crate::model_catalog::PiCatalogModel>, AppError> {
    crate::model_catalog::discover_and_save(&state.db, state.db.config_dir(), &connection_id).await
}

#[tauri::command]
pub async fn fetch_remote_model_catalog(
    state: State<'_, AppState>,
    base_url: String,
    api_key: String,
    protocol: String,
    provider: String,
    connection_id: Option<String>,
) -> Result<Vec<crate::connections::RemoteModel>, AppError> {
    let key = if api_key.trim().is_empty() {
        connection_id
            .and_then(|id| state.db.model_connection_with_key(&id).ok())
            .map(|connection| connection.api_key)
            .unwrap_or_default()
    } else {
        api_key
    };
    let proxy = state.db.get_proxy_config().unwrap_or_default();
    crate::connections::fetch_model_catalog_with_proxy(
        &base_url,
        &key,
        &protocol,
        &provider,
        Some(&proxy),
    )
    .await
}

/// `/learn [focus]` is a builtin prompt, not a user prompt template.
fn learn_focus(text: &str) -> Option<String> {
    let rest = text.trim().strip_prefix("/learn")?;
    if rest.is_empty() {
        return Some(String::new());
    }
    if rest.chars().next().is_some_and(char::is_whitespace) {
        Some(rest.trim().to_string())
    } else {
        None
    }
}

pub(crate) fn apply_learning_proposal_once(
    db: &Db,
    session_id: &str,
    message_id: &str,
    proposal_json: &str,
) -> Result<learn::ApplyReport, AppError> {
    if !db.message_belongs_to_session(message_id, session_id)? {
        return Err(AppError::Other(
            "Learning proposal message does not belong to this session".into(),
        ));
    }
    if db.applied_proposal(message_id)?.is_some() {
        return Err(AppError::Other(
            "This learning proposal was already applied".into(),
        ));
    }
    let session = db.get_session(session_id)?;
    let report = learn::apply(db, &session, proposal_json)?;
    let report_json = serde_json::to_string(&report)?;
    db.record_applied_proposal(message_id, session_id, &report_json)?;
    Ok(report)
}

#[tauri::command]
pub fn apply_learning_proposal(
    state: State<'_, AppState>,
    session_id: String,
    message_id: String,
    proposal_json: String,
) -> Result<learn::ApplyReport, AppError> {
    apply_learning_proposal_once(&state.db, &session_id, &message_id, &proposal_json)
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
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    goal: Option<String>,
) -> Result<Session, AppError> {
    let goal = goal
        .map(|goal| goal.trim().chars().take(500).collect::<String>())
        .filter(|goal| !goal.is_empty());
    state.db.set_session_goal(&session_id, goal.as_deref())?;
    let session = state.db.get_session(&session_id)?;
    // The goal is the top layer of the system prompt and part of the revision.
    invalidate_then_audit(
        || invalidate_session_context(&app, &state, &session_id),
        || {
            state.db.log_audit(
                Some(&session_id),
                session.project_id.as_deref(),
                "session_goal",
                goal.as_deref().unwrap_or(""),
            )
        },
    );
    Ok(session)
}

#[tauri::command]
pub fn list_side_questions(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<SideQuestion>, AppError> {
    state.db.side_questions(&session_id)
}

#[tauri::command]
pub fn list_background_tasks(
    state: State<'_, AppState>,
    session_id: String,
) -> Vec<crate::bg_tasks::BgTask> {
    state.bg_tasks.list_for_session(&session_id)
}

#[tauri::command]
pub fn kill_background_task(
    state: State<'_, AppState>,
    session_id: String,
    task_id: String,
) -> Result<crate::bg_tasks::BgTask, AppError> {
    state.bg_tasks.kill_task(&session_id, &task_id)
}

/// `/btw` answers from project context without touching the main history.
async fn mask_for_session(
    app: &AppHandle,
    db: &std::sync::Arc<Db>,
    config_dir: &std::path::Path,
    session_id: &str,
    raw: &str,
    policy: &masking::MaskingPolicy,
) -> Result<masking::MaskOutcome, AppError> {
    if !policy.reversible {
        return Ok(masking::mask_with(raw, policy));
    }
    let db_clone = db.clone();
    let cfg = config_dir.to_path_buf();
    let sid = session_id.to_string();
    let input = raw.to_string();
    let pol = *policy;

    let (outcome, all_entries, created_any) = tokio::task::spawn_blocking(move || {
        let existing = db_clone.list_session_vault(&sid)?;
        let mut vault = masking::SessionVault::from_entries(&sid, &existing);
        let glossary = db_clone
            .get_session(&sid)
            .ok()
            .and_then(|s| s.project_id)
            .and_then(|pid| db_clone.project(&pid).ok())
            .map(|p| crate::office_engine::load_project_dlp_glossary(&p.folders))
            .unwrap_or_default();
        let mut ner_error: Option<AppError> = None;
        let run_ner = pol.smart_entities && crate::smart_dlp::status(&cfg).installed;
        let outcome = if run_ner || !glossary.is_empty() {
            masking::mask_with_vault(
                &input,
                &pol,
                &mut vault,
                Some(|slice: &str| {
                    let mut spans = Vec::new();
                    for (term, category) in &glossary {
                        if term.is_empty() {
                            continue;
                        }
                        let mut offset = 0usize;
                        while let Some(pos) = slice[offset..].find(term.as_str()) {
                            let start = offset + pos;
                            let end = start + term.len();
                            spans.push(masking::DetectedSpan {
                                start,
                                end,
                                category: category.clone(),
                                source: "glossary",
                            });
                            offset = end;
                        }
                    }
                    if run_ner && ner_error.is_none() {
                        match crate::smart_dlp::detect_entities(&cfg, slice) {
                            Ok(ner_spans) => spans.extend(ner_spans),
                            Err(err) => {
                                ner_error = Some(err);
                            }
                        }
                    }
                    spans
                }),
            )
        } else {
            masking::mask_with_vault::<fn(&str) -> Vec<masking::DetectedSpan>>(
                &input, &pol, &mut vault, None,
            )
        };
        if let Some(err) = ner_error {
            return Err(err);
        }
        let created = vault.take_new_entries();
        let created_any = !created.is_empty();
        if created_any {
            db_clone.insert_vault_entries(&created)?;
        }
        let all = if created_any {
            db_clone.list_session_vault(&sid)?
        } else {
            existing
        };
        Ok::<_, AppError>((outcome, all, created_any))
    })
    .await
    .map_err(|err| AppError::Other(format!("Masking worker failed: {err}")))??;

    if created_any {
        let _ = tauri::Emitter::emit(
            app,
            "session-vault-updated",
            serde_json::json!({
                "sessionId": session_id,
                "entries": all_entries,
            }),
        );
    }
    Ok(outcome)
}

#[tauri::command]
pub async fn run_side_question(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    question: String,
) -> Result<SideQuestion, AppError> {
    let db = state.db.clone();
    let session = db.get_session(&session_id)?;
    let project = match session.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    // The project's masking categories cover the question and the answer: a
    // `/btw` exchange is stored and rendered like any other turn.
    let masking_policy = db.project_masking(session.project_id.as_deref())?;
    let masked = mask_for_session(
        &app,
        &db,
        &state.config_dir,
        &session_id,
        question.trim(),
        &masking_policy,
    )
    .await?;
    let question = masked.text.trim().to_string();
    if question.is_empty() {
        return Err(AppError::Other("Empty side question".into()));
    }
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
    pi_bridge::validate_ready(
        &db,
        &btw_connection_id,
        &btw_model_id,
        &pi_bridge::probe_agent_dir(db.config_dir()),
    )?;
    let empty_overrides = std::collections::BTreeMap::new();
    let builtin_policy = builtin::policy_for(
        &db,
        project
            .as_ref()
            .map(|project| &project.builtin_overrides)
            .unwrap_or(&empty_overrides),
    )?;
    let snapshot = customizations::build_session(&db, project.as_ref(), &[])?;
    let system_addendum = snapshot.system_prompt;
    let project_folders = project
        .as_ref()
        .map(|project| project.folders.clone())
        .unwrap_or_default();
    let project_name = project.as_ref().map(|project| project.name.clone());
    let project_id = project.as_ref().map(|project| project.id.clone());

    let history = recent_history(&db, &session_id)?;

    let answer = pi_bridge::run_side_question(pi_bridge::SideQuestionContext {
        app,
        session_id: session_id.clone(),
        connection_id: btw_connection_id.clone(),
        model_id: btw_model_id.clone(),
        thinking_level: session.thinking_level.clone(),
        question: question.clone(),
        history,
        system_addendum,
        project_folders,
        project_id,
        goal: session.goal.clone(),
        builtin: builtin_policy,
        masking: masking_policy,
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
    let db = state.db.clone();
    // A busy process (streaming turn or compaction) rejects the prompt anyway;
    // refuse before `cancel` and before the user/assistant rows are written.
    ensure_not_busy(&state.pool, &input.session_id)?;
    let session = db.get_session(&input.session_id)?;
    // Masking categories are per project; a chat without one uses the global
    // setting. The same policy masks the user's text and every streamed line of
    // the turn, so the two sides of a run cannot disagree.
    let masking_policy = db.project_masking(session.project_id.as_deref())?;
    let masked = mask_for_session(
        &app,
        &db,
        &state.config_dir,
        &session.id,
        input.text.trim(),
        &masking_policy,
    )
    .await?;
    let text = masked.text.trim().to_string();
    if text.is_empty() {
        return Err(AppError::Other("Empty request".into()));
    }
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
    pi_bridge::validate_ready(
        &db,
        &session.connection_id,
        &session.model_id,
        &pi_bridge::probe_agent_dir(db.config_dir()),
    )?;
    // A legacy chat whose pi session file is gone cannot be resumed; refuse
    // before anything is written.
    bootstrap_for_session(&state, &session.id)?;
    let project = match session.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    let empty_overrides = std::collections::BTreeMap::new();
    let builtin_policy = builtin::policy_for(
        &db,
        project
            .as_ref()
            .map(|project| &project.builtin_overrides)
            .unwrap_or(&empty_overrides),
    )?;

    // The stored session selection is authoritative. An explicit empty list
    // means "no MCP servers"; project defaults apply only when a chat is
    // created, never at spawn time.
    let mcp_ids = session.mcp_ids.clone();
    let snapshot = customizations::build_session(&db, project.as_ref(), &mcp_ids)?;
    let working_dir = snapshot.working_dir;
    // `/skill:` puts the active skill into *this turn's* prompt. It must not
    // touch the spawn-time context: that text is hashed into `ConfigRevision`
    // (`rules_text`), so a skill there would replace the process on the skill
    // turn and replace it again on the next one.
    let mut prompt_text = text.clone();
    let mut skill_block = String::new();
    if let Some((block, user_args)) = resolve_skill_turn(&db, project.as_ref(), &text)? {
        skill_block = block;
        prompt_text = user_args;
    }
    if let Some(focus) = learn_focus(&text) {
        prompt_text = learn::build_prompt(&db, &session, Some(focus.as_str()))?;
    }
    let project_folders = project
        .as_ref()
        .map(|project| project.folders.clone())
        .unwrap_or_default();

    let servers = mcp_registry::active_servers(&db, &mcp_ids)?;

    // Abort the previous run before anything is written. A process that does not
    // acknowledge the abort (10 s timeout included) is a hard error: sending a
    // prompt into an agent that may still be streaming would be a lie.
    state.bridge.cancel(&state.pool, &session.id).await?;

    // The bootstrap decision now asks whether a turn actually settled, not how
    // many rows exist: after the inserts below a brand-new chat has two rows but
    // no settled turn, so it still creates a session.
    let user_message =
        db.insert_message(&session.id, "user", &text, None, &input.attachments, "done")?;
    let assistant = db.insert_message(&session.id, "assistant", "", None, &[], "streaming")?;

    // Built-in local analysis works without external MCP and shares the session's
    // reversible DLP vault when active.
    let analyses = if builtin_policy.enabled(builtin::ANALYZE_FILE) {
        let existing = if masking_policy.reversible {
            db.list_session_vault(&session.id)?
        } else {
            Vec::new()
        };
        let mut vault = masking::SessionVault::from_entries(&session.id, &existing);
        let found = local_tools::analyze_candidates_with_vault(
            &project_folders,
            &text,
            &input.attachments,
            &masking_policy,
            &mut vault,
            Some(&state.config_dir),
        );
        if masking_policy.reversible {
            let created = vault.take_new_entries();
            if !created.is_empty() {
                db.insert_vault_entries(&created)?;
                let all = db.list_session_vault(&session.id)?;
                let _ = tauri::Emitter::emit(
                    &app,
                    "session-vault-updated",
                    serde_json::json!({
                        "sessionId": session.id,
                        "entries": all,
                    }),
                );
            }
        }
        found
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

    let turn_prompt = if skill_block.is_empty() {
        prompt_text
    } else {
        // The block carries the skill instructions and the user's arguments.
        skill_block
    };
    let generated_prompt = format!(
        "{turn_prompt}{}",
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
                mcp_ids,
                working_dir,
                project_folders,
                project_id: project_id.clone(),
                goal: session.goal.clone(),
                masking: masking_policy,
            },
            db.clone(),
        )
        .await;
    if let Err(err) = outcome {
        // The command rejects so the UI shows the reason; the placeholder row
        // must not stay "streaming" in the database, and a save failure must not
        // be swallowed as if the message had been stored.
        if let Err(save) = db.update_message(
            &assistant.id,
            MessageWrite {
                content: &err.to_string(),
                thinking: None,
                status: "error",
                timeline: &[],
            },
        ) {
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
    // No reader owns these tool events, so they leave at once; going through the
    // same batcher keeps one channel and one cap for every producer.
    crate::pi_bridge::emit_now(app, session_id, event);
}

/// Extensions a click in chat may launch, wherever the file sits: a
/// model-authored answer is untrusted input, and an executable inside a project
/// folder is still an executable. An allow-list instead of a deny-list, because
/// the deny-list keeps missing formats (`.hta`, `.msc`, `.reg`, `.url`, …) whose
/// shell association is enough to run code on one click.
///
/// Text, code and documents only. `.gitignore` and `.env.example` are matched by
/// file name rather than extension: the first has no `Path::extension` at all
/// (a leading dot is not an extension), the second would yield `example`.
const OPENABLE_EXTENSIONS: &[&str] = &[
    "md",
    "markdown",
    "txt",
    "rst",
    "json",
    "jsonl",
    "yaml",
    "yml",
    "toml",
    "ini",
    "csv",
    "tsv",
    "sql",
    "rs",
    "ts",
    "tsx",
    "js",
    "jsx",
    "mjs",
    "cjs",
    "py",
    "go",
    "java",
    "kt",
    "c",
    "h",
    "cpp",
    "hpp",
    "cs",
    "rb",
    "php",
    "css",
    "scss",
    "html",
    "htm",
    "xml",
    "log",
    "lock",
    "gitignore",
    "env.example",
];

/// Strips the Windows verbatim prefix (`\\?\`) that `canonicalize` adds.
///
/// `ShellExecute`, and therefore whatever the OS uses to open a document,
/// rejects a verbatim path; passing one makes a click silently do nothing. The
/// network form is rewritten, not dropped: `\\?\UNC\server\share` becomes
/// `\\server\share`. Any other path is returned untouched.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.as_os_str().to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// Canonicalizes a click target and proves it is a plain file inside one of the
/// registered project folders.
///
/// Every rejection is loud and specific: the read-only doctrine means a stray
/// `gh-file:` link must not reach the OS default opener at all, not even as a
/// fallback for a path the guard does not recognise.
///
/// This is the policy façade the tests pin down; production goes through
/// [`resolve_openable`] because it also needs the canonical path to launch.
#[cfg_attr(not(test), allow(dead_code))]
pub fn check_openable(path: &Path, project_folders: &[PathBuf]) -> Result<(), AppError> {
    resolve_openable(path, project_folders).map(|_| ())
}

/// Same check as [`check_openable`], but returns the canonical path the caller
/// is allowed to launch. Kept private so the guard has a single implementation.
/// A Markdown reference such as `src/lib/store.ts:12` names a path relative to
/// the project root. Resolving it against the process working directory would
/// fail in a packaged build, so every registered folder gets a turn.
fn resolve_requested_path(path: &Path, project_folders: &[PathBuf]) -> Option<PathBuf> {
    if path.is_absolute() {
        return std::fs::canonicalize(path).ok().filter(|p| p.is_file());
    }
    project_folders.iter().find_map(|folder| {
        std::fs::canonicalize(folder.join(path))
            .ok()
            .filter(|candidate| candidate.is_file())
    })
}

fn resolve_openable(path: &Path, project_folders: &[PathBuf]) -> Result<PathBuf, AppError> {
    let resolved = resolve_requested_path(path, project_folders)
        .ok_or_else(|| AppError::Other(format!("file not found: {}", path.display())))?;
    if !resolved.is_file() {
        return Err(AppError::Other(format!(
            "file not found: {}",
            path.display()
        )));
    }

    // Checked before the folder rule: the allow-list is about what the file is,
    // so a script inside a project folder is refused as well.
    let name = resolved
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let extension = resolved
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase);
    let by_extension = extension
        .as_deref()
        .is_some_and(|ext| OPENABLE_EXTENSIONS.contains(&ext));
    let by_name = {
        let trimmed = name.strip_prefix('.').unwrap_or(&name);
        OPENABLE_EXTENSIONS.contains(&trimmed)
    };
    if !by_extension && !by_name {
        // The message names what was refused: an extension for a file that has
        // one, the whole name for an extension-less file.
        let label = match &extension {
            Some(ext) => format!(".{ext}"),
            None => format!("{name} (no extension)"),
        };
        return Err(AppError::Other(format!(
            "file type cannot be opened ({label}): {}",
            resolved.display()
        )));
    }

    let inside = project_folders
        .iter()
        .any(|folder| match std::fs::canonicalize(folder) {
            Ok(folder) => resolved.starts_with(&folder),
            // A project folder that vanished from disk still names a prefix the
            // stored path was written against; the check below stays strict.
            Err(_) => resolved.starts_with(folder),
        });
    if !inside {
        return Err(AppError::Other(format!(
            "path is outside project folders: {}",
            resolved.display()
        )));
    }
    Ok(resolved)
}

/// The folders one chat may open files from: the folders of its own project.
/// A chat without a project has no such scope and must be refused rather than
/// granted every project on disk.
fn folders_for_session(db: &Db, session_id: &str) -> Result<Vec<PathBuf>, AppError> {
    if session_id.trim().is_empty() {
        return Err(AppError::denied(
            "files can only be opened from a chat inside a project",
        ));
    }
    let session = db.get_session(session_id)?;
    let Some(project_id) = session.project_id.as_deref() else {
        return Err(AppError::denied(
            "this chat has no project; nothing to open",
        ));
    };
    let project = db.project(project_id)?;
    if project.folders.is_empty() {
        return Err(AppError::denied("project has no attached folders"));
    }
    Ok(project.folders.iter().map(PathBuf::from).collect())
}

/// Opens a project file in the OS default application, never in the webview.
///
/// The command is a dedicated Tauri command instead of an opener plugin so the
/// app keeps a single allow-list point: the target must be a file inside a
/// folder of **this chat's** project, in a format [`OPENABLE_EXTENSIONS`] names.
#[tauri::command]
pub fn open_project_path(
    state: State<'_, AppState>,
    path: String,
    session_id: String,
) -> Result<(), AppError> {
    let folders = folders_for_session(&state.db, &session_id)?;
    let resolved = resolve_openable(Path::new(path.trim()), &folders)?;
    // `resolve_openable` canonicalizes, which on Windows produces `\\?\C:\…`;
    // the launcher must see the plain form.
    open_with_os(&strip_verbatim(&resolved))
}

#[cfg(target_os = "windows")]
fn open_with_os(path: &Path) -> Result<(), AppError> {
    use std::os::windows::process::CommandExt;

    // `explorer.exe` is the launcher every Windows install has and it applies
    // the file's default association without a shell. That matters: `cmd /C
    // start "" <path>` re-parses a command line, so `a&b.md` would split into a
    // command and a second argument. Here the path is one argv entry that no
    // parser looks at again.
    //
    // Only the spawn result is checked. explorer's own exit code is not a launch
    // signal — it is non-zero even after the document opened — so waiting for it
    // would turn a successful click into an error. A binary that cannot be
    // spawned is reported instead of swallowing the failure.
    //
    // `CREATE_NO_WINDOW` stops a console from flashing on every click.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("explorer.exe")
        .arg(path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|err| AppError::Other(format!("failed to open {}: {err}", path.display())))
}

/// Runs a launcher that reports success (`open`, `xdg-open`) and waits for it, so
/// a non-zero status is an error instead of a click that silently does nothing.
#[cfg(unix)]
fn launch_with_status(program: &str, path: &Path) -> Result<(), AppError> {
    let status = std::process::Command::new(program)
        .arg(path)
        .status()
        .map_err(|err| AppError::Other(format!("failed to launch {program}: {err}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(AppError::Other(format!(
            "{program} failed to open {}: {status}",
            path.display()
        )))
    }
}

#[cfg(target_os = "macos")]
fn open_with_os(path: &Path) -> Result<(), AppError> {
    launch_with_status("open", path)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_with_os(path: &Path) -> Result<(), AppError> {
    launch_with_status("xdg-open", path)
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
    let mcp_ids = session.mcp_ids.clone();
    let snapshot = customizations::build_session(db, project.as_ref(), &mcp_ids)?;
    let addendum = snapshot.system_prompt;
    let servers = mcp_registry::active_servers(db, &mcp_ids)?;
    let empty_overrides = std::collections::BTreeMap::new();
    let builtin_policy = builtin::policy_for(
        db,
        project
            .as_ref()
            .map(|project| &project.builtin_overrides)
            .unwrap_or(&empty_overrides),
    )?;
    let tools = pi_bridge::tools_for_mode(&session.execution_mode, &builtin_policy)?;
    let system_text = pi_bridge::build_system_text(
        &servers,
        &addendum,
        session.goal.as_deref(),
        &builtin_policy,
        &session.execution_mode,
        &tools,
        None,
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
    // The preview names exactly the selection the composer holds; an empty
    // explicit selection previews no MCP even inside a project.
    let snapshot = customizations::build_session(db, project.as_ref(), &input.mcp_ids)?;
    let addendum = snapshot.system_prompt;
    let servers = mcp_registry::active_servers(db, &input.mcp_ids)?;
    let empty_overrides = std::collections::BTreeMap::new();
    let builtin_policy = builtin::policy_for(
        db,
        project
            .as_ref()
            .map(|project| &project.builtin_overrides)
            .unwrap_or(&empty_overrides),
    )?;
    let tools = pi_bridge::tools_for_mode(&input.execution_mode, &builtin_policy)?;
    let system_text = pi_bridge::build_system_text(
        &servers,
        &addendum,
        None,
        &builtin_policy,
        &input.execution_mode,
        &tools,
        None,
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
            oauth: Arc::new(crate::oauth::OAuthManager::default()),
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

        let report = apply_learning_proposal_once(&db, &session.id, &message.id, &json)
            .expect("first apply");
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
        assert_eq!(save_ui_locale(&db, "ru").expect("save ru"), "ru");
        assert_eq!(db.ui_locale().expect("stored"), "ru");
        assert!(save_ui_locale(&db, "de").is_err());
        assert_eq!(db.ui_locale().expect("unchanged"), "ru");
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
        let connection =
            profile_connection(&db, &["project-model", "global-model"], "project-model");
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

        let explicit_empty =
            create_session_for(&db, input(Some(Vec::new()))).expect("explicit empty");
        assert!(
            explicit_empty.mcp_ids.is_empty(),
            "an explicit empty selection must not fall back to the project MCP defaults"
        );

        let explicit =
            create_session_for(&db, input(Some(vec!["mcp-two".into()]))).expect("explicit");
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
}
