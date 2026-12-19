//! Model Context Protocol for all of CAStudio. `handle()` answers one JSON-RPC request; it is served over stdio
//! (`castudio-mcp`, newline-delimited JSON-RPC 2.0: Claude Code, Hermes, OpenClaw and other MCP clients) and over
//! HTTP (`POST /mcp` in the local server, Streamable HTTP with JSON responses: n8n's MCP Client). Tools come from
//! `crate::api`.
use crate::api;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

pub const PROTOCOL: &str = "2025-06-18";

pub const INSTRUCTIONS: &str = "CAStudio: local content studio. Tools by studio: shorts_* (9:16 shorts: script, look, voice, finish, publish pack, push), \
ebook_* (chapters, publish and build books, export EPUB/HTML/MD), deck_* (pitch decks, proposals, SPK: PDF and PPTX), audio_* (audio books, sound effects, music: MP3 + WAV), \
convert_* (convert and compress audio, video, images; image/audio to video), asset_* (CAForge asset library: search and reuse images and sounds), \
queue_* (every long job: list, wait, cancel, retry), dashboard_stats (everything at a glance). \
Long work returns a queue job: poll queue_get or queue_wait, or pass wait: true. \
Approvals (shorts_approve), deleting, cancelling the user's work and posting (shorts_push) are the user's decisions: ask first and act only on their yes. \
Shorts flow: shorts_create -> shorts_generate_script -> user approves -> shorts_build (engine looks) or shorts_agent_brief + shorts_finish (agent looks) -> shorts_publish_pack.";

fn reply_msg(id: Value, result: Result<Value, (i64, String)>) -> Value {
    match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, m)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": m } }),
    }
}

pub fn handle(method: &str, params: &Value) -> Result<Value, (i64, String)> {
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or(PROTOCOL),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": "castudio", "version": env!("CARGO_PKG_VERSION") },
            "instructions": INSTRUCTIONS
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({
            "tools": api::tools().into_iter().map(|t| json!({ "name": t.name, "description": t.description, "inputSchema": t.schema })).collect::<Vec<_>>()
        })),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(match api::call(name, args) {
                Ok(v) => json!({ "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }], "structuredContent": if v.is_object() { v.clone() } else { json!({ "result": v }) }, "isError": false }),
                Err(e) => json!({ "content": [{ "type": "text", "text": e.to_string() }], "isError": true }),
            })
        }
        "resources/list" => Ok(json!({ "resources": [] })),
        "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        m => Err((-32601, format!("method not found: {m}"))),
    }
}

/// Answer one JSON-RPC message (or a batch). `None` when nothing is owed (notifications, responses).
pub fn handle_message(msg: &Value) -> Option<Value> {
    if let Some(batch) = msg.as_array() {
        let out: Vec<Value> = batch.iter().filter_map(handle_message).collect();
        return if out.is_empty() { None } else { Some(Value::Array(out)) };
    }
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(|v| v.as_str())?;
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    Some(reply_msg(id, handle(method, &params)))
}

/// Serve over stdio until stdin closes, then let the jobs this process is running finish (up to 30 minutes).
pub fn serve() {
    serve_lines();
    if crate::queue::workers_running() {
        crate::queue::drain(std::time::Duration::from_secs(30 * 60));
    }
}

fn serve_lines() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle_message(&msg),
            Err(e) => Some(reply_msg(Value::Null, Err((-32700, format!("parse error: {e}"))))),
        };
        if let Some(r) = reply {
            let _ = writeln!(out, "{r}");
            let _ = out.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_list_and_call() {
        let init = handle_message(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "castudio");
        assert!(handle_message(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let list = handle_message(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
        let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        for n in ["shorts_create", "queue_list", "convert_start", "ebook_build"] {
            assert!(names.contains(&n), "{n} missing");
        }
        let call = handle_message(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "queue_kinds", "arguments": {} } })).unwrap();
        assert_eq!(call["result"]["isError"], false);
        let bad = handle_message(&json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "nope", "arguments": {} } })).unwrap();
        assert_eq!(bad["result"]["isError"], true);
        let batch = handle_message(&json!([{ "jsonrpc": "2.0", "id": 5, "method": "ping" }, { "jsonrpc": "2.0", "method": "x" }])).unwrap();
        assert_eq!(batch.as_array().unwrap().len(), 1);
        let unknown = handle_message(&json!({ "jsonrpc": "2.0", "id": 6, "method": "nope" })).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
    }
}
