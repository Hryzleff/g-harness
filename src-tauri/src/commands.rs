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
    let fast_model_spec = sanitize_role_model_spec(
        state.db.get_setting("fast_model")?.as_deref(),
        &model_connections,
    );
    let oracle_model_spec = sanitize_role_model_spec(
        state.db.get_setting("oracle_model")?.as_deref(),
        &model_connections,
    );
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
        fast_model_spec,
        oracle_model_spec,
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
            "Agent runtime is busy in session {session_id}: {reason}; wait for it to finish before starting another request"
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
    let existing_session = state.db.get_session(&session_id).ok();
    state.pool.drop_session(&session_id);

    state.db.delete_session(&session_id)?;
    if let Some(sess) = existing_session {
        if let (Some(wt), Some(branch), Some(repo)) = (
            sess.worktree_path.as_deref(),
            sess.worktree_branch.as_deref(),
            sess.worktree_repo_root.as_deref(),
        ) {
            let _ = crate::worktree::discard_worktree(
                std::path::Path::new(repo),
                std::path::Path::new(wt),
                branch,
            );
        }
    }

    // No spare may outlive the runtime tree this delete is about to remove: a
    // spare is a live process with its own agent dir, and killing every spare
    // before the removal is cheap compared with a process whose files vanish
    // underneath it. The spare is only an optimisation and restarts on demand.
    state.pool.drop_spare();

    // Session runtime files live outside SQLite; remove both current and legacy
    // runtime dirs only after the row is gone, so a failed delete leaves history recoverable.
    for dir in [
        pi_pool::session_root(&state.runtime_dir, &session_id),
        pi_pool::legacy_session_root(&state.runtime_dir, &session_id),
    ] {
        if dir.exists() {
            if let Err(err) = std::fs::remove_dir_all(&dir) {
                eprintln!(
                    "[g-harness] runtime dir {} was not removed: {err}",
                    dir.display()
                );
            }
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
    if mode != "smart" {
        state.bridge.clear_approved_scopes(&session_id);
    }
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

/// Persists the requested UI locale (`en`, `ru`, `zh-CN`, `fr`, `de`, `es-ES`, `es-419`).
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
    crate::pi_bridge::rebuild_pi_session_file(&state.db, &state.runtime_dir, &forked.id)?;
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
    ensure_not_busy(&state.pool, &session_id)?;
    state.pool.drop_session(&session_id);
    let deleted = state
        .db
        .truncate_session_from_message(&session_id, &message_id)?;
    crate::pi_bridge::rebuild_pi_session_file(&state.db, &state.runtime_dir, &session_id)?;
    let _ = state.db.log_audit(
        Some(&session_id),
        None,
        "session_truncated",
        &format!("from {message_id} ({deleted} deleted)"),
    );
    Ok(deleted)
}

pub(crate) fn effective_project_folders(
    session: &Session,
    project: Option<&Project>,
) -> Vec<String> {
    if let Some(wt) = session
        .worktree_path
        .as_deref()
        .filter(|path| std::path::Path::new(path).is_dir())
    {
        return vec![wt.to_string()];
    }
    project
        .map(|project| project.folders.clone())
        .unwrap_or_default()
}

#[tauri::command]
pub fn create_session_worktree(
    state: State<'_, AppState>,
    session_id: String,
    branch_hint: Option<String>,
) -> Result<Session, AppError> {
    ensure_not_busy(&state.pool, &session_id)?;
    let session = state.db.get_session(&session_id)?;
    if session.worktree_path.is_some() {
        return Err(AppError::Other(
            "This session already has an active worktree".into(),
        ));
    }
    let project_id = session
        .project_id
        .as_deref()
        .ok_or_else(|| AppError::Other("Attach a project with a Git folder first".into()))?;
    let project = state.db.project(project_id)?;
    let repo_folder = project
        .folders
        .iter()
        .find(|f| std::path::Path::new(f).is_dir())
        .ok_or_else(|| AppError::Other("Project has no existing folder on disk".into()))?;

    let info = crate::worktree::create_worktree(
        std::path::Path::new(repo_folder),
        &state.runtime_dir,
        &session_id,
        branch_hint.as_deref(),
    )?;
    state.pool.drop_session(&session_id);
    state.db.set_session_worktree(
        &session_id,
        Some(&info.path),
        Some(&info.branch),
        Some(&info.repo_root),
    )?;
    let _ = state.db.log_audit(
        Some(&session_id),
        Some(project_id),
        "worktree_created",
        &format!("{} ({})", info.branch, info.path),
    );
    state.db.get_session(&session_id)
}

#[tauri::command]
pub fn get_session_worktree_status(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Option<crate::worktree::WorktreeStatus>, AppError> {
    let session = state.db.get_session(&session_id)?;
    let (Some(wt), Some(repo)) = (
        session.worktree_path.as_deref(),
        session.worktree_repo_root.as_deref(),
    ) else {
        return Ok(None);
    };
    let base_branch = crate::worktree::current_branch(std::path::Path::new(repo))
        .unwrap_or_else(|_| "HEAD".to_string());
    crate::worktree::worktree_status(std::path::Path::new(wt), &base_branch).map(Some)
}

#[tauri::command]
pub fn merge_session_worktree(
    state: State<'_, AppState>,
    session_id: String,
    commit_message: Option<String>,
) -> Result<Session, AppError> {
    ensure_not_busy(&state.pool, &session_id)?;
    let session = state.db.get_session(&session_id)?;
    let (Some(wt), Some(branch), Some(repo)) = (
        session.worktree_path.as_deref(),
        session.worktree_branch.as_deref(),
        session.worktree_repo_root.as_deref(),
    ) else {
        return Err(AppError::Other(
            "This session has no active worktree to merge".into(),
        ));
    };

    let base_branch = crate::worktree::current_branch(std::path::Path::new(repo))?;
    if base_branch == "HEAD" {
        return Err(AppError::Other(
            "Main repository is in detached HEAD state; checkout a branch before merging worktree."
                .into(),
        ));
    }

    state.pool.drop_session(&session_id);
    crate::worktree::merge_worktree(
        std::path::Path::new(repo),
        std::path::Path::new(wt),
        branch,
        &base_branch,
        commit_message.as_deref(),
    )?;
    state
        .db
        .set_session_worktree(&session_id, None, None, None)?;
    let _ = state.db.log_audit(
        Some(&session_id),
        session.project_id.as_deref(),
        "worktree_merged",
        &format!("{branch} -> {base_branch}"),
    );
    state.db.get_session(&session_id)
}

#[tauri::command]
pub fn discard_session_worktree(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Session, AppError> {
    ensure_not_busy(&state.pool, &session_id)?;
    let session = state.db.get_session(&session_id)?;
    let (Some(wt), Some(branch), Some(repo)) = (
        session.worktree_path.as_deref(),
        session.worktree_branch.as_deref(),
        session.worktree_repo_root.as_deref(),
    ) else {
        return Err(AppError::Other(
            "This session has no active worktree to discard".into(),
        ));
    };

    state.pool.drop_session(&session_id);
    crate::worktree::discard_worktree(
        std::path::Path::new(repo),
        std::path::Path::new(wt),
        branch,
    )?;
    state
        .db
        .set_session_worktree(&session_id, None, None, None)?;
    let _ = state.db.log_audit(
        Some(&session_id),
        session.project_id.as_deref(),
        "worktree_discarded",
        branch,
    );
    state.db.get_session(&session_id)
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
    let updated = vault.take_updated_entries();
    if !created.is_empty() || !updated.is_empty() {
        state.db.insert_vault_entries(&created)?;
        state.db.upsert_vault_entries(&updated)?;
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
    .map_err(|err| AppError::Other(format!("Runtime status task failed: {err}")))?;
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

fn sanitize_role_model_spec(raw: Option<&str>, connections: &[ModelConnection]) -> String {
    let Some(spec) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let (conn_id, model_id) = match spec.split_once("::") {
        Some((c, m)) => (c.trim(), m.trim()),
        None => (spec, ""),
    };
    let Some(conn) = connections.iter().find(|c| c.id == conn_id) else {
        return String::new();
    };
    if model_id.is_empty() {
        return conn.id.clone();
    }
    if conn.models.iter().any(|m| m == model_id) {
        format!("{}::{model_id}", conn.id)
    } else if let Some(fallback) = conn
        .default_model_id
        .as_deref()
        .or_else(|| conn.models.first().map(String::as_str))
    {
        format!("{}::{fallback}", conn.id)
    } else {
        String::new()
    }
}

pub(crate) fn resolve_role_model(
    db: &crate::db::Db,
    setting_key: &str,
    fallback_conn: &str,
    fallback_model: &str,
) -> Result<(String, String), AppError> {
    let Some(raw) = db.get_setting(setting_key)? else {
        return Ok((fallback_conn.to_string(), fallback_model.to_string()));
    };
    let spec = raw.trim();
    if spec.is_empty() {
        return Ok((fallback_conn.to_string(), fallback_model.to_string()));
    }
    let (conn_id, model_id) = match spec.split_once("::") {
        Some((c, m)) => (c.trim(), m.trim()),
        None => (spec, ""),
    };
    let Ok(conn) = db.model_connection(conn_id) else {
        return Ok((fallback_conn.to_string(), fallback_model.to_string()));
    };
    let resolved_model = if !model_id.is_empty() && conn.models.iter().any(|m| m == model_id) {
        model_id.to_string()
    } else if let Some(m) = conn
        .default_model_id
        .clone()
        .or_else(|| conn.models.first().cloned())
    {
        m
    } else {
        return Ok((fallback_conn.to_string(), fallback_model.to_string()));
    };
    Ok((conn.id, resolved_model))
}

fn save_role_model_spec(
    db: &crate::db::Db,
    setting_key: &str,
    audit_kind: &str,
    spec: &str,
) -> Result<(), AppError> {
    let spec = spec.trim();
    if !spec.is_empty() {
        let (conn_id, model_id) = match spec.split_once("::") {
            Some((c, m)) => (c.trim(), m.trim()),
            None => (spec, ""),
        };
        let conn = db
            .model_connection(conn_id)
            .map_err(|_| AppError::Other("Model connection not found".into()))?;
        if !model_id.is_empty() && !conn.models.iter().any(|m| m == model_id) {
            return Err(AppError::Other("Model not found in connection".into()));
        }
    }
    db.set_setting(setting_key, spec)?;
    db.log_audit(None, None, audit_kind, spec)
}

#[tauri::command]
pub fn set_fast_model(state: State<'_, AppState>, spec: String) -> Result<(), AppError> {
    save_role_model_spec(&state.db, "fast_model", "fast_model_updated", &spec)
}

#[tauri::command]
pub fn set_oracle_model(state: State<'_, AppState>, spec: String) -> Result<(), AppError> {
    save_role_model_spec(&state.db, "oracle_model", "oracle_model_updated", &spec)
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
pub fn clear_session_vault(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<crate::models::VaultEntry>, AppError> {
    state.db.clear_session_vault(&session_id)?;
    let _ = tauri::Emitter::emit(
        &app,
        "session-vault-updated",
        serde_json::json!({
            "sessionId": session_id,
            "entries": Vec::<crate::models::VaultEntry>::new(),
        }),
    );
    Ok(Vec::new())
}

#[tauri::command]
pub fn get_vault_ttl_days(state: State<'_, AppState>) -> Result<u32, AppError> {
    state.db.get_vault_ttl_days()
}

#[tauri::command]
pub fn set_vault_ttl_days(state: State<'_, AppState>, days: u32) -> Result<u32, AppError> {
    let saved = state.db.set_vault_ttl_days(days)?;
    let _ = state.db.log_audit(
        None,
        None,
        "vault_ttl_updated",
        &serde_json::json!({ "ttlDays": saved }).to_string(),
    );
    Ok(saved)
}

#[tauri::command]
pub fn purge_expired_vaults(state: State<'_, AppState>) -> Result<usize, AppError> {
    state.db.purge_expired_vault_entries(chrono::Utc::now())
}

#[tauri::command]
pub fn list_dlp_packs(
    state: State<'_, AppState>,
    project_id: Option<String>,
) -> Result<Vec<crate::dlp_packs::DlpPackInfo>, AppError> {
    let policy = state.db.project_masking(project_id.as_deref())?;
    let folders = project_id
        .as_deref()
        .and_then(|pid| state.db.project(pid).ok())
        .map(|p| p.folders)
        .unwrap_or_default();
    Ok(crate::dlp_packs::list_packs(
        &state.config_dir,
        &folders,
        &policy.enabled_packs,
    ))
}

#[tauri::command]
pub fn import_dlp_pack(
    state: State<'_, AppState>,
    raw_json: Option<String>,
    file_path: Option<String>,
    project_id: Option<String>,
) -> Result<crate::dlp_packs::DlpPackInfo, AppError> {
    let body = match (raw_json, file_path) {
        (Some(raw), _) if !raw.trim().is_empty() => raw,
        (_, Some(path)) if !path.trim().is_empty() => std::fs::read_to_string(path.trim())
            .map_err(|err| AppError::Other(format!("Failed to read DLP pack file: {err}")))?,
        _ => {
            return Err(AppError::Other(
                "Provide either rawJson or filePath to import a DLP pack".into(),
            ))
        }
    };
    let project_folder = match project_id.as_deref() {
        Some(pid) => {
            let proj = state.db.project(pid)?;
            let first = proj.folders.first().ok_or_else(|| {
                AppError::Other(
                    "Project must have at least one folder to store project DLP packs".into(),
                )
            })?;
            Some(std::path::PathBuf::from(first))
        }
        None => None,
    };
    let info =
        crate::dlp_packs::save_custom_pack(&state.config_dir, project_folder.as_deref(), &body)?;
    let _ = state.db.log_audit(
        None,
        project_id.as_deref(),
        "dlp_pack_imported",
        &serde_json::json!({ "packId": info.id, "scope": info.scope }).to_string(),
    );
    Ok(info)
}

#[tauri::command]
pub fn delete_dlp_pack(
    state: State<'_, AppState>,
    pack_id: String,
    project_id: Option<String>,
) -> Result<Vec<crate::dlp_packs::DlpPackInfo>, AppError> {
    let project_folders = project_id
        .as_deref()
        .and_then(|pid| state.db.project(pid).ok())
        .map(|p| p.folders)
        .unwrap_or_default();
    let project_folder = project_folders.first().map(std::path::PathBuf::from);
    crate::dlp_packs::delete_custom_pack(
        &state.config_dir,
        if project_id.is_some() {
            project_folder.as_deref()
        } else {
            None
        },
        &pack_id,
    )?;
    let _ = state.db.log_audit(
        None,
        project_id.as_deref(),
        "dlp_pack_deleted",
        &serde_json::json!({ "packId": pack_id }).to_string(),
    );
    let policy = state.db.project_masking(project_id.as_deref())?;
    Ok(crate::dlp_packs::list_packs(
        &state.config_dir,
        &project_folders,
        &policy.enabled_packs,
    ))
}

#[tauri::command]
pub fn export_dlp_pack(
    state: State<'_, AppState>,
    pack_id: String,
    project_id: Option<String>,
) -> Result<String, AppError> {
    let folders = project_id
        .as_deref()
        .and_then(|pid| state.db.project(pid).ok())
        .map(|p| p.folders)
        .unwrap_or_default();
    crate::dlp_packs::export_pack_json(&state.config_dir, &folders, &pack_id)
}

#[tauri::command]
pub async fn test_dlp_profile(
    state: State<'_, AppState>,
    sample_text: String,
    project_id: Option<String>,
) -> Result<crate::models::DlpTestResult, AppError> {
    let config_dir = state.config_dir.clone();
    let policy = state.db.project_masking(project_id.as_deref())?;
    let folders = project_id
        .as_deref()
        .and_then(|pid| state.db.project(pid).ok())
        .map(|p| p.folders)
        .unwrap_or_default();
    tokio::task::spawn_blocking(move || {
        crate::smart_dlp::test_profile(&config_dir, &policy, &folders, &sample_text)
    })
    .await
    .map_err(|e| AppError::Other(format!("DLP profile test task failed: {e}")))?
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
    let pol = policy.clone();

    let (outcome, all_entries, created_any) = tokio::task::spawn_blocking(move || {
        let existing = db_clone.list_session_vault(&sid)?;
        let mut vault = masking::SessionVault::from_entries(&sid, &existing);
        let project_folders = db_clone
            .get_session(&sid)
            .ok()
            .and_then(|s| s.project_id)
            .and_then(|pid| db_clone.project(&pid).ok())
            .map(|p| p.folders)
            .unwrap_or_default();
        let glossary = crate::office_engine::load_project_dlp_glossary(&project_folders);
        let profile =
            crate::dlp_packs::compile_for_context(&cfg, &pol.enabled_packs, &project_folders);
        let mut ner_error: Option<AppError> = None;
        let run_ner = pol.smart_entities && crate::smart_dlp::status(&cfg).installed;
        let outcome = if run_ner || !glossary.is_empty() {
            masking::mask_with_vault_profile(
                &input,
                &pol,
                &mut vault,
                &profile,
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
            masking::mask_with_vault_profile::<fn(&str) -> Vec<masking::DetectedSpan>>(
                &input, &pol, &mut vault, &profile, None,
            )
        };
        if let Some(err) = ner_error {
            return Err(err);
        }
        let created = vault.take_new_entries();
        let updated = vault.take_updated_entries();
        let created_any = !created.is_empty() || !updated.is_empty();
        if !created.is_empty() {
            db_clone.insert_vault_entries(&created)?;
        }
        if !updated.is_empty() {
            db_clone.upsert_vault_entries(&updated)?;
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
    let project_folders = effective_project_folders(&session, project.as_ref());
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
pub async fn run_oracle_question(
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
        return Err(AppError::Other("Empty oracle question".into()));
    }
    let (oracle_connection_id, oracle_model_id) = resolve_role_model(
        &db,
        "oracle_model",
        &session.connection_id,
        &session.model_id,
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
    let project_folders = effective_project_folders(&session, project.as_ref());
    let project_id = project.as_ref().map(|project| project.id.clone());
    let history = recent_history(&db, &session_id)?;
    let runtime_dir = state.runtime_dir.clone();

    let answer = pi_bridge::run_readonly_subagent(
        db.clone(),
        runtime_dir,
        pi_bridge::SubagentContext {
            session_id: session_id.clone(),
            role: "oracle".into(),
            connection_id: oracle_connection_id,
            model_id: oracle_model_id.clone(),
            thinking_level: "high".into(),
            prompt: question.clone(),
            history,
            system_addendum: snapshot.system_prompt,
            project_folders,
            project_id,
            goal: session.goal.clone(),
            builtin: builtin_policy,
            masking: masking_policy,
        },
    )
    .await?;

    let side = db.insert_side_question(
        &session_id,
        &format!("[Oracle] {question}"),
        &answer,
        &oracle_model_id,
    )?;
    let _ = db.log_audit(
        Some(&session_id),
        session.project_id.as_deref(),
        "oracle_question",
        &serde_json::json!({
            "chars": question.chars().count(),
            "masked": masked.count,
            "modelId": oracle_model_id,
        })
        .to_string(),
    );
    Ok(side)
}

fn handoff_title(source_title: &str) -> String {
    let trimmed = source_title.trim();
    if trimmed.is_empty() {
        return "Handoff".to_string();
    }
    let clean = trimmed.strip_suffix(" (handoff)").unwrap_or(trimmed);
    format!("{clean} (handoff)")
}

fn build_handoff_prompt(touched_files: &[String], focus: Option<&str>) -> String {
    let mut lines = vec![
        "Distill the conversation above into a concise, actionable Markdown handoff brief for a brand-new session with zero prior chat history.".to_string(),
        "Use exactly these four sections:".to_string(),
        "## Goal & State".to_string(),
        "## Decisions & Constraints".to_string(),
        "## Key Files".to_string(),
        "## Next Steps".to_string(),
        "Rules: be factual and brief; preserve every DLP placeholder (like [EMAIL_1]) verbatim; include concrete file paths, symbol names, and exact commands/errors verified so far; output only the Markdown brief with no preamble or sign-off.".to_string(),
    ];
    if !touched_files.is_empty() {
        lines.push(format!(
            "Files modified in this session: {}",
            touched_files.join(", ")
        ));
    }
    if let Some(focus) = focus.map(str::trim).filter(|s| !s.is_empty()) {
        lines.push(format!("Focus for the next session: {focus}"));
    }
    lines.join("\n")
}

#[tauri::command]
pub async fn handoff_session(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    focus: Option<String>,
) -> Result<HandoffResult, AppError> {
    let db = state.db.clone();
    let session = db.get_session(&session_id)?;
    let messages = db.messages(&session_id)?;
    if messages.is_empty() {
        return Err(AppError::Other("Cannot hand off an empty session".into()));
    }

    let project = match session.project_id.as_deref() {
        Some(project_id) => Some(db.project(project_id)?),
        None => None,
    };
    let masking_policy = db.project_masking(session.project_id.as_deref())?;
    let masked_focus = match focus.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw_focus) => {
            let masked = mask_for_session(
                &app,
                &db,
                &state.config_dir,
                &session_id,
                raw_focus,
                &masking_policy,
            )
            .await?;
            let text = masked.text.trim().to_string();
            if text.is_empty() {
                None
            } else {
                Some(text)
            }
        }
        None => None,
    };

    pi_bridge::validate_ready(
        &db,
        &session.connection_id,
        &session.model_id,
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
    let project_folders = effective_project_folders(&session, project.as_ref());
    let project_id = project.as_ref().map(|project| project.id.clone());

    let checkpoints = db.list_session_checkpoints(&session_id)?;
    let mut touched_files: Vec<String> = Vec::new();
    for cp in checkpoints {
        for file in cp.files {
            if !touched_files.iter().any(|existing| existing == &file.path) {
                touched_files.push(file.path);
            }
        }
    }

    let history = recent_history(&db, &session_id)?;
    let handoff_question = build_handoff_prompt(&touched_files, masked_focus.as_deref());

    let brief = pi_bridge::run_side_question(pi_bridge::SideQuestionContext {
        app,
        session_id: session_id.clone(),
        connection_id: session.connection_id.clone(),
        model_id: session.model_id.clone(),
        thinking_level: session.thinking_level.clone(),
        question: handoff_question,
        history,
        system_addendum: snapshot.system_prompt,
        project_folders,
        project_id,
        goal: session.goal.clone(),
        builtin: builtin_policy,
        masking: masking_policy,
    })
    .await?;

    let new_title = handoff_title(&session.title);
    let created = db.insert_session(&crate::db::NewSession {
        title: &new_title,
        connection_id: &session.connection_id,
        model_id: &session.model_id,
        thinking_level: &session.thinking_level,
        execution_mode: &session.execution_mode,
        mcp_ids: &session.mcp_ids,
        project_id: session.project_id.as_deref(),
    })?;
    let next_goal = masked_focus.or_else(|| session.goal.clone());
    if let Some(goal) = next_goal.as_deref() {
        db.set_session_goal(&created.id, Some(goal))?;
    }
    db.clone_session_vault(&session_id, &created.id)?;
    let new_session = db.get_session(&created.id)?;

    let _ = db.log_audit(
        Some(&new_session.id),
        new_session.project_id.as_deref(),
        "session_handoff",
        &format!("from {session_id} -> {}", new_session.id),
    );

    Ok(HandoffResult {
        session: new_session,
        brief: brief.trim().to_string(),
    })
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
    if text.is_empty() && input.attachments.is_empty() {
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
    let working_dir = session
        .worktree_path
        .as_deref()
        .filter(|path| std::path::Path::new(path).is_dir())
        .map(std::path::PathBuf::from)
        .or(snapshot.working_dir);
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
    let project_folders = effective_project_folders(&session, project.as_ref());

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
            let updated = vault.take_updated_entries();
            if !created.is_empty() || !updated.is_empty() {
                db.insert_vault_entries(&created)?;
                db.upsert_vault_entries(&updated)?;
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

    let title_source = if text.is_empty() {
        input
            .attachments
            .first()
            .map(|a| a.name.as_str())
            .unwrap_or("Attachment")
    } else {
        text.as_str()
    };
    let title = if session.message_count <= 1 {
        Some(derive_title(title_source))
    } else {
        None
    };
    let preview: String = title_source.chars().take(160).collect();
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
    remember_scope: Option<bool>,
) -> Result<Vec<String>, AppError> {
    let Some(scope) = state.bridge.take_approval(&session_id, &approval_id) else {
        return Err(AppError::Other(
            "Tool approval is no longer active for this session".into(),
        ));
    };
    let mut resolved_ids = vec![approval_id.clone()];
    if approved && remember_scope.unwrap_or(false) {
        if let Some(scope) = scope {
            state.bridge.add_approved_scope(&session_id, &scope);
            if let Some(runtime) = state.pool.get(&session_id) {
                crate::sandbox::add_approved_scope(&runtime.sandbox_file(), &scope)?;
            }
            for extra_id in state.bridge.take_matching_approvals(&session_id, &scope) {
                if state
                    .bridge
                    .respond_confirmation(&state.pool, &session_id, &extra_id, true)
                    .is_ok()
                {
                    resolved_ids.push(extra_id);
                }
            }
        }
    }
    state
        .bridge
        .respond_confirmation(&state.pool, &session_id, &approval_id, approved)?;
    Ok(resolved_ids)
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

/// Resolves a local project/workspace file or validated `http(s)` URL for the
/// built-in Preview pane. Returns the payload directly to the UI caller without
/// re-emitting `preview-open` (which is reserved for agent-initiated `show_preview`
/// IPC), avoiding duplicate entries in browser history.
#[tauri::command]
pub fn open_preview(
    state: State<'_, AppState>,
    session_id: String,
    target: String,
    title: Option<String>,
) -> Result<crate::preview_server::PreviewPayload, AppError> {
    state.preview.resolve_target(
        &state.db,
        &state.runtime_dir,
        &session_id,
        &target,
        title.as_deref(),
        None,
    )
}

/// Opens a validated `http://` or `https://` URL in the OS default browser.
#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), AppError> {
    let parsed = crate::preview_server::validate_http_url(&url)?;
    open_url_with_os(parsed.as_str())
}

#[cfg(target_os = "windows")]
fn open_url_with_os(url: &str) -> Result<(), AppError> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("explorer.exe")
        .arg(url)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|err| AppError::Other(format!("failed to open {url}: {err}")))
}

#[cfg(target_os = "macos")]
fn open_url_with_os(url: &str) -> Result<(), AppError> {
    let status = std::process::Command::new("open")
        .arg(url)
        .status()
        .map_err(|err| AppError::Other(format!("failed to launch open for {url}: {err}")))?;
    if !status.success() {
        return Err(AppError::Other(format!(
            "open exited with {status} for {url}"
        )));
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_url_with_os(url: &str) -> Result<(), AppError> {
    let status = std::process::Command::new("xdg-open")
        .arg(url)
        .status()
        .map_err(|err| AppError::Other(format!("failed to launch xdg-open for {url}: {err}")))?;
    if !status.success() {
        return Err(AppError::Other(format!(
            "xdg-open exited with {status} for {url}"
        )));
    }
    Ok(())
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

#[tauri::command]
pub fn export_project_bundle(
    state: State<'_, AppState>,
    project_id: String,
    output_path: String,
) -> Result<serde_json::Value, AppError> {
    crate::bundles::export_project_bundle(
        &state.db,
        &state.config_dir,
        &project_id,
        Path::new(&output_path),
    )
}

#[tauri::command]
pub fn import_project_bundle(
    state: State<'_, AppState>,
    project_id: String,
    input_path: String,
) -> Result<serde_json::Value, AppError> {
    crate::bundles::import_project_bundle(
        &state.db,
        &state.config_dir,
        &project_id,
        Path::new(&input_path),
    )
}

#[tauri::command]
pub fn list_scheduled_jobs(state: State<'_, AppState>) -> Result<Vec<ScheduledJob>, AppError> {
    state.db.list_scheduled_jobs()
}

#[tauri::command]
pub fn upsert_scheduled_job(
    state: State<'_, AppState>,
    input: UpsertScheduledJobInput,
) -> Result<ScheduledJob, AppError> {
    let saved = state.db.upsert_scheduled_job(&input)?;
    let _ = state.db.log_audit(
        None,
        saved.project_id.as_deref(),
        "scheduled_job_saved",
        &saved.name,
    );
    Ok(saved)
}

#[tauri::command]
pub fn delete_scheduled_job(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    state.db.delete_scheduled_job(&id)?;
    let _ = state.db.log_audit(None, None, "scheduled_job_deleted", &id);
    Ok(())
}

#[tauri::command]
pub fn run_scheduled_job_now(
    state: State<'_, AppState>,
    id: String,
) -> Result<crate::bg_tasks::BgTask, AppError> {
    let job = state.db.get_scheduled_job(&id)?;
    let now_rfc3339 = crate::db::now_iso();
    match state.bg_tasks.start_task(
        "scheduler",
        &job.command,
        Some(&job.name),
        job.cwd.as_deref(),
    ) {
        Ok(task) => {
            let _ = state
                .db
                .mark_scheduled_job_run(&job.id, &now_rfc3339, "triggered");
            let _ = state.db.log_audit(
                None,
                job.project_id.as_deref(),
                "scheduled_job_triggered",
                &format!("{} ({})", job.name, task.id),
            );
            Ok(task)
        }
        Err(err) => {
            let status = format!("error: {err}");
            let _ = state
                .db
                .mark_scheduled_job_run(&job.id, &now_rfc3339, &status);
            let _ = state.db.log_audit(
                None,
                job.project_id.as_deref(),
                "scheduled_job_failed",
                &format!("{}: {err}", job.name),
            );
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn check_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<crate::updater::AppUpdateInfo, AppError> {
    let proxy = state.db.get_proxy_config()?;
    crate::updater::check(
        &app,
        &proxy,
        &state.pending_update,
        state.pool.clone(),
        state.bg_tasks.clone(),
    )
    .await
}

#[tauri::command]
pub async fn install_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<crate::updater::AppUpdateInfo, AppError> {
    let info =
        crate::updater::download_and_install(&app, &state.pending_update, &state.pool).await?;
    let _ = state.db.log_audit(
        None,
        None,
        "app_update_installed",
        info.version.as_deref().unwrap_or("unknown"),
    );
    Ok(info)
}

#[tauri::command]
pub fn restart_app(app: AppHandle, state: State<'_, AppState>) -> Result<(), AppError> {
    if state.pool.has_any_busy() {
        return Err(AppError::Other(
            "Wait for active agent turns to finish before restarting".into(),
        ));
    }
    state.bg_tasks.kill_all();
    state.pool.drop_all();
    app.restart();
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
