//! Long steps (voice, stick-figure build, finish) run as background jobs: the caller gets the job back at
//! once and polls `shorts_job`. State lives in episode.json, so the UI, the MCP server and the HTTP API
//! (possibly different processes) all see the same job. One job per episode at a time.
use super::kit::log;
use super::{episode_dir, load, save, Job};
use crate::error::StudioError;
use chrono::Utc;
use serde::Serialize;

fn alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    if cfg!(target_os = "linux") {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    } else {
        true
    }
}

/// The episode's job, with a vanished process reported as interrupted.
pub fn current(id: &str) -> Result<Job, StudioError> {
    let mut ep = load(id)?;
    if ep.job.state == "running" && !alive(ep.job.pid) {
        ep.job.state = "failed".into();
        ep.job.message = "interrupted: the process running it has exited".into();
        ep.job.finished_at = Utc::now().timestamp_millis();
        save(&mut ep)?;
    }
    Ok(ep.job)
}

#[derive(Debug, Serialize)]
pub struct JobView {
    pub id: String,
    pub job: Job,
    pub result: Option<serde_json::Value>,
    pub log_tail: String,
}

pub fn view(id: &str) -> Result<JobView, StudioError> {
    let job = current(id)?;
    let dir = episode_dir(id)?;
    let result = std::fs::read_to_string(dir.join("qa/last_result.json")).ok().and_then(|s| serde_json::from_str(&s).ok());
    Ok(JobView { id: id.into(), job, result, log_tail: super::kit::log_tail(&dir, 30) })
}

fn finish(id: &str, kind: &str, res: Result<serde_json::Value, StudioError>) {
    let Ok(dir) = episode_dir(id) else { return };
    let Ok(mut ep) = load(id) else { return };
    ep.job.finished_at = Utc::now().timestamp_millis();
    match res {
        Ok(v) => {
            ep.job.state = "done".into();
            ep.job.message = format!("{kind} done");
            let _ = std::fs::write(dir.join("qa/last_result.json"), serde_json::to_string_pretty(&v).unwrap_or_default());
            log(&dir, &format!("{kind}: done"));
        }
        Err(e) => {
            ep.job.state = "failed".into();
            ep.job.message = e.to_string();
            let _ = std::fs::remove_file(dir.join("qa/last_result.json"));
            log(&dir, &format!("{kind}: FAILED {e}"));
        }
    }
    let _ = save(&mut ep);
}

/// Start `work` for the episode. With `wait`, run it here and return when it is done.
pub fn start<F>(id: &str, kind: &str, wait: bool, work: F) -> Result<JobView, StudioError>
where
    F: FnOnce() -> Result<serde_json::Value, StudioError> + Send + 'static,
{
    let job = current(id)?;
    if job.state == "running" {
        return Err(StudioError::Validation(format!("a {} job is already running for {id}", job.kind)));
    }
    let mut ep = load(id)?;
    ep.job = Job { kind: kind.into(), state: "running".into(), started_at: Utc::now().timestamp_millis(), finished_at: 0, message: String::new(), pid: std::process::id() };
    save(&mut ep)?;
    let dir = episode_dir(id)?;
    std::fs::create_dir_all(dir.join("qa"))?;
    log(&dir, &format!("{kind}: started"));
    if wait {
        let res = work();
        finish(id, kind, res);
    } else {
        let (id2, kind2) = (id.to_string(), kind.to_string());
        std::thread::spawn(move || {
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|_| Err(StudioError::Media("the job panicked".into())));
            finish(&id2, &kind2, res);
        });
    }
    view(id)
}
