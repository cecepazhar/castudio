//! One queue for every long job in CAStudio (Shorts voice/build/finish, conversions, book builds, audio, exports).
//!
//! * Jobs live in the `jobs` table, so the app, `castudio-mcp` and the HTTP API (possibly different processes) see
//!   the same queue, and a job survives the app being closed.
//! * A job is `kind` + JSON `args`; `dispatch()` maps the kind to the function that does the work, so a failed or
//!   interrupted job can be retried from its row alone.
//! * Each kind belongs to a lane (`render`, `ai`, `convert`, `light`); a lane runs at most N jobs at once across all
//!   processes (setting `queue_limits`).
//! * A running job sends a heartbeat every few seconds. A job whose heartbeat stops (its process crashed or exited)
//!   is marked `interrupted` on every OS; nothing relies on process ids.
//! * Cancelling sets a flag the running work polls through `JobCtx::is_cancelled()`.
//!
//! States: queued → running → done | failed | cancelled | interrupted.
use crate::db::get_connection;
use crate::error::StudioError;
use crate::prefs::{get_setting, save_setting};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

pub const LANES: [&str; 4] = ["render", "ai", "convert", "light"];
pub const STATES: [&str; 6] = ["queued", "running", "done", "failed", "cancelled", "interrupted"];
/// A running job whose heartbeat is older than this is treated as interrupted.
const STALE_MS: i64 = 30_000;
const HEARTBEAT_EVERY: Duration = Duration::from_secs(4);
const TICK: Duration = Duration::from_millis(500);

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// This process, as the `worker` column names it. The random part keeps a reused pid from looking like the same worker.
pub fn worker_id() -> &'static str {
    static W: OnceLock<String> = OnceLock::new();
    W.get_or_init(|| format!("{}:{}", std::process::id(), &uuid::Uuid::new_v4().simple().to_string()[..8]))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueJob {
    pub id: String,
    pub kind: String,
    pub lane: String,
    pub title: String,
    pub ref_id: Option<String>,
    pub args: Value,
    pub state: String,
    pub priority: i64,
    pub progress: f64,
    pub message: String,
    pub result: Option<Value>,
    pub detail: Option<Value>,
    pub created_at: i64,
    pub started_at: i64,
    pub finished_at: i64,
    pub heartbeat: i64,
    pub worker: String,
    pub attempts: i64,
    pub cancel_requested: bool,
}

impl QueueJob {
    pub fn is_active(&self) -> bool {
        self.state == "queued" || self.state == "running"
    }
}

const COLS: &str = "id, kind, lane, title, ref_id, args, state, priority, progress, message, result, detail, created_at, started_at, finished_at, heartbeat, worker, attempts, cancel_requested";

fn json_col(s: Option<String>) -> Option<Value> {
    s.and_then(|s| serde_json::from_str(&s).ok())
}

fn from_row(r: &Row) -> rusqlite::Result<QueueJob> {
    Ok(QueueJob {
        id: r.get(0)?,
        kind: r.get(1)?,
        lane: r.get(2)?,
        title: r.get(3)?,
        ref_id: r.get(4)?,
        args: json_col(r.get(5)?).unwrap_or(Value::Null),
        state: r.get(6)?,
        priority: r.get(7)?,
        progress: r.get(8)?,
        message: r.get(9)?,
        result: json_col(r.get(10)?),
        detail: json_col(r.get(11)?),
        created_at: r.get(12)?,
        started_at: r.get(13)?,
        finished_at: r.get(14)?,
        heartbeat: r.get(15)?,
        worker: r.get(16)?,
        attempts: r.get(17)?,
        cancel_requested: r.get::<_, i64>(18)? != 0,
    })
}

// ───────────────────────────── kinds and lanes ─────────────────────────────

