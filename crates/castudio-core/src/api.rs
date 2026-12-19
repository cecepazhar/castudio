//! The one control surface of CAStudio. Every door goes through `call(tool, args)`:
//! the UI (`cmd_call`), the MCP server over stdio (`castudio-mcp`, for Claude Code, Hermes, OpenClaw), MCP over
//! HTTP (`POST /mcp`, for n8n's MCP Client), the REST API (`POST /api/v1/call/{tool}`) and the CLI
//! (`castudio-mcp call <tool> '<json>'`). `tools()` lists every tool with its JSON schema.
//!
//! Tool names start with their studio: `shorts_`, `convert_`, `queue_`, `dashboard_`, `ebook_`, `deck_`, `audio_`,
//! `asset_`. Long work returns a queue job (see `crate::queue`); pass `"wait": true` to block until it is done.
use crate::error::StudioError;
use crate::queue;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub schema: Value,
    /// shorts | convert | queue | dashboard | ebook | deck | audio | asset
    pub studio: &'static str,
}

fn t(studio: &'static str, name: &str, description: &str, schema: Value) -> Tool {
    Tool { name: name.into(), description: description.into(), schema, studio }
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

pub fn wait_prop() -> Value {
    json!({ "type": "boolean", "description": "block until the job is finished (default false: return the queued job at once; poll queue_get)" })
}

fn id_only(desc: &str) -> Value {
    obj(json!({ "id": { "type": "string", "description": desc } }), &["id"])
}

pub fn tools() -> Vec<Tool> {
    let mut v: Vec<Tool> = crate::shorts::api::tools()
        .into_iter()
        .map(|x| Tool { name: x.name.into(), description: x.description.into(), schema: x.schema, studio: "shorts" })
        .collect();
    v.extend(project_tools());
    v.extend(queue_tools());
    v.extend(convert_tools());
    v.extend(crate::ebook_api::tools());
    v.extend(crate::assets::tools());
    v.extend(crate::dashboard::tools());
    v.extend(crate::pitch::tools());
    v.extend(crate::audio::tools());
    v
}

fn project_tools() -> Vec<Tool> {
    vec![
        t("project", "project_list", "Projects (each has a Project Bible every AI call uses: voice, facts, terms, stories, guidelines).", obj(json!({}), &[])),
        t("project", "project_create", "Create a project.", obj(json!({ "title": { "type": "string" }, "description": { "type": "string" }, "target_audience": { "type": "string" }, "output_language": { "type": "string", "enum": ["id", "en"] }, "default_tone": { "type": "string" } }), &["title"])),
        t("project", "project_bible", "Read a project's Bible, or save it by passing any of voice_sample, core_facts, key_terms, stories, guidelines.", obj(json!({ "project_id": { "type": "string" }, "voice_sample": { "type": "string" }, "core_facts": { "type": "string" }, "key_terms": { "type": "string" }, "stories": { "type": "string" }, "guidelines": { "type": "string" } }), &["project_id"])),
    ]
}

fn call_project(name: &str, a: &Value) -> Result<Value, StudioError> {
    use crate::project;
    match name {
        "project_list" => to(project::list_projects()?),
        "project_create" => to(project::create_project(project::CreateProjectInput {
            title: s(a, "title")?.to_string(),
            description: a.get("description").and_then(|v| v.as_str()).map(String::from),
            target_audience: a.get("target_audience").and_then(|v| v.as_str()).map(String::from),
            output_language: a.get("output_language").and_then(|v| v.as_str()).map(String::from),
            default_tone: a.get("default_tone").and_then(|v| v.as_str()).map(String::from),
        })?),
        "project_bible" => {
            let pid = s(a, "project_id")?;
            let mut b = project::get_bible(pid)?;
            let mut changed = false;
            for (k, field) in [("voice_sample", &mut b.voice_sample), ("core_facts", &mut b.core_facts), ("key_terms", &mut b.key_terms), ("stories", &mut b.stories), ("guidelines", &mut b.guidelines)] {
                if let Some(v) = a.get(k).and_then(|v| v.as_str()) {
                    *field = v.to_string();
                    changed = true;
                }
            }
            if changed {
                b = project::save_bible(b)?;
            }
            to(b)
        }
        _ => Err(StudioError::NotFound(format!("tool {name}"))),
    }
}

fn queue_tools() -> Vec<Tool> {
    vec![
        t("queue", "queue_list", "List jobs in CAStudio's queue: active ones first (running, then queued by priority), then the newest finished. Filter by state (queued, running, done, failed, cancelled, interrupted, or 'active' / 'finished'), kind (e.g. 'convert.batch', or a prefix like 'shorts.') and ref_id (an episode, book or project id).", obj(json!({
            "state": { "type": "string" }, "kind": { "type": "string" }, "ref_id": { "type": "string" }, "limit": { "type": "integer", "description": "default 200" }
        }), &[])),
        t("queue", "queue_get", "One job: kind, lane, state, progress 0..1, message, result, live detail, timestamps, attempts.", id_only("job id")),
        t("queue", "queue_wait", "Wait until a job is no longer queued or running (at most timeout_s seconds, default 60, max 600) and return it.", obj(json!({ "id": { "type": "string" }, "timeout_s": { "type": "integer" } }), &["id"])),
        t("queue", "queue_cancel", "Cancel a job: a queued one at once, a running one at its next check. Ask the user before cancelling work they started.", id_only("job id")),
        t("queue", "queue_retry", "Run a finished job (failed, interrupted, cancelled or done) again with the same arguments.", id_only("job id")),
        t("queue", "queue_stats", "Counts per state, per lane (running, queued, limit), per kind, jobs done/failed in the last 24 h, 7-day success rate and average durations.", obj(json!({}), &[])),
        t("queue", "queue_kinds", "Every job kind the queue runs, with its lane and label.", obj(json!({}), &[])),
        t("queue", "queue_limits", "Read the per-lane limits (how many jobs of a lane run at once), or set them by passing `limits`, e.g. {\"render\":1,\"ai\":3,\"convert\":2,\"light\":4}.", obj(json!({ "limits": { "type": "object" } }), &[])),
        t("queue", "queue_clear", "Delete finished jobs older than `days` (default 30; 0 = every finished job). Ask the user first.", obj(json!({ "days": { "type": "integer" } }), &[])),
    ]
}

fn convert_tools() -> Vec<Tool> {
    vec![
        t("convert", "convert_doctor", "Which formats this machine's ffmpeg can write (audio, video, image), the ffmpeg in use, and the default output folder.", obj(json!({}), &[])),
        t("convert", "convert_probe", "Duration, size, dimensions and streams of media files.", obj(json!({ "paths": { "type": "array", "items": { "type": "string" } } }), &["paths"])),
        t("convert", "convert_start", "Convert or compress files (a batch, one job in lane 'convert'). target: a format key from convert_doctor (mp3, m4a, wav, flac, ogg, opus, mp4, mp4_h265, mkv, webm, mov, avi, gif, jpg, png, webp, avif, ...), or 'same' to compress keeping the format. Image to video, image+audio to video, audio to waveform video and video to image sequence are convert_compose. Originals are never changed; outputs never replace an existing file.", obj(json!({
            "files": { "type": "array", "items": { "type": "string" } },
            "target": { "type": "string" },
            "options": { "type": "object", "description": "quality (high|balanced|small), max_size (px), fps, audio_bitrate (kbps), sample_rate, mono, no_audio, strip_metadata, start, end (seconds)" },
            "out_dir": { "type": "string" },
            "wait": wait_prop()
        }), &["files", "target"])),
        t("convert", "convert_status", "A conversion batch: state and one entry per file (state, progress, output, sizes, error).", id_only("job id from convert_start")),
        t("convert", "convert_cancel", "Stop a conversion batch; no half-written file is left behind.", id_only("job id")),
        crate::compose::tool(),
    ]
}

fn s<'a>(a: &'a Value, k: &str) -> Result<&'a str, StudioError> {
    a.get(k).and_then(|v| v.as_str()).ok_or_else(|| StudioError::Validation(format!("missing string argument '{k}'")))
}

