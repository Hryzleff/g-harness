mod auth_store;
mod bg_tasks;
mod builtin;
mod bundles;
mod checkpoints;
mod commands;
mod connections;
mod customizations;
mod db;
mod diagnostics;
mod dlp_packs;
mod dlp_validators;
mod error;
mod event_batcher;
mod export;
mod gateway_mcp;
mod learn;
mod limits;
mod local_tools;
mod masking;
mod mcp_registry;
mod memory_mcp;
mod model_catalog;
mod models;
mod oauth;
mod office_engine;
mod office_mcp;
mod os_sandbox;
mod pi_bridge;
mod pi_pool;
mod preview_server;
mod provider_presets;
mod proxy_env;
mod repo_map;
mod runtime_guard;
mod sandbox;
mod scheduler;
mod secret_store;
mod security;
mod shell_env;
mod skills;
mod slash;
mod smart_dlp;
mod updater;
mod worktree;

use std::path::PathBuf;
use std::sync::Arc;

use tauri::Manager;

use crate::db::Db;
use crate::pi_bridge::PiBridge;
use crate::pi_pool::PiPool;

pub struct AppState {
    pub db: Arc<Db>,
    pub bridge: Arc<PiBridge>,
    pub pool: Arc<PiPool>,
    pub bg_tasks: Arc<bg_tasks::BgTaskManager>,
    pub preview: Arc<preview_server::PreviewServer>,
    pub oauth: Arc<oauth::OAuthManager>,
    pub pending_update: Arc<updater::PendingUpdate>,
    pub config_dir: PathBuf,
    pub runtime_dir: PathBuf,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let data_dir = match std::env::var("G_HARNESS_CONFIG_DIR") {
                Ok(value) if !value.trim().is_empty() => PathBuf::from(value),
                _ => app.path().app_data_dir()?,
            };
            std::fs::create_dir_all(&data_dir)?;
            let db = Db::open(&data_dir.join("g-harness.db"))
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            dlp_packs::sync_global_packs(&data_dir);
            let _ = db.purge_expired_vault_entries(chrono::Utc::now());
            skills::seed_builtin_skills(&db, &data_dir)
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            let runtime_dir = data_dir.join("runtime");
            std::fs::create_dir_all(&runtime_dir)?;
            if let Ok(resource_dir) = app.path().resource_dir() {
                pi_bridge::set_bundled_pi_dir(resource_dir.join("pi"));
            }
            let pool = PiPool::new();
            // Per-process directories live under `<runtime>/chats/<id>`; the pool
            // needs the root to remove a spare's directory when it is discarded.
            pool.set_pi_root(pi_pool::runtime_sessions_root(&runtime_dir));

            let db = Arc::new(db);
            let app_handle = app.handle().clone();
            let (bg_tasks, bg_listener) = bg_tasks::BgTaskManager::bind(
                db.clone(),
                Arc::new(move |event| {
                    use tauri::Emitter;
                    let _ = app_handle.emit(bg_tasks::BG_TASK_EVENT, event);
                }),
            )
            .map_err(|e| std::io::Error::other(e.to_string()))?;
            bg_tasks.set_runtime_dir(runtime_dir.clone());
            let (preview, preview_listener) = preview_server::PreviewServer::bind()
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            let preview_handle = app.handle().clone();
            bg_tasks.set_preview(
                preview.clone(),
                Arc::new(move |payload| {
                    use tauri::Emitter;
                    let _ = preview_handle.emit(preview_server::PREVIEW_OPEN_EVENT, payload);
                }),
            );
            tauri::async_runtime::spawn(preview.clone().run_http_loop(preview_listener));
            tauri::async_runtime::spawn(bg_tasks.clone().run_ipc_loop(bg_listener));
            scheduler::spawn_scheduler_loop(db.clone(), bg_tasks.clone());