/// Every kind the queue can run, with its lane and a short Indonesian label for the UI.
pub const KINDS: &[(&str, &str, &str)] = &[
    ("shorts.voice", "ai", "Suara Shorts"),
    ("shorts.scene", "ai", "Adegan Shorts"),
    ("shorts.build", "render", "Render Shorts"),
    ("shorts.finish", "render", "Finishing Shorts"),
    ("shorts.publish-pack", "ai", "Paket publikasi Shorts"),
    ("convert.batch", "convert", "Konversi file"),
    ("convert.compose", "convert", "Komposisi media"),
    ("ebook.publish", "light", "Terbitkan buku"),
    ("ebook.build", "render", "Bangun buku"),
    ("ebook.write", "ai", "Tulis bab E-Book"),
    ("deck.export", "light", "Ekspor presentasi"),
    ("audio.book", "render", "Audio Book"),
    ("audio.sfx", "ai", "Sound FX"),
    ("audio.music", "ai", "Music"),
    ("asset.export", "light", "Kirim aset ke CAForge"),
    ("test.sleep", "light", "Tes"),
];

pub fn lane_of(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|(k, _, _)| *k == kind).map(|(_, l, _)| *l)
}

pub fn label_of(kind: &str) -> &'static str {
    KINDS.iter().find(|(k, _, _)| *k == kind).map(|(_, _, l)| *l).unwrap_or("Job")
}

/// The work behind each kind. Runs on a worker thread (or inline for `wait`).
fn dispatch(ctx: &JobCtx, kind: &str, args: &Value) -> Result<Value, StudioError> {
    match kind {
        k if k.starts_with("shorts.") => crate::shorts::jobs::run(ctx, &k["shorts.".len()..], args),
        "convert.batch" => crate::convert::run_job(ctx, args),
        "convert.compose" => crate::compose::run_job(ctx, args),
        "ebook.publish" | "ebook.build" | "ebook.write" => crate::ebook_api::run_job(ctx, kind, args),
        "asset.export" => crate::assets::run_job(ctx, args),
        "deck.export" => crate::pitch::run_job(ctx, args),
        k if k.starts_with("audio.") => crate::audio::run_job(ctx, &k["audio.".len()..], args),
        "test.sleep" => {
            let ms = args.get("ms").and_then(|v| v.as_u64()).unwrap_or(100);
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_millis(ms) {
                if ctx.is_cancelled() {
                    return Err(StudioError::Media("cancelled".into()));
                }
                ctx.progress(t0.elapsed().as_millis() as f64 / ms as f64, "");
                std::thread::sleep(Duration::from_millis(20));
            }
            if args.get("fail").and_then(|v| v.as_bool()).unwrap_or(false) {
                return Err(StudioError::Validation("asked to fail".into()));
            }
            Ok(json!({ "slept_ms": ms }))
        }
        _ => Err(StudioError::NotFound(format!("job kind {kind}"))),
    }
}

// ───────────────────────────── limits ─────────────────────────────