pub fn wants_wait(a: &Value) -> bool {
    a.get("wait").and_then(|v| v.as_bool()).unwrap_or(false)
}

fn to<T: serde::Serialize>(v: T) -> Result<Value, StudioError> {
    Ok(serde_json::to_value(v)?)
}

/// For tools that queue a job: with `wait`, make sure this process works the queue and block until the job ends.
pub fn finish_or_wait(job_id: &str, a: &Value) -> Result<Value, StudioError> {
    if wants_wait(a) {
        queue::start_workers();
        to(queue::wait_for(job_id, Duration::from_secs(6 * 3600))?)
    } else {
        let mut j = to(queue::get(job_id)?)?;
        if !queue::workers_running() {
            j["note"] = json!("queued; it runs when the CAStudio app or a castudio-mcp server is running (or call again with wait: true)");
        }
        Ok(j)
    }
}

pub fn call(name: &str, a: Value) -> Result<Value, StudioError> {
    let a = if a.is_null() { json!({}) } else { a };
    match name {
        n if n.starts_with("shorts_") => crate::shorts::api::call(n, a),
        n if n.starts_with("queue_") => call_queue(n, &a),
        n if n.starts_with("project_") => call_project(n, &a),
        n if n.starts_with("convert_") => call_convert(n, &a),
        n if n.starts_with("ebook_") => crate::ebook_api::call(n, &a),
        n if n.starts_with("asset_") => crate::assets::call(n, &a),
        n if n.starts_with("dashboard_") => crate::dashboard::call(n, &a),
        n if n.starts_with("deck_") => crate::pitch::call(n, &a),
        n if n.starts_with("audio_") => crate::audio::call(n, &a),
        _ => Err(StudioError::NotFound(format!("tool {name}"))),
    }
}