            app.manage(AppState {
                db,
                bridge: Arc::new(PiBridge::default()),
                pool: Arc::new(pool),
                bg_tasks,
                preview,
                oauth: Arc::new(oauth::OAuthManager::default()),
                pending_update: Arc::new(updater::PendingUpdate::default()),
                config_dir: data_dir,
                runtime_dir,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_bootstrap,
            commands::list_sessions,
            commands::get_messages,
            commands::get_session_messages,
            commands::get_session_context_stats,
            commands::get_context_preview,
            commands::compact_session_context,
            commands::create_session,
            commands::toggle_pin,
            commands::rename_session,
            commands::delete_session,
            commands::set_session_model,
            commands::set_session_thinking,
            commands::set_session_execution_mode,
            commands::set_default_model,
            commands::set_session_mcp,
            commands::move_session_to_project,
            commands::create_project,
            commands::update_project,
            commands::delete_project,
            commands::add_project_folder,
            commands::describe_attachments,
            commands::remove_project_folder,
            commands::get_project_customizations,
            commands::get_global_rules,
            commands::set_global_rules,
            commands::get_ui_scale,
            commands::set_ui_scale,
            commands::get_ui_locale,
            commands::set_ui_locale,
            commands::toggle_project_rule_file,
            commands::set_project_inherit_global_rules,
            commands::list_skills,
            commands::list_all_skills,
            commands::create_skill,
            commands::update_skill,
            commands::delete_skill,
            commands::duplicate_skill,
            commands::import_skill_file,
            commands::fork_skill_to_project,
            commands::toggle_global_skill,
            commands::toggle_project_skill,
            commands::list_prompts,
            commands::create_prompt,
            commands::update_prompt,
            commands::delete_prompt,
            commands::list_audit_events,
            commands::list_audit_kinds,
            commands::export_audit_log,
            commands::get_proxy_config,
            commands::set_proxy_config,
            commands::test_proxy_connection,
            commands::get_security_status,
            commands::search_messages,
            commands::export_session_markdown,
            commands::list_session_checkpoints,
            commands::rollback_checkpoint,
            commands::fork_session,
            commands::handoff_session,
            commands::truncate_session_from_message,
            commands::create_session_worktree,
            commands::get_session_worktree_status,
            commands::merge_session_worktree,
            commands::discard_session_worktree,
            commands::batch_dlp_folder,
            commands::get_usage_analytics,
            commands::get_desktop_notifications,
            commands::set_desktop_notifications,
            commands::get_monthly_budget,
            commands::set_monthly_budget,
            commands::set_mcp_enabled,
            commands::mcp_healthcheck,
            commands::upsert_mcp_server,
            commands::import_mcp_json,
            commands::delete_mcp_server,
            commands::set_builtin_tool_enabled,
            commands::set_btw_model,
            commands::set_fast_model,
            commands::set_oracle_model,
            commands::set_truncation,
            commands::get_warm_spare,
            commands::set_warm_spare,
            commands::get_masking_policy,
            commands::set_masking_policy,
            commands::get_session_vault,
            commands::add_vault_term,
            commands::remove_vault_entry,
            commands::clear_session_vault,
            commands::get_vault_ttl_days,
            commands::set_vault_ttl_days,
            commands::purge_expired_vaults,
            commands::list_dlp_packs,
            commands::import_dlp_pack,
            commands::delete_dlp_pack,
            commands::export_dlp_pack,
            commands::test_dlp_profile,
            commands::get_smart_dlp_status,
            commands::install_smart_dlp_model,
            commands::select_smart_dlp_model,
            commands::remove_smart_dlp_model,
            commands::import_local_smart_dlp_model,
            commands::save_presidio_smart_dlp_endpoint,
            commands::test_smart_dlp_model,
            commands::upsert_model_connection,
            commands::delete_model_connection,
            commands::fetch_remote_models,
            commands::fetch_remote_model_catalog,
            commands::discover_provider_models,
            commands::start_provider_oauth,
            commands::submit_provider_oauth,
            commands::cancel_provider_oauth,
            commands::check_provider_auth,
            commands::logout_provider,
            commands::get_pi_status,
            commands::list_slash_commands,
            commands::apply_learning_proposal,
            commands::set_session_goal,
            commands::list_side_questions,
            commands::run_side_question,
            commands::run_oracle_question,
            commands::list_background_tasks,
            commands::kill_background_task,
            commands::send_prompt,
            commands::cancel_generation,
            commands::respond_tool_approval,
            commands::open_project_path,
            commands::open_preview,
            commands::open_external_url,
            commands::export_project_bundle,
            commands::import_project_bundle,
            commands::list_scheduled_jobs,
            commands::upsert_scheduled_job,
            commands::delete_scheduled_job,
            commands::run_scheduled_job_now,
            commands::check_app_update,
            commands::install_app_update,
            commands::restart_app,
        ])
        .build(tauri::generate_context!())
        .expect("failed to start the G Harness app");

    app.run(|handle, event| {
        // The pool is the only owner of live `pi` children. Killing them here is
        // what makes "no pi outlives the app" true instead of merely likely:
        // dropping the last handle and `kill_on_drop` only run when the process
        // exits, which is too late for a wedged child on Windows.
        if let tauri::RunEvent::Exit = event {
            let state = handle.state::<AppState>();
            state.bg_tasks.kill_all();
            state.pool.drop_all();
        }
    });
}

pub fn run_memory_mcp() {
    memory_mcp::run();
}

pub fn run_office_mcp() {
    office_mcp::run();
}

pub fn run_gateway_mcp() {
    gateway_mcp::run();
}

/// Stable entry points for the live integration suite. Not part of the app API;
/// the suite exercises the real bridge, SQLite and sandbox code through these.
#[doc(hidden)]
pub mod test_support {
    pub use crate::bg_tasks::BgTaskManager;
    pub use crate::db::{Db, NewSession};
    pub use crate::learn::{
        apply as apply_learning, build_prompt as build_learn_prompt, extract_proposal, ApplyReport,
        LearningProposal,
    };
    pub use crate::masking::MaskingPolicy;
    pub use crate::models::{
        Attachment, CreateProjectInput, McpServer, ModelConnectionInput, Project, Session,
    };
    pub use crate::oauth::OAuthManager;
    pub use crate::pi_bridge::{rebuild_pi_session_file, GenerationContext, PiBridge};
    pub use crate::pi_pool::PiPool;
    pub use crate::preview_server::{PreviewPayload, PreviewServer, PREVIEW_OPEN_EVENT};
    pub use crate::sandbox::{
        add_approved_scope, build as build_sandbox, update_execution_mode, CapabilityPreset,
        SandboxPaths,
    };
    pub use crate::slash::list as list_slash_commands;
    pub use crate::updater::PendingUpdate;
}