pub fn default_limits() -> BTreeMap<String, u32> {
    [("render", 1), ("ai", 3), ("convert", 2), ("light", 4)].into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

pub fn limits() -> BTreeMap<String, u32> {
    let mut l = default_limits();
    if let Some(saved) = get_setting("queue_limits").ok().flatten().and_then(|s| serde_json::from_str::<BTreeMap<String, u32>>(&s).ok()) {
        for (k, v) in saved {
            if l.contains_key(&k) {
                l.insert(k, v.clamp(1, 16));
            }
        }
    }
    l
}

pub fn save_limits(l: &BTreeMap<String, u32>) -> Result<BTreeMap<String, u32>, StudioError> {
    let mut out = default_limits();
    for (k, v) in l {
        if !out.contains_key(k) {
            return Err(StudioError::Validation(format!("unknown lane '{k}' (render, ai, convert, light)")));
        }
        out.insert(k.clone(), (*v).clamp(1, 16));
    }
    save_setting("queue_limits", &serde_json::to_string(&out)?)?;
    Ok(out)
}

// ───────────────────────────── reading ─────────────────────────────

pub fn get(id: &str) -> Result<QueueJob, StudioError> {
    reap_stale()?;
    get_raw(id)
}

fn get_raw(id: &str) -> Result<QueueJob, StudioError> {
    let pool = get_connection()?;
    let conn = pool.lock();
    conn.query_row(&format!("SELECT {COLS} FROM jobs WHERE id = ?1"), params![id], from_row)
        .optional()?
        .ok_or_else(|| StudioError::NotFound(format!("job {id}")))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ListFilter {
    /// a state, or "active" (queued + running), or "finished"
    pub state: Option<String>,
    /// a kind, or a prefix ending in '.' (e.g. "shorts.")
    pub kind: Option<String>,
    pub ref_id: Option<String>,
    pub limit: Option<u32>,
}

pub fn list(f: &ListFilter) -> Result<Vec<QueueJob>, StudioError> {
    reap_stale()?;
    let mut sql = format!("SELECT {COLS} FROM jobs WHERE 1=1");
    let mut args: Vec<String> = vec![];
    match f.state.as_deref() {
        Some("active") => sql.push_str(" AND state IN ('queued','running')"),
        Some("finished") => sql.push_str(" AND state NOT IN ('queued','running')"),
        Some(s) if !s.is_empty() => {
            args.push(s.into());
            sql.push_str(&format!(" AND state = ?{}", args.len()));
        }
        _ => {}
    }
    if let Some(k) = f.kind.as_deref().filter(|k| !k.is_empty()) {
        if k.ends_with('.') {
            args.push(format!("{k}%"));
            sql.push_str(&format!(" AND kind LIKE ?{}", args.len()));
        } else {
            args.push(k.into());
            sql.push_str(&format!(" AND kind = ?{}", args.len()));
        }
    }
    if let Some(r) = f.ref_id.as_deref().filter(|r| !r.is_empty()) {
        args.push(r.into());
        sql.push_str(&format!(" AND ref_id = ?{}", args.len()));
    }
    // active jobs first (running, then queued by priority), then the newest finished ones
    sql.push_str(" ORDER BY CASE state WHEN 'running' THEN 0 WHEN 'queued' THEN 1 ELSE 2 END, CASE WHEN state='queued' THEN -priority ELSE 0 END, CASE WHEN state='queued' THEN created_at ELSE -created_at END");
    sql.push_str(&format!(" LIMIT {}", f.limit.unwrap_or(200).clamp(1, 2000)));
    let pool = get_connection()?;
    let conn = pool.lock();
    let mut st = conn.prepare(&sql)?;
    let rows = st.query_map(rusqlite::params_from_iter(args.iter()), from_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[derive(Debug, Clone, Serialize)]
pub struct Stats {
    pub by_state: BTreeMap<String, i64>,
    /// per lane: running, queued, limit
    pub lanes: BTreeMap<String, Value>,
    /// per kind: total, done, failed (all time)
    pub by_kind: BTreeMap<String, Value>,
    pub done_24h: i64,
    pub failed_24h: i64,
    /// share of finished jobs (done / done+failed+interrupted) in the last 7 days, 0..1; None when there were none
    pub success_rate_7d: Option<f64>,
    pub avg_secs_by_kind: BTreeMap<String, f64>,
}

pub fn stats() -> Result<Stats, StudioError> {
    reap_stale()?;
    let pool = get_connection()?;
    let conn = pool.lock();
    let mut by_state: BTreeMap<String, i64> = STATES.iter().map(|s| (s.to_string(), 0)).collect();
    {
        let mut st = conn.prepare("SELECT state, count(*) FROM jobs GROUP BY state")?;
        for r in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
            let (s, n) = r?;
            by_state.insert(s, n);
        }
    }
    drop(conn);
    let lim = limits();
    let conn = pool.lock();
    let mut lanes = BTreeMap::new();
    for lane in LANES {
        let (running, queued): (i64, i64) = conn.query_row(
            "SELECT coalesce(sum(state='running'),0), coalesce(sum(state='queued'),0) FROM jobs WHERE lane = ?1",
            params![lane],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        lanes.insert(lane.to_string(), json!({ "running": running, "queued": queued, "limit": lim.get(lane).copied().unwrap_or(1) }));
    }
    let mut by_kind = BTreeMap::new();
    let mut avg_secs_by_kind = BTreeMap::new();
    {
        let mut st = conn.prepare(
            "SELECT kind, count(*), coalesce(sum(state='done'),0), coalesce(sum(state IN ('failed','interrupted')),0),
                    avg(CASE WHEN state='done' AND finished_at>started_at AND started_at>0 THEN (finished_at-started_at)/1000.0 END)
             FROM jobs GROUP BY kind",
        )?;
        for r in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<f64>>(4)?)))? {
            let (k, total, done, failed, avg) = r?;
            by_kind.insert(k.clone(), json!({ "total": total, "done": done, "failed": failed, "label": label_of(&k) }));
            if let Some(a) = avg {
                avg_secs_by_kind.insert(k, (a * 10.0).round() / 10.0);
            }
        }
    }
    let day = now() - 24 * 3600 * 1000;
    let week = now() - 7 * 24 * 3600 * 1000;
    let (done_24h, failed_24h): (i64, i64) = conn.query_row(
        "SELECT coalesce(sum(state='done'),0), coalesce(sum(state IN ('failed','interrupted')),0) FROM jobs WHERE finished_at >= ?1",
        params![day],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (d7, f7): (i64, i64) = conn.query_row(
        "SELECT coalesce(sum(state='done'),0), coalesce(sum(state IN ('failed','interrupted')),0) FROM jobs WHERE finished_at >= ?1",
        params![week],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let success_rate_7d = if d7 + f7 > 0 { Some(d7 as f64 / (d7 + f7) as f64) } else { None };
    Ok(Stats { by_state, lanes, by_kind, done_24h, failed_24h, success_rate_7d, avg_secs_by_kind })
}

// ───────────────────────────── writing ─────────────────────────────

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct NewJob {
    pub kind: String,
    pub title: String,
    pub ref_id: Option<String>,
    pub args: Value,
    pub priority: i64,
    pub detail: Option<Value>,
}

impl NewJob {
    pub fn new(kind: &str, title: impl Into<String>, args: Value) -> Self {
        NewJob { kind: kind.into(), title: title.into(), args, ..Default::default() }
    }
    pub fn with_ref(mut self, r: impl Into<String>) -> Self {
        self.ref_id = Some(r.into());
        self
    }
    pub fn with_detail(mut self, d: Value) -> Self {
        self.detail = Some(d);
        self
    }
}

fn insert(n: &NewJob, state: &str) -> Result<QueueJob, StudioError> {
    let lane = lane_of(&n.kind).ok_or_else(|| StudioError::Validation(format!("unknown job kind '{}'", n.kind)))?;
    let id = uuid::Uuid::now_v7().to_string();
    let t = now();
    let (started, hb, worker) = if state == "running" { (t, t, worker_id().to_string()) } else { (0, 0, String::new()) };
    let title = if n.title.trim().is_empty() { label_of(&n.kind).to_string() } else { n.title.clone() };
    {
        let pool = get_connection()?;
        let conn = pool.lock();
        conn.execute(
            "INSERT INTO jobs (id, kind, lane, title, ref_id, args, state, priority, detail, created_at, started_at, heartbeat, worker, attempts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 1)",
            params![
                id,
                n.kind,
                lane,
                title,
                n.ref_id,
                serde_json::to_string(&n.args)?,
                state,
                n.priority,
                n.detail.as_ref().map(serde_json::to_string).transpose()?,
                t,
                started,
                hb,
                worker
            ],
        )?;
    }
    get_raw(&id)
}

/// Queue a job. A worker (in the app, or in a running `castudio-mcp` server) picks it up when its lane has room.
pub fn submit(n: NewJob) -> Result<QueueJob, StudioError> {
    insert(&n, "queued")
}

/// Run a job here and now, on this thread, and return it finished. It is still recorded in the queue (visible,
/// cancellable from elsewhere). Used for `wait: true`.
pub fn run_now(n: NewJob) -> Result<QueueJob, StudioError> {
    let job = insert(&n, "running")?;
    execute(job.clone());
    get_raw(&job.id)
}

/// Ask a job to stop. A queued job is cancelled at once; a running one stops at its next check.
pub fn cancel(id: &str) -> Result<QueueJob, StudioError> {
    {
        let pool = get_connection()?;
        let conn = pool.lock();
        let t = now();
        conn.execute(
            "UPDATE jobs SET state='cancelled', cancel_requested=1, finished_at=?2, message='cancelled before it started' WHERE id=?1 AND state='queued'",
            params![id, t],
        )?;
        conn.execute("UPDATE jobs SET cancel_requested=1 WHERE id=?1 AND state='running'", params![id])?;
    }
    if let Some(flag) = local_flags().lock().get(id) {
        flag.store(true, Ordering::SeqCst);
    }
    get_raw(id)
}

/// Put a finished job (failed, cancelled, interrupted, or done) back in the queue with the same kind and arguments.
pub fn retry(id: &str) -> Result<QueueJob, StudioError> {
    let j = get(id)?;
    if j.is_active() {
        return Err(StudioError::Validation(format!("job {id} is still {}", j.state)));
    }
    {
        let pool = get_connection()?;
        let conn = pool.lock();
        conn.execute(
            "UPDATE jobs SET state='queued', progress=0, message='', result=NULL, started_at=0, finished_at=0, heartbeat=0, worker='',
                    attempts=attempts+1, cancel_requested=0, created_at=?2 WHERE id=?1",
            params![id, now()],
        )?;
    }
    get_raw(id)
}

/// Delete finished jobs older than `days` (0 = all finished jobs). Returns how many went.
pub fn clear_finished(days: u32) -> Result<usize, StudioError> {
    let before = now() - days as i64 * 24 * 3600 * 1000;
    let pool = get_connection()?;
    let conn = pool.lock();
    Ok(conn.execute("DELETE FROM jobs WHERE state NOT IN ('queued','running') AND (?1 = 0 OR finished_at < ?2)", params![days, before])?)
}

/// Mark running jobs whose heartbeat stopped as interrupted. Called before every read and by the dispatcher.
pub fn reap_stale() -> Result<usize, StudioError> {
    let cut = now() - STALE_MS;
    let pool = get_connection()?;
    let conn = pool.lock();
    Ok(conn.execute(
        "UPDATE jobs SET state='interrupted', finished_at=?2, message='interrupted: the process running it stopped (retry to run it again)'
         WHERE state='running' AND heartbeat < ?1",
        params![cut, now()],
    )?)
}

fn set_progress(id: &str, p: f64, msg: Option<&str>) {
    if let Ok(pool) = get_connection() {
        let conn = pool.lock();
        let _ = match msg {
            Some(m) => conn.execute("UPDATE jobs SET progress=?2, message=?3 WHERE id=?1", params![id, p.clamp(0.0, 1.0), m]),
            None => conn.execute("UPDATE jobs SET progress=?2 WHERE id=?1", params![id, p.clamp(0.0, 1.0)]),
        };
    }
}

fn set_detail(id: &str, d: &Value) {
    if let (Ok(pool), Ok(s)) = (get_connection(), serde_json::to_string(d)) {
        let _ = pool.lock().execute("UPDATE jobs SET detail=?2 WHERE id=?1", params![id, s]);
    }
}

// ───────────────────────────── running ─────────────────────────────

/// What a running job gets: report progress, publish live detail, and see whether it was cancelled.
#[derive(Clone)]
pub struct JobCtx {
    pub id: String,
    cancel: Arc<AtomicBool>,
}

impl JobCtx {
    /// progress 0..1 and, when not empty, a short status line
    pub fn progress(&self, p: f64, msg: &str) {
        set_progress(&self.id, p, if msg.is_empty() { None } else { Some(msg) });
    }
    /// live, kind-specific detail (e.g. one entry per file of a conversion)
    pub fn detail(&self, d: &Value) {
        set_detail(&self.id, d);
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    /// the flag itself, for work that hands it to a child process watcher
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }
    /// A context outside the queue (for code that runs a job body directly, e.g. tests).
    pub fn detached() -> Self {
        JobCtx { id: String::new(), cancel: Arc::new(AtomicBool::new(false)) }
    }
}

fn local_flags() -> &'static parking_lot::Mutex<BTreeMap<String, Arc<AtomicBool>>> {
    static F: OnceLock<parking_lot::Mutex<BTreeMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    F.get_or_init(Default::default)
}

/// Run a claimed (state = running, worker = this process) job to the end and record the outcome.
fn execute(job: QueueJob) {
    let flag = Arc::new(AtomicBool::new(job.cancel_requested));
    local_flags().lock().insert(job.id.clone(), flag.clone());
    let ctx = JobCtx { id: job.id.clone(), cancel: flag.clone() };
    let done = Arc::new(AtomicBool::new(false));
    // heartbeat + cancel watcher
    let hb = {
        let (id, flag, done) = (job.id.clone(), flag.clone(), done.clone());
        std::thread::spawn(move || {
            let mut last = Instant::now() - HEARTBEAT_EVERY;
            while !done.load(Ordering::SeqCst) {
                if let Ok(pool) = get_connection() {
                    let conn = pool.lock();
                    if last.elapsed() >= HEARTBEAT_EVERY {
                        let _ = conn.execute("UPDATE jobs SET heartbeat=?2 WHERE id=?1 AND state='running'", params![id, now()]);
                        last = Instant::now();
                    }
                    if let Ok(Some(c)) = conn.query_row("SELECT cancel_requested FROM jobs WHERE id=?1", params![id], |r| r.get::<_, i64>(0)).optional()
                        && c != 0
                    {
                        flag.store(true, Ordering::SeqCst);
                    }
                }
                std::thread::sleep(Duration::from_millis(300));
            }
        })
    };
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dispatch(&ctx, &job.kind, &job.args)))
        .unwrap_or_else(|_| Err(StudioError::Media("the job panicked".into())));
    done.store(true, Ordering::SeqCst);
    let _ = hb.join();
    local_flags().lock().remove(&job.id);
    let cancelled = flag.load(Ordering::SeqCst);
    let t = now();
    if let Ok(pool) = get_connection() {
        let conn = pool.lock();
        let _ = match (&res, cancelled) {
            (_, true) => conn.execute("UPDATE jobs SET state='cancelled', finished_at=?2, message='cancelled' WHERE id=?1", params![job.id, t]),
            (Ok(v), false) => conn.execute(
                "UPDATE jobs SET state='done', progress=1, finished_at=?2, result=?3, message=CASE WHEN message='' THEN 'done' ELSE message END WHERE id=?1",
                params![job.id, t, serde_json::to_string(v).unwrap_or_default()],
            ),
            (Err(e), false) => conn.execute("UPDATE jobs SET state='failed', finished_at=?2, message=?3 WHERE id=?1", params![job.id, t, e.to_string()]),
        };
    }
}

