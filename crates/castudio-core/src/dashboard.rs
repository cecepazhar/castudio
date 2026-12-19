//! Dashboard: everything at a glance, computed from real data (never invented numbers).
//!
//! `stats()` gathers queue state, per-studio counts (Shorts episodes by stage, books and chapters, decks/proposals/SPK,
//! conversions, audio, assets), publishing schedules, AI usage and the health of the tools each studio needs. The
//! slow part (tool checks run programs) is refreshed in the background every few minutes; the rest is cached for a
//! few seconds, so the page and `dashboard_stats` answer quickly.
use crate::api::Tool;
use crate::db::get_connection;
use crate::error::StudioError;
use crate::queue;
use parking_lot::Mutex;
use rusqlite::params;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const STATS_TTL: Duration = Duration::from_secs(5);
const HEALTH_TTL: Duration = Duration::from_secs(300);

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn cache() -> &'static Mutex<Option<(Instant, Value)>> {
    static C: OnceLock<Mutex<Option<(Instant, Value)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

/// (last checks and when, a refresh is running)
type HealthCache = Mutex<(Option<(Instant, Value)>, bool)>;

fn health_cache() -> &'static HealthCache {
    static C: OnceLock<HealthCache> = OnceLock::new();
    C.get_or_init(|| Mutex::new((None, false)))
}

// ───────────────────────────── health ─────────────────────────────

fn check(name: &str, studio: &str, ok: bool, detail: impl Into<String>) -> Value {
    json!({ "name": name, "studio": studio, "ok": ok, "detail": detail.into() })
}

/// Run every tool check now (slow: starts ffmpeg, node, python, the browser lookup).
pub fn health_now() -> Value {
    let mut v = vec![];
    let d = crate::convert::doctor();
    let n_ok = d.formats.iter().filter(|f| f.available).count();
    v.push(check("ffmpeg", "convert", d.ok, format!("{} · {n_ok}/{} format", d.ffmpeg, d.formats.len())));
    match crate::pitch::find_browser() {
        Some(b) => v.push(check("Chrome/Edge (PDF)", "deck", true, b.to_string_lossy())),
        None => v.push(check("Chrome/Edge (PDF)", "deck", false, "tidak ditemukan: PDF presentasi dan cover butuh Chrome atau Edge")),
    }
    for c in crate::shorts::kit::doctor() {
        v.push(check(&c.name, "shorts", c.ok, c.detail));
    }
    for c in crate::ebook::doctor() {
        v.push(check(&c.name, "ebook", c.ok, c.detail));
    }
    let ai = crate::prefs::get_ai_settings().ok();
    let ai_ok = ai.as_ref().is_some_and(|a| !a.base_url.trim().is_empty() && !a.model.trim().is_empty());
    v.push(check("AI provider", "ai", ai_ok, ai.map(|a| format!("{} · {}", a.base_url, a.model)).unwrap_or_default()));
    let el = crate::prefs::get_setting("elevenlabs_api_key").ok().flatten().is_some_and(|k| !k.trim().is_empty());
    v.push(check("ElevenLabs key", "audio", el, if el { "tersimpan" } else { "belum diisi (Music, Sound FX, suara ElevenLabs)" }));
    let a = crate::assets::locate();
    v.push(check("Disk aset CAForge", "asset", a.mounted, a.root.unwrap_or_else(|| "CAAssets belum ditemukan".into())));
    let ok = v.iter().filter(|c| c["ok"] == true).count();
    json!({ "checked_at": now(), "ok": ok, "total": v.len(), "checks": v })
}

/// Cached tool checks; refreshed in the background when older than a few minutes (the first call waits).
pub fn health(force: bool) -> Value {
    {
        let mut g = health_cache().lock();
        let stale = g.0.as_ref().is_none_or(|(t, _)| t.elapsed() > HEALTH_TTL);
        if let Some(v) = g.0.as_ref().map(|(_, v)| v.clone())
            && !force
        {
            if stale && !g.1 {
                g.1 = true;
                std::thread::spawn(|| {
                    let v = health_now();
                    let mut g = health_cache().lock();
                    *g = (Some((Instant::now(), v)), false);
                });
            }
            return v;
        }
    }
    let v = health_now();
    *health_cache().lock() = (Some((Instant::now(), v.clone())), false);
    v
}

// ───────────────────────────── studios ─────────────────────────────

fn count(sql: &str, p: impl rusqlite::Params) -> i64 {
    get_connection().ok().and_then(|pool| pool.lock().query_row(sql, p, |r| r.get::<_, i64>(0)).ok()).unwrap_or(0)
}

fn group_counts(sql: &str) -> BTreeMap<String, i64> {
    let mut out = BTreeMap::new();
    if let Ok(pool) = get_connection() {
        let conn = pool.lock();
        if let Ok(mut st) = conn.prepare(sql)
            && let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        {
            for (k, n) in rows.flatten() {
                out.insert(k, n);
            }
        }
    }
    out
}

