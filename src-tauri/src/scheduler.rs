//! Periodic background scheduler for recurring workspace jobs.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use tokio::time::MissedTickBehavior;

use crate::bg_tasks::BgTaskManager;
use crate::db::Db;
use crate::error::AppError;
use crate::models::ScheduledJob;

const MAX_JOB_NAME_CHARS: usize = 120;
const MAX_JOB_COMMAND_CHARS: usize = 4000;
const MIN_INTERVAL_MINUTES: i64 = 1;
const MAX_INTERVAL_MINUTES: i64 = 10_080;
const SCHEDULER_TICK_SECS: u64 = 30;
const SCHEDULER_SESSION_ID: &str = "scheduler";

pub fn validate_job_input(
    name: &str,
    command: &str,
    interval_minutes: i64,
) -> Result<(), AppError> {
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return Err(AppError::Other("Job name must not be empty".into()));
    }
    if trimmed_name.chars().count() > MAX_JOB_NAME_CHARS {
        return Err(AppError::Other(format!(
            "Job name must not exceed {MAX_JOB_NAME_CHARS} characters"
        )));
    }

    let trimmed_cmd = command.trim();
    if trimmed_cmd.is_empty() {
        return Err(AppError::Other("Job command must not be empty".into()));
    }
    if trimmed_cmd.chars().count() > MAX_JOB_COMMAND_CHARS {
        return Err(AppError::Other(format!(
            "Job command must not exceed {MAX_JOB_COMMAND_CHARS} characters"
        )));
    }

    if !(MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(&interval_minutes) {
        return Err(AppError::Other(format!(
            "Interval must be between {MIN_INTERVAL_MINUTES} and {MAX_INTERVAL_MINUTES} minutes"
        )));
    }

    Ok(())
}

pub fn is_job_due(job: &ScheduledJob, now: DateTime<Utc>) -> bool {
    if !job.enabled || job.interval_minutes < MIN_INTERVAL_MINUTES {
        return false;
    }

    let Some(raw_last) = job
        .last_run_at
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return true;
    };

    let Ok(last) = DateTime::parse_from_rfc3339(raw_last) else {
        // Recover safely if a stored timestamp is malformed.
        return true;
    };

    let required_secs = job.interval_minutes.saturating_mul(60);
    now.signed_duration_since(last.with_timezone(&Utc))
        .num_seconds()
        >= required_secs
}

pub async fn run_due_jobs_once(db: &Db, bg_tasks: &Arc<BgTaskManager>) -> usize {
    let jobs = match db.list_scheduled_jobs() {
        Ok(jobs) => jobs,
        Err(e) => {
            eprintln!("[scheduler] failed to list scheduled jobs: {e}");
            return 0;
        }
    };

    let mut triggered = 0;
    for job in jobs {
        let now = Utc::now();
        if !is_job_due(&job, now) {
            continue;
        }
        if bg_tasks.has_running_task(SCHEDULER_SESSION_ID, &job.name, &job.command) {
            continue;
        }

        let now_rfc3339 = now.to_rfc3339_opts(SecondsFormat::Secs, true);
        match bg_tasks.start_task(
            SCHEDULER_SESSION_ID,
            &job.command,
            Some(&job.name),
            job.cwd.as_deref(),
        ) {
            Ok(task) => {
                let _ = db.mark_scheduled_job_run(&job.id, &now_rfc3339, "triggered");
                let _ = db.log_audit(
                    None,
                    job.project_id.as_deref(),
                    "scheduled_job_triggered",
                    &format!("{} ({})", job.name, task.id),
                );
                triggered += 1;
            }
            Err(e) => {
                let status = format!("error: {e}");
                let _ = db.mark_scheduled_job_run(&job.id, &now_rfc3339, &status);
                let _ = db.log_audit(
                    None,
                    job.project_id.as_deref(),
                    "scheduled_job_failed",
                    &format!("{}: {e}", job.name),
                );
            }
        }
    }

    triggered
}

pub fn spawn_scheduler_loop(db: Arc<Db>, bg_tasks: Arc<BgTaskManager>) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(SCHEDULER_TICK_SECS));
        interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
        // Skip the immediate t=0 tick so app startup is not delayed.
        interval.tick().await;
        loop {
            interval.tick().await;
            run_due_jobs_once(&db, &bg_tasks).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    fn sample_job(enabled: bool, interval_minutes: i64, last_run_at: Option<&str>) -> ScheduledJob {
        ScheduledJob {
            id: "job-1".into(),
            name: "Nightly check".into(),
            project_id: None,
            command: "echo ok".into(),
            cwd: None,
            interval_minutes,
            enabled,
            last_run_at: last_run_at.map(str::to_string),
            last_status: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn validate_job_input_accepts_valid_bounds() {
        assert!(validate_job_input("Check", "echo hi", 1).is_ok());
        assert!(validate_job_input(&"a".repeat(120), &"b".repeat(4000), 10_080).is_ok());
    }

    #[test]
    fn validate_job_input_rejects_invalid_values() {
        assert!(validate_job_input("   ", "echo hi", 5).is_err());
        assert!(validate_job_input(&"a".repeat(121), "echo hi", 5).is_err());
        assert!(validate_job_input("Job", "  \t ", 5).is_err());
        assert!(validate_job_input("Job", &"b".repeat(4001), 5).is_err());
        assert!(validate_job_input("Job", "echo hi", 0).is_err());
        assert!(validate_job_input("Job", "echo hi", -1).is_err());
        assert!(validate_job_input("Job", "echo hi", 10_081).is_err());
    }

    #[test]
    fn is_job_due_handles_disabled_and_invalid_intervals() {
        let now = Utc::now();
        assert!(!is_job_due(&sample_job(false, 5, None), now));
        assert!(!is_job_due(&sample_job(true, 0, None), now));
        assert!(!is_job_due(&sample_job(true, -10, None), now));
    }

    #[test]
    fn is_job_due_handles_never_run_and_malformed_timestamps() {
        let now = Utc::now();
        assert!(is_job_due(&sample_job(true, 10, None), now));
        assert!(is_job_due(&sample_job(true, 10, Some("")), now));
        assert!(is_job_due(
            &sample_job(true, 10, Some("not-a-timestamp")),
            now
        ));
    }

    #[test]
    fn is_job_due_checks_elapsed_interval() {
        let now = Utc::now();
        let recent =
            (now - ChronoDuration::seconds(599)).to_rfc3339_opts(SecondsFormat::Secs, true);
        let elapsed =
            (now - ChronoDuration::seconds(600)).to_rfc3339_opts(SecondsFormat::Secs, true);

        assert!(!is_job_due(&sample_job(true, 10, Some(&recent)), now));
        assert!(is_job_due(&sample_job(true, 10, Some(&elapsed)), now));
    }
}