/// Claim the next queued job of a lane, if the lane (counted across all processes) has room.
fn claim(lane: &str, limit: u32) -> Result<Option<QueueJob>, StudioError> {
    let t = now();
    let id: Option<String> = {
        let pool = get_connection()?;
        let conn = pool.lock();
        conn.query_row(
            "UPDATE jobs SET state='running', worker=?3, started_at=?4, heartbeat=?4
             WHERE id = (SELECT id FROM jobs WHERE state='queued' AND lane=?1 ORDER BY priority DESC, created_at LIMIT 1)
               AND state='queued'
               AND (SELECT count(*) FROM jobs WHERE state='running' AND lane=?1) < ?2
             RETURNING id",
            params![lane, limit, worker_id(), t],
            |r| r.get(0),
        )
        .optional()?
    };
    id.map(|i| get_raw(&i)).transpose()
}

static WORKERS: OnceLock<()> = OnceLock::new();
static DRAINING: AtomicBool = AtomicBool::new(false);

/// Stop claiming new jobs in this process and wait (up to `timeout`) for the ones it is running to finish.
/// A stdio MCP server calls this when its client closes stdin, so it never leaves a job half-recorded.
pub fn drain(timeout: Duration) -> usize {
    DRAINING.store(true, Ordering::SeqCst);
    let t0 = Instant::now();
    while !local_flags().lock().is_empty() && t0.elapsed() < timeout {
        std::thread::sleep(Duration::from_millis(100));
    }
    local_flags().lock().len()
}