fn shorts_stats() -> Value {
    let list = crate::shorts::list(None).unwrap_or_default();
    let mut by_stage: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_style: BTreeMap<String, usize> = BTreeMap::new();
    let mut packs = 0;
    for e in &list {
        *by_stage.entry(e.stage.clone()).or_default() += 1;
        *by_style.entry(e.style.name()).or_default() += 1;
        if crate::shorts::publish::load_pack(&e.id).ok().flatten().is_some() {
            packs += 1;
        }
    }
    let finished = list.iter().filter(|e| e.output.is_some()).count();
    let recent: Vec<Value> = list.iter().take(5).map(|e| json!({ "id": e.id, "title": e.title, "stage": e.stage, "style": e.style.name(), "updated_at": e.updated_at })).collect();
    json!({ "episodes": list.len(), "finished": finished, "publish_packs": packs, "by_stage": by_stage, "by_style": by_style, "recent": recent })
}

fn docs_stats() -> Value {
    let by_type = group_counts("SELECT doc_type, count(*) FROM documents GROUP BY doc_type");
    let ebook_projects = count("SELECT count(DISTINCT project_id) FROM documents WHERE doc_type='ebook'", []);
    json!({
        "projects": count("SELECT count(*) FROM projects", []),
        "documents": by_type.values().sum::<i64>(),
        "by_type": by_type,
        "ebook": { "chapters": count("SELECT count(*) FROM documents WHERE doc_type='ebook'", []), "projects_with_chapters": ebook_projects },
        "presentation": {
            "pitchdeck": count("SELECT count(*) FROM documents WHERE doc_type='pitchdeck'", []),
            "proposal": count("SELECT count(*) FROM documents WHERE doc_type='proposal'", []),
            "spk": count("SELECT count(*) FROM documents WHERE doc_type='spk'", []),
        },
    })
}

fn kind_totals(prefix: &str) -> Value {
    let pool = match get_connection() {
        Ok(p) => p,
        Err(_) => return json!({}),
    };
    let conn = pool.lock();
    let r = conn.query_row(
        "SELECT count(*), coalesce(sum(state='done'),0), coalesce(sum(state IN ('failed','interrupted')),0), coalesce(sum(state IN ('queued','running')),0) FROM jobs WHERE kind LIKE ?1",
        params![format!("{prefix}%")],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?)),
    );
    match r {
        Ok((t, d, f, a)) => json!({ "jobs": t, "done": d, "failed": f, "active": a }),
        Err(_) => json!({}),
    }
}

fn convert_stats() -> Value {
    let mut v = kind_totals("convert.");
    // files converted and bytes saved, from finished batches' detail
    let mut files = 0u64;
    let (mut inb, mut outb) = (0u64, 0u64);
    if let Ok(list) = queue::list(&queue::ListFilter { kind: Some("convert.batch".into()), state: Some("done".into()), limit: Some(500), ..Default::default() }) {
        for j in list {
            if let Some(items) = j.detail.as_ref().and_then(|d| d.get("items")).and_then(|i| i.as_array()) {
                for it in items.iter().filter(|i| i["state"] == "done") {
                    files += 1;
                    inb += it["in_bytes"].as_u64().unwrap_or(0);
                    outb += it["out_bytes"].as_u64().unwrap_or(0);
                }
            }
        }
    }
    v["files_converted"] = json!(files);
    v["bytes_in"] = json!(inb);
    v["bytes_out"] = json!(outb);
    v
}

fn schedules_stats() -> Value {
    let by_status = group_counts("SELECT status, count(*) FROM content_schedules GROUP BY status");
    let mut upcoming = vec![];
    if let Ok(pool) = get_connection() {
        let conn = pool.lock();
        if let Ok(mut st) = conn.prepare("SELECT target_platform, channel, scheduled_at, status FROM content_schedules WHERE status IN ('queued','scheduled','pending') ORDER BY scheduled_at LIMIT 5")
            && let Ok(rows) = st.query_map([], |r| Ok(json!({ "platform": r.get::<_, String>(0)?, "channel": r.get::<_, String>(1)?, "at": r.get::<_, i64>(2)?, "status": r.get::<_, String>(3)? })))
        {
            upcoming.extend(rows.flatten());
        }
    }
    json!({ "by_status": by_status, "upcoming": upcoming })
}

fn ai_stats() -> Value {
    let since = |days: i64| now() - days * 24 * 3600 * 1000;
    let mut by_model = vec![];
    if let Ok(pool) = get_connection() {
        let conn = pool.lock();
        if let Ok(mut st) = conn.prepare("SELECT model, count(*), coalesce(sum(prompt_tokens),0), coalesce(sum(completion_tokens),0) FROM ai_runs WHERE created_at >= ?1 GROUP BY model ORDER BY count(*) DESC LIMIT 8")
            && let Ok(rows) = st.query_map(params![since(30)], |r| Ok(json!({ "model": r.get::<_, String>(0)?, "runs": r.get::<_, i64>(1)?, "prompt_tokens": r.get::<_, i64>(2)?, "completion_tokens": r.get::<_, i64>(3)? })))
        {
            by_model.extend(rows.flatten());
        }
    }
    json!({
        "runs_7d": count("SELECT count(*) FROM ai_runs WHERE created_at >= ?1", params![since(7)]),
        "runs_30d": count("SELECT count(*) FROM ai_runs WHERE created_at >= ?1", params![since(30)]),
        "failed_30d": count("SELECT count(*) FROM ai_runs WHERE created_at >= ?1 AND status != 'done'", params![since(30)]),
        "by_model_30d": by_model,
    })
}