fn call_queue(name: &str, a: &Value) -> Result<Value, StudioError> {
    match name {
        "queue_list" => to(queue::list(&serde_json::from_value(a.clone()).unwrap_or_default())?),
        "queue_get" => to(queue::get(s(a, "id")?)?),
        "queue_wait" => {
            let secs = a.get("timeout_s").and_then(|v| v.as_u64()).unwrap_or(60).clamp(1, 600);
            to(queue::wait_for(s(a, "id")?, Duration::from_secs(secs))?)
        }
        "queue_cancel" => to(queue::cancel(s(a, "id")?)?),
        "queue_retry" => to(queue::retry(s(a, "id")?)?),
        "queue_stats" => to(queue::stats()?),
        "queue_kinds" => to(queue::KINDS.iter().map(|(k, l, n)| json!({ "kind": k, "lane": l, "label": n })).collect::<Vec<_>>()),
        "queue_limits" => match a.get("limits") {
            Some(l) if l.is_object() => to(queue::save_limits(&serde_json::from_value(l.clone())?)?),
            _ => to(queue::limits()),
        },
        "queue_clear" => {
            let days = a.get("days").and_then(|v| v.as_u64()).unwrap_or(30) as u32;
            Ok(json!({ "deleted": queue::clear_finished(days)? }))
        }
        _ => Err(StudioError::NotFound(format!("tool {name}"))),
    }
}

fn call_convert(name: &str, a: &Value) -> Result<Value, StudioError> {
    use crate::convert;
    match name {
        "convert_doctor" => to(convert::doctor()),
        "convert_probe" => {
            let ff = convert::ffmpeg();
            let paths: Vec<String> = serde_json::from_value(a.get("paths").cloned().unwrap_or_default())?;
            let mut files = vec![];
            let mut errors = vec![];
            for p in paths {
                match convert::probe_with(&ff, std::path::Path::new(&p)) {
                    Ok(i) => files.push(i),
                    Err(e) => errors.push(e.to_string()),
                }
            }
            Ok(json!({ "files": files, "errors": errors }))
        }
        "convert_start" => {
            let req: convert::Request = serde_json::from_value(a.clone())?;
            let id = convert::start(req)?;
            if wants_wait(a) {
                finish_or_wait(&id, a)?;
            }
            let mut st = to(convert::status(&id)?)?;
            st["job"] = to(queue::get(&id)?)?;
            Ok(st)
        }
        "convert_compose" => crate::compose::call(a),
        "convert_status" => to(convert::status(s(a, "id")?)?),
        "convert_cancel" => {
            convert::cancel(s(a, "id")?)?;
            to(convert::status(s(a, "id")?)?)
        }
        _ => Err(StudioError::NotFound(format!("tool {name}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// studios that already have tools (grows with each task)
    const STUDIOS_DONE: &[&str] = &["shorts", "queue", "convert", "ebook", "asset", "dashboard", "deck", "project", "audio"];

    #[test]
    fn every_tool_has_a_unique_name_and_an_object_schema() {
        let all = tools();
        let mut names: Vec<&str> = all.iter().map(|t| t.name.as_str()).collect();
        let n = names.len();
        names.sort();
        names.dedup();
        assert_eq!(n, names.len(), "duplicate tool names");
        for t in &all {
            assert_eq!(t.schema["type"], "object", "{} schema", t.name);
            assert!(t.name.starts_with(t.studio), "{} is not prefixed with its studio {}", t.name, t.studio);
            assert!(!t.description.is_empty(), "{} has no description", t.name);
        }
        for &studio in STUDIOS_DONE {
            assert!(all.iter().any(|t| t.studio == studio), "no tools for {studio}");
        }
    }

    #[test]
    fn queue_tools_work_through_call() {
        let k = call("queue_kinds", json!({})).unwrap();
        assert!(k.as_array().unwrap().iter().any(|x| x["kind"] == "convert.batch"));
        let st = call("queue_stats", json!({})).unwrap();
        assert!(st["lanes"]["render"]["limit"].as_u64().unwrap() >= 1);
        assert!(call("nope_tool", json!({})).is_err());
    }
}