/// Start this process's dispatcher (once). The app and the `castudio-mcp` server call it; one-shot CLI calls do not.
pub fn start_workers() {
    WORKERS.get_or_init(|| {
        std::thread::Builder::new()
            .name("castudio-queue".into())
            .spawn(|| {
                loop {
                    if DRAINING.load(Ordering::SeqCst) {
                        std::thread::sleep(TICK);
                        continue;
                    }
                    let _ = reap_stale();
                    let lim = limits();
                    for lane in LANES {
                        let n = lim.get(lane).copied().unwrap_or(1);
                        while let Ok(Some(job)) = claim(lane, n) {
                            let _ = std::thread::Builder::new().name(format!("job-{}", job.kind)).spawn(move || execute(job));
                        }
                    }
                    std::thread::sleep(TICK);
                }
            })
            .expect("queue dispatcher thread");
    });
}

pub fn workers_running() -> bool {
    WORKERS.get().is_some()
}

/// Wait (polling) until a job leaves queued/running, or the timeout passes. Returns the last state seen.
pub fn wait_for(id: &str, timeout: Duration) -> Result<QueueJob, StudioError> {
    let t0 = Instant::now();
    loop {
        let j = get(id)?;
        if !j.is_active() || t0.elapsed() >= timeout {
            return Ok(j);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Whether a process id is alive (for jobs recorded before the queue existed, which only kept a pid).
pub fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    if cfg!(target_os = "linux") {
        return std::path::Path::new(&format!("/proc/{pid}")).exists();
    }
    if cfg!(windows) {
        let mut cmd = std::process::Command::new("tasklist");
        cmd.args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        return cmd.output().map(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\""))).unwrap_or(true);
    }
    std::process::Command::new("kill").args(["-0", &pid.to_string()]).status().map(|s| s.success()).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_runs_and_finishes() {
        start_workers();
        let j = submit(NewJob::new("test.sleep", "t", json!({ "ms": 50 }))).unwrap();
        assert_eq!(j.state, "queued");
        let j = wait_for(&j.id, Duration::from_secs(10)).unwrap();
        assert_eq!(j.state, "done", "{j:?}");
        assert_eq!(j.result.unwrap()["slept_ms"], 50);
        assert!((j.progress - 1.0).abs() < 1e-9);
    }

    #[test]
    fn failure_is_recorded_and_retry_requeues() {
        start_workers();
        let j = submit(NewJob::new("test.sleep", "f", json!({ "ms": 10, "fail": true }))).unwrap();
        let j = wait_for(&j.id, Duration::from_secs(10)).unwrap();
        assert_eq!(j.state, "failed");
        assert!(j.message.contains("asked to fail"));
        let r = retry(&j.id).unwrap();
        assert_eq!(r.attempts, 2);
        let r = wait_for(&r.id, Duration::from_secs(10)).unwrap();
        assert_eq!(r.state, "failed");
    }

    #[test]
    fn cancel_queued_and_running() {
        start_workers();
        let running = submit(NewJob::new("test.sleep", "long", json!({ "ms": 20_000 }))).unwrap();
        let t0 = Instant::now();
        while get(&running.id).unwrap().state != "running" && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let c = cancel(&running.id).unwrap();
        assert!(c.cancel_requested);
        let j = wait_for(&running.id, Duration::from_secs(5)).unwrap();
        assert_eq!(j.state, "cancelled");
    }

    #[test]
    fn stale_running_job_is_interrupted() {
        // a row that claims to run in a process that stopped sending heartbeats long ago
        let j = insert(&NewJob::new("test.sleep", "ghost", json!({})), "running").unwrap();
        {
            let pool = get_connection().unwrap();
            pool.lock().execute("UPDATE jobs SET heartbeat=1, worker='999999:dead' WHERE id=?1", params![j.id]).unwrap();
        }
        let j = get(&j.id).unwrap();
        assert_eq!(j.state, "interrupted");
        assert!(j.message.contains("interrupted"));
    }

    #[test]
    fn run_now_runs_inline() {
        let j = run_now(NewJob::new("test.sleep", "inline", json!({ "ms": 5 }))).unwrap();
        assert_eq!(j.state, "done");
    }

    #[test]
    fn lane_limit_holds() {
        // render lane allows 1 by default; two render-lane jobs must never run together
        let a = insert(&NewJob::new("audio.book", "a", json!({})), "running").unwrap();
        let claimed = claim("render", 1).unwrap();
        assert!(claimed.is_none(), "lane is full while {} runs", a.id);
        let pool = get_connection().unwrap();
        pool.lock().execute("UPDATE jobs SET state='done' WHERE id=?1", params![a.id]).unwrap();
    }

    #[test]
    fn unknown_kind_is_rejected() {
        assert!(submit(NewJob::new("nope", "x", json!({}))).is_err());
    }

    #[test]
    fn limits_roundtrip() {
        let mut l = default_limits();
        l.insert("render".into(), 2);
        let saved = save_limits(&l).unwrap();
        assert_eq!(saved["render"], 2);
        assert_eq!(limits()["render"], 2);
        l.insert("render".into(), 1);
        save_limits(&l).unwrap();
        assert!(save_limits(&[("x".to_string(), 1u32)].into_iter().collect()).is_err());
    }
}