fn dir_size(p: &std::path::Path, budget: &mut usize) -> u64 {
    let mut n = 0;
    for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let path = e.path();
        if path.is_dir() {
            n += dir_size(&path, budget);
        } else {
            n += e.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    n
}

fn storage_stats() -> Value {
    let mut budget = 50_000;
    let data = crate::paths::data_dir();
    let shorts = crate::shorts::shorts_root();
    let exports = crate::paths::export_dir();
    let convert = crate::convert::default_out_dir();
    json!({
        "data_dir": data,
        "shorts_bytes": dir_size(&shorts, &mut budget),
        "exports_bytes": dir_size(&exports, &mut budget),
        "convert_bytes": dir_size(&convert, &mut budget),
        "database_bytes": std::fs::metadata(crate::paths::db_path()).map(|m| m.len()).unwrap_or(0),
        "complete": budget > 0,
    })
}

/// Everything at a glance. Cached for a few seconds; `fresh` recomputes (tool checks still come from their cache
/// unless `recheck`).
pub fn stats(fresh: bool, recheck: bool) -> Result<Value, StudioError> {
    if !fresh && !recheck
        && let Some((t, v)) = cache().lock().as_ref()
        && t.elapsed() < STATS_TTL
    {
        return Ok(v.clone());
    }
    let t0 = Instant::now();
    let q = queue::stats()?;
    let active = queue::list(&queue::ListFilter { state: Some("active".into()), limit: Some(20), ..Default::default() })?;
    let failed = queue::list(&queue::ListFilter { state: Some("failed".into()), limit: Some(5), ..Default::default() })?;
    let docs = docs_stats();
    let v = json!({
        "generated_at": now(),
        "queue": q,
        "active_jobs": active,
        "recent_failures": failed,
        "workers_here": queue::workers_running(),
        "shorts": shorts_stats(),
        "ebook": docs["ebook"].clone(),
        "presentation": docs["presentation"].clone(),
        "projects": { "count": docs["projects"].clone(), "documents": docs["documents"].clone(), "by_type": docs["by_type"].clone() },
        "convert": convert_stats(),
        "audio": { "jobs": kind_totals("audio."), "library": crate::audio::library_stats() },
        "ebook_jobs": kind_totals("ebook."),
        "deck_jobs": kind_totals("deck."),
        "assets": crate::assets::status(),
        "schedules": schedules_stats(),
        "ai": ai_stats(),
        "storage": storage_stats(),
        "health": health(recheck),
        "compute_ms": t0.elapsed().as_millis() as u64,
    });
    *cache().lock() = Some((Instant::now(), v.clone()));
    Ok(v)
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "dashboard_stats".into(),
            description: "Everything at a glance from real data: queue (per state, per lane, active jobs, recent failures, 7-day success rate), Shorts episodes by stage and style, e-book chapters, decks/proposals/SPK, conversions (files, bytes saved), audio, CAForge assets, publishing schedules, AI usage (30 days, by model), storage, and tool health per studio. fresh=true recomputes now; recheck=true also re-runs the tool checks (slow).".into(),
            schema: json!({ "type": "object", "properties": { "fresh": { "type": "boolean" }, "recheck": { "type": "boolean" } }, "required": [] }),
            studio: "dashboard",
        },
        Tool {
            name: "dashboard_health".into(),
            description: "Tool checks for every studio (ffmpeg, Chrome/Edge, node, stick-figure kit, calakon, fathbook, python, pandoc, AI provider, ElevenLabs key, CAForge disk). recheck=true runs them now.".into(),
            schema: json!({ "type": "object", "properties": { "recheck": { "type": "boolean" } }, "required": [] }),
            studio: "dashboard",
        },
    ]
}

pub fn call(name: &str, a: &Value) -> Result<Value, StudioError> {
    let b = |k: &str| a.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
    match name {
        "dashboard_stats" => stats(b("fresh"), b("recheck")),
        "dashboard_health" => Ok(health(b("recheck"))),
        _ => Err(StudioError::NotFound(format!("tool {name}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_come_from_the_queue_and_are_cached() {
        let j = queue::run_now(queue::NewJob::new("test.sleep", "dash", json!({ "ms": 1 }))).unwrap();
        assert_eq!(j.state, "done");
        let v = stats(true, false).unwrap();
        assert!(v["queue"]["by_state"]["done"].as_i64().unwrap() >= 1);
        for k in ["shorts", "ebook", "presentation", "convert", "audio", "assets", "schedules", "ai", "storage", "health"] {
            assert!(!v[k].is_null(), "{k} missing");
        }
        let t0 = Instant::now();
        let again = stats(false, false).unwrap();
        assert!(t0.elapsed() < Duration::from_millis(50), "cached answer took {:?}", t0.elapsed());
        assert_eq!(again["generated_at"], v["generated_at"]);
    }
}
