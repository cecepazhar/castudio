//! Long Shorts steps (voice, scene, stick-figure build, finish, publish pack) run as jobs in CAStudio's queue
//! (`crate::queue`, kinds `shorts.<step>`). The episode keeps a copy of its job in `episode.json` (`ep.job`, with the
//! queue id), so the UI, the MCP server and the HTTP API keep reading one place. One job per episode at a time.
use super::kit::log;
use super::{episode_dir, load, post, publish, save, stickman, voice, Job};
use crate::error::StudioError;
use crate::queue::{self, JobCtx, NewJob};
use chrono::Utc;
use serde::Serialize;
use serde_json::{json, Value};

pub const STEPS: [&str; 5] = ["voice", "scene", "build", "finish", "publish-pack"];

fn now() -> i64 {
    Utc::now().timestamp_millis()
}

/// The episode's job, kept in step with the queue. A job whose process vanished is reported as interrupted.
pub fn current(id: &str) -> Result<Job, StudioError> {
    let mut ep = load(id)?;
    if ep.job.state != "running" {
        return Ok(ep.job);
    }
    let (state, message) = if !ep.job.queue_id.is_empty() {
        match queue::get(&ep.job.queue_id) {
            Ok(q) if q.is_active() => return Ok(ep.job),
            Ok(q) if q.state == "done" => ("done".to_string(), format!("{} done", ep.job.kind)),
            Ok(q) => ("failed".to_string(), if q.message.is_empty() { q.state.clone() } else { q.message.clone() }),
            Err(_) => ("failed".to_string(), "interrupted: the queue no longer has this job".to_string()),
        }
    } else if queue::pid_alive(ep.job.pid) {
        // a job from before the queue, still running in its own process
        return Ok(ep.job);
    } else {
        ("failed".to_string(), "interrupted: the process running it has exited".to_string())
    };
    ep.job.state = state;
    ep.job.message = message;
    ep.job.finished_at = now();
    save(&mut ep)?;
    Ok(ep.job)
}

#[derive(Debug, Serialize)]
pub struct JobView {
    pub id: String,
    pub job: Job,
    pub result: Option<Value>,
    pub log_tail: String,
    /// the queue's view: state (queued/running/...), progress, message
    pub queue: Option<queue::QueueJob>,
}

pub fn view(id: &str) -> Result<JobView, StudioError> {
    let job = current(id)?;
    let dir = episode_dir(id)?;
    let result = std::fs::read_to_string(dir.join("qa/last_result.json")).ok().and_then(|s| serde_json::from_str(&s).ok());
    let q = if job.queue_id.is_empty() { None } else { queue::get(&job.queue_id).ok() };
    Ok(JobView { id: id.into(), job, result, log_tail: super::kit::log_tail(&dir, 30), queue: q })
}

fn record(id: &str, kind: &str, res: &Result<Value, StudioError>) {
    let Ok(dir) = episode_dir(id) else { return };
    let Ok(mut ep) = load(id) else { return };
    ep.job.finished_at = now();
    match res {
        Ok(v) => {
            ep.job.state = "done".into();
            ep.job.message = format!("{kind} done");
            let _ = std::fs::write(dir.join("qa/last_result.json"), serde_json::to_string_pretty(v).unwrap_or_default());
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

/// The work of one step.
fn body(step: &str, id: &str, a: &Value) -> Result<Value, StudioError> {
    match step {
        "voice" => {
            let only: Vec<String> = a.get("only").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            Ok(serde_json::to_value(voice::generate(id, &only)?)?)
        }
        "scene" => Ok(serde_json::to_value(stickman::generate_scene(id)?)?),
        "build" => {
            let engine = stickman::build(id)?;
            let qa = post::finish(id)?;
            Ok(json!({ "engine": engine, "qa": qa }))
        }
        "finish" => Ok(serde_json::to_value(post::finish(id)?)?),
        "publish-pack" => {
            let at = a.get("cover_at").and_then(|v| v.as_f64()).map(|v| v as f32);
            let text = a.get("cover_text").and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(String::from);
            Ok(serde_json::to_value(publish::generate(id, at, text)?)?)
        }
        s => Err(StudioError::NotFound(format!("shorts step {s}"))),
    }
}

/// Called by the queue for `shorts.<step>` jobs.
pub fn run(ctx: &JobCtx, step: &str, a: &Value) -> Result<Value, StudioError> {
    let id = a.get("id").and_then(|v| v.as_str()).ok_or_else(|| StudioError::Validation("shorts job without an episode id".into()))?.to_string();
    // a retried job (or one picked up by another process) takes the episode's job slot again
    if let Ok(mut ep) = load(&id) {
        ep.job.kind = step.into();
        ep.job.state = "running".into();
        ep.job.queue_id = ctx.id.clone();
        ep.job.pid = std::process::id();
        if ep.job.started_at == 0 {
            ep.job.started_at = now();
        }
        ep.job.message = String::new();
        let _ = save(&mut ep);
    }
    if let Ok(dir) = episode_dir(&id) {
        log(&dir, &format!("{step}: running (queue {})", ctx.id));
    }
    ctx.progress(0.05, step);
    let res = body(step, &id, a);
    record(&id, step, &res);
    res
}

/// Queue a step for the episode. With `wait`, run it here and return when it is done.
pub fn start(id: &str, step: &str, wait: bool, mut args: Value) -> Result<JobView, StudioError> {
    if !STEPS.contains(&step) {
        return Err(StudioError::Validation(format!("unknown shorts step '{step}'")));
    }
    let job = current(id)?;
    if job.state == "running" {
        return Err(StudioError::Validation(format!("a {} job is already running for {id}", job.kind)));
    }
    let mut ep = load(id)?;
    args["id"] = json!(id);
    let dir = episode_dir(id)?;
    std::fs::create_dir_all(dir.join("qa"))?;
    let title = format!("{} · {}", step, if ep.title.is_empty() { id } else { ep.title.as_str() });
    let n = NewJob::new(&format!("shorts.{step}"), title, args).with_ref(id);
    ep.job = Job { kind: step.into(), state: "running".into(), started_at: now(), finished_at: 0, message: if wait { String::new() } else { "queued".into() }, pid: std::process::id(), queue_id: String::new() };
    save(&mut ep)?;
    log(&dir, &format!("{step}: queued"));
    let q = if wait {
        // record the queue id before running, so another process can see and cancel it
        let q = queue::run_now(n);
        if let Err(e) = &q {
            let mut ep = load(id)?;
            ep.job.state = "failed".into();
            ep.job.message = e.to_string();
            save(&mut ep)?;
        }
        q?
    } else {
        let q = queue::submit(n)?;
        let mut ep = load(id)?;
        ep.job.queue_id = q.id.clone();
        save(&mut ep)?;
        q
    };
    if wait {
        let mut ep = load(id)?;
        if ep.job.queue_id.is_empty() {
            ep.job.queue_id = q.id.clone();
            save(&mut ep)?;
        }
    }
    view(id)
}

/// Stop the episode's running job (it stops at the step's next check; a queued one is dropped at once).
pub fn cancel(id: &str) -> Result<JobView, StudioError> {
    let job = current(id)?;
    if job.state == "running" && !job.queue_id.is_empty() {
        queue::cancel(&job.queue_id)?;
    }
    view(id)
}
