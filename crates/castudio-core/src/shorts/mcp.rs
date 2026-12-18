//! A Model Context Protocol server over stdio (newline-delimited JSON-RPC 2.0), so Claude Code and
//! Hermes can drive Shorts Studio as tools. Started by the `castudio-mcp` binary.
use super::api;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

const PROTOCOL: &str = "2025-06-18";

fn reply(out: &mut impl Write, id: Value, result: Result<Value, (i64, String)>) {
    let msg = match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, m)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": m } }),
    };
    let _ = writeln!(out, "{msg}");
    let _ = out.flush();
}

pub fn handle(method: &str, params: &Value) -> Result<Value, (i64, String)> {
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or(PROTOCOL),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "castudio-shorts", "version": env!("CARGO_PKG_VERSION") },
            "instructions": "CAStudio Shorts Studio: make 9:16 shorts in papercraft, pixelcore, stickman/isometric or any installed CALakon look (call shorts_styles for the list and each look's mode). \
                Flow: shorts_create (or shorts_from_document: from e-book chapters) -> beats (shorts_generate_script or write them with shorts_update) -> show the user and wait for their yes, then shorts_approve script -> \
                papercraft/pixelcore: shorts_agent_brief, build and render render/film.mp4 with that skill, shorts_voice, shorts_finish; \
                stickman/isometric and every CALakon engine look: shorts_stickman_scene, shorts_build. Long steps return a job: poll shorts_job. \
                Show the user qa/contact.jpg and the output path; approvals are the user's to give."
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({
            "tools": api::tools().into_iter().map(|t| json!({ "name": t.name, "description": t.description, "inputSchema": t.schema })).collect::<Vec<_>>()
        })),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(match api::call(name, args) {
                Ok(v) => json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }], "isError": false }),
                Err(e) => json!({ "content": [{ "type": "text", "text": e.to_string() }], "isError": true }),
            })
        }
        "resources/list" => Ok(json!({ "resources": [] })),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        m => Err((-32601, format!("method not found: {m}"))),
    }
}

/// Serve until stdin closes.
pub fn serve() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                reply(&mut out, Value::Null, Err((-32700, format!("parse error: {e}"))));
                continue;
            }
        };
        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or_default().to_string();
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        match msg.get("id").cloned() {
            // notifications (initialized, cancelled) get no answer
            None => continue,
            Some(id) => reply(&mut out, id, handle(&method, &params)),
        }
    }
}
