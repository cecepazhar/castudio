//! In-app chat agent: you talk to a model (OpenCode Go, or any OpenAI-compatible provider) and it does
//! the work by calling the same Shorts tools the MCP server offers. Approving stages and deleting stay
//! with the user (buttons in the UI), so those two tools are not given to the model.
use super::api;
use crate::error::StudioError;
use crate::prefs::{get_ai_settings, get_setting, save_setting};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const HIDDEN: [&str; 2] = ["shorts_approve", "shorts_delete"];
const MAX_ROUNDS: usize = 10;
pub const OPENCODE_GO_URL: &str = "https://opencode.ai/inference/go/openai/v1";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AgentSettings {
    /// empty = use the main AI provider from Settings
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

pub fn get_agent_settings(masked: bool) -> Result<AgentSettings, StudioError> {
    let key = get_setting("agent_api_key")?.unwrap_or_default();
    Ok(AgentSettings {
        base_url: get_setting("agent_base_url")?.unwrap_or_default(),
        api_key: if masked && !key.is_empty() { format!("••••{}", &key[key.len().saturating_sub(4)..]) } else { key },
        model: get_setting("agent_model")?.unwrap_or_default(),
    })
}

pub fn save_agent_settings(s: &AgentSettings) -> Result<(), StudioError> {
    save_setting("agent_base_url", s.base_url.trim())?;
    save_setting("agent_model", s.model.trim())?;
    let k = s.api_key.trim();
    if !k.starts_with('•') {
        save_setting("agent_api_key", k)?;
    }
    Ok(())
}

/// The provider the chat uses: its own settings, else the main AI provider.
/// The reasoning effort for the chat: the main setting, but only while the chat uses the main model.
fn effort(model: &str) -> String {
    get_ai_settings().ok().filter(|m| m.model == model).map(|m| m.reasoning_effort.trim().to_string()).unwrap_or_default()
}

fn provider() -> Result<(String, String, String), StudioError> {
    let a = get_agent_settings(false)?;
    let main = get_ai_settings()?;
    let own = !a.base_url.trim().is_empty();
    let base = if own { a.base_url } else { main.base_url };
    let key = if own || !a.api_key.is_empty() { a.api_key } else { main.api_key };
    let model = if a.model.trim().is_empty() { main.model } else { a.model };
    Ok((base.trim().trim_end_matches('/').to_string(), key.trim().to_string(), model))
}

fn agent(secs: u64) -> ureq::Agent {
    crate::ai::provider_agent(secs)
}

fn get_json(url: &str, key: &str) -> Result<Value, StudioError> {
    let mut req = agent(30).get(url);
    if !key.is_empty() {
        req = req.header("Authorization", &format!("Bearer {key}"));
    }
    let mut res = req.call().map_err(|e| StudioError::Ai(format!("{url}: {e}")))?;
    let status = res.status().as_u16();
    let body = res.body_mut().read_to_string().map_err(|e| StudioError::Ai(e.to_string()))?;
    if status != 200 {
        return Err(StudioError::Ai(crate::ai::provider_error(status, &body)));
    }
    serde_json::from_str(&body).map_err(|e| StudioError::Ai(format!("not JSON: {e}")))
}

/// A model a provider offers. `chat` is false when the provider says the model only speaks another API
/// (Anthropic messages, OpenAI responses, embeddings...): CAStudio talks chat-completions only.
#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub chat: bool,
    pub tools: bool,
    /// reasoning_effort values the model accepts; empty = no effort control
    pub efforts: Vec<String>,
}

/// GET {base}/models. An empty key falls back to the saved main AI key.
pub fn models_at(base: &str, key: &str) -> Result<Vec<ModelInfo>, StudioError> {
    let base = base.trim().trim_end_matches('/');
    let key = if key.trim().is_empty() || key.starts_with('•') { get_ai_settings()?.api_key } else { key.trim().to_string() };
    let v = get_json(&format!("{base}/models"), &key)?;
    let mut out: Vec<ModelInfo> = v["data"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    let id = m["id"].as_str()?.to_string();
                    let chat = match m["api"].as_object() {
                        Some(api) if !api.is_empty() => api.contains_key("chat-completions"),
                        _ => m["type"].as_str().map_or(true, |t| t == "chat"),
                    };
                    let tools = m["capabilities"]["tools"]["supported"].as_bool().unwrap_or(true);
                    let efforts = m["capabilities"]["reasoning"]["effort"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|e| e.as_str().map(String::from)).collect())
                        .unwrap_or_default();
                    Some(ModelInfo { name: m["name"].as_str().unwrap_or(&id).to_string(), id, chat, tools, efforts })
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.chat.cmp(&a.chat).then(a.id.cmp(&b.id)));
    Ok(out)
}

/// Model ids the chat provider offers that it can use (chat-completions).
pub fn list_models() -> Result<Vec<String>, StudioError> {
    let (base, key, _) = provider()?;
    Ok(models_at(&base, &key)?.into_iter().filter(|m| m.chat).map(|m| m.id).collect())
}

fn tool_defs() -> Vec<Value> {
    api::tools()
        .into_iter()
        .filter(|t| !HIDDEN.contains(&t.name))
        .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.schema } }))
        .collect()
}

fn system_prompt() -> String {
    "You are the producer inside CAStudio Shorts Studio. You make 9:16 shorts for the user by calling tools; reply in the user's language (Indonesian by default), briefly.\n\
     Flow: shorts_create (or shorts_from_document when the short should say what an e-book chapter says) -> beats (shorts_generate_script, or write them yourself with shorts_update) -> show the beats to the user and ask them to approve the script with the Approve button (you cannot approve) -> \
     papercraft/pixelcore: shorts_agent_brief (the picture is built by Claude Code or Hermes from that brief; give the user its one-line prompt), then shorts_voice, and shorts_finish once render/film.mp4 exists; \
     stickman/isometric: shorts_stickman_scene, then shorts_build. After finishing: shorts_publish_pack for title, captions, tags and cover; shorts_push queues it to YouTube/TikTok/Instagram/X once the user approved the final video.\n\
     Long steps start a background job: say it is running and stop; don't poll shorts_job more than once per reply. Never invent results: report what the tools returned, with file paths."
        .into()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ChatSession {
    pub id: String,
    pub episode_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    /// full OpenAI-style message list, tool calls included
    pub messages: Vec<Value>,
    pub updated_at: i64,
}

#[derive(Debug, Serialize)]
pub struct Action {
    pub tool: String,
    pub args: Value,
    pub ok: bool,
    pub summary: String,
}

#[derive(Debug, Serialize)]
pub struct ChatReply {
    pub session_id: String,
    pub reply: String,
    pub actions: Vec<Action>,
    pub model: String,
    /// the episode the tools last created or worked on, so the UI can open it
    pub episode_id: Option<String>,
}

fn session_path(id: &str) -> Result<std::path::PathBuf, StudioError> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(StudioError::Validation("bad session id".into()));
    }
    let d = super::shorts_root().join(".chat");
    std::fs::create_dir_all(&d)?;
    Ok(d.join(format!("{id}.json")))
}

pub fn load_session(id: &str) -> Result<ChatSession, StudioError> {
    let s = std::fs::read_to_string(session_path(id)?).map_err(|_| StudioError::NotFound(format!("chat {id}")))?;
    Ok(serde_json::from_str(&s)?)
}

/// The user/assistant turns of a session, for showing it again.
pub fn transcript(id: &str) -> Result<Vec<Value>, StudioError> {
    Ok(load_session(id)?
        .messages
        .into_iter()
        .filter(|m| matches!(m["role"].as_str(), Some("user") | Some("assistant")) && m["content"].as_str().is_some_and(|c| !c.is_empty()))
        .map(|m| json!({ "role": m["role"], "content": m["content"] }))
        .collect())
}

fn complete(base: &str, key: &str, model: &str, session: &str, messages: &[Value]) -> Result<Value, StudioError> {
    let mut body = json!({ "model": model, "messages": messages, "tools": tool_defs(), "tool_choice": "auto", "temperature": 0.3, "stream": false });
    let e = effort(model);
    if !e.is_empty() {
        body["reasoning_effort"] = json!(e);
    }
    let mut req = agent(180)
        .post(&format!("{base}/chat/completions"))
        .header("Content-Type", "application/json")
        .header("x-opencode-session", session);
    if !key.is_empty() {
        req = req.header("Authorization", &format!("Bearer {key}"));
    }
    let mut res = req.send_json(&body).map_err(|e| StudioError::Ai(format!("{base}: {e}")))?;
    let status = res.status().as_u16();
    let text = res.body_mut().read_to_string().map_err(|e| StudioError::Ai(e.to_string()))?;
    if status != 200 {
        return Err(StudioError::Ai(crate::ai::provider_error(status, &text)));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| StudioError::Ai(format!("not JSON: {e}")))?;
    v["choices"][0]["message"].as_object().map(|m| Value::Object(m.clone())).ok_or_else(|| StudioError::Ai(format!("no message in reply: {}", text.chars().take(300).collect::<String>())))
}

fn summarize(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 160 { format!("{}…", &s[..s.char_indices().take_while(|(i, _)| *i < 160).last().map(|(i, c)| i + c.len_utf8()).unwrap_or(0)]) } else { s }
}

/// One user message: the model may call tools for up to 10 rounds, then answers.
/// What the model should know about the project the user has open: the brief and its Bible.
fn project_context(pid: &str) -> Option<String> {
    let p = crate::project::get_project(pid).ok()?;
    let mut s = format!(
        "The user has project `{}` (\"{}\") open. New episodes belong to it: shorts_create gets project_id \"{}\" (it is added for you if you leave it out), and its brand kit and Bible apply.\n\
         Project: {}. Audience: {}. Tone: {}. Language: {}.",
        p.id, p.title, p.id, p.description, p.target_audience, p.default_tone, p.output_language
    );
    if let Ok(b) = crate::project::get_bible(pid) {
        for (k, v) in [("Core facts", &b.core_facts), ("Key terms", &b.key_terms), ("Voice sample", &b.voice_sample), ("Guidelines", &b.guidelines), ("Stories", &b.stories)] {
            if !v.trim().is_empty() {
                s.push_str(&format!("\n{k}: {}", v.chars().take(1500).collect::<String>()));
            }
        }
    }
    Some(s)
}

pub fn send(session_id: Option<&str>, episode_id: Option<&str>, message: &str) -> Result<ChatReply, StudioError> {
    send_in(session_id, episode_id, None, message)
}

/// One user message, with the project the user has open (if any).
pub fn send_in(session_id: Option<&str>, episode_id: Option<&str>, project_id: Option<&str>, message: &str) -> Result<ChatReply, StudioError> {
    let (base, key, model) = provider()?;
    if base.is_empty() || model.is_empty() {
        return Err(StudioError::Validation("set the chat AI provider (base URL and model) in Shorts settings".into()));
    }
    let mut sess = match session_id.filter(|s| !s.is_empty()) {
        Some(id) => load_session(id)?,
        None => ChatSession { id: uuid::Uuid::new_v4().simple().to_string()[..12].to_string(), messages: vec![json!({ "role": "system", "content": system_prompt() })], ..Default::default() },
    };
    if let Some(e) = episode_id.filter(|e| !e.is_empty()) {
        if sess.episode_id.as_deref() != Some(e) {
            sess.messages.push(json!({ "role": "system", "content": format!("The user has episode `{e}` open in the Shorts page; it is the one they mean unless they say otherwise.") }));
            sess.episode_id = Some(e.into());
        }
    }
    let project_id = project_id.filter(|p| !p.is_empty());
    if let Some(p) = project_id {
        if sess.project_id.as_deref() != Some(p) {
            if let Some(ctx) = project_context(p) {
                sess.messages.push(json!({ "role": "system", "content": ctx }));
            }
            sess.project_id = Some(p.into());
        }
    }
    sess.messages.push(json!({ "role": "user", "content": message }));
    let mut touched: Option<String> = None;
    let mut actions = vec![];
    let mut reply = String::new();
    for _ in 0..MAX_ROUNDS {
        let msg = complete(&base, &key, &model, &sess.id, &sess.messages)?;
        let calls = msg["tool_calls"].as_array().cloned().unwrap_or_default();
        let mut keep = msg.clone();
        if keep["content"].is_null() {
            keep["content"] = json!("");
        }
        sess.messages.push(keep);
        if calls.is_empty() {
            reply = msg["content"].as_str().unwrap_or_default().to_string();
            break;
        }
        for c in calls {
            let name = c["function"]["name"].as_str().unwrap_or_default().to_string();
            let mut args: Value = c["function"]["arguments"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(json!({}));
            // A new episode belongs to the project the user has open, so it shows up where they are looking.
            if name == "shorts_create" {
                if let (Some(p), Some(o)) = (project_id, args.as_object_mut()) {
                    o.entry("project_id").or_insert(json!(p));
                }
            }
            let res = if HIDDEN.contains(&name.as_str()) {
                Err(StudioError::Validation(format!("{name} is for the user only")))
            } else {
                api::call(&name, args.clone())
            };
            if let Ok(v) = &res {
                if let Some(id) = v["episode"]["id"].as_str().or(args["id"].as_str()) {
                    touched = Some(id.to_string());
                }
            }
            let (ok, content) = match &res {
                Ok(v) => (true, v.to_string()),
                Err(e) => (false, format!("ERROR: {e}")),
            };
            actions.push(Action { tool: name.clone(), args, ok, summary: match &res { Ok(v) => summarize(v), Err(e) => e.to_string() } });
            sess.messages.push(json!({ "role": "tool", "tool_call_id": c["id"], "content": content.chars().take(12000).collect::<String>() }));
        }
    }
    if reply.is_empty() {
        reply = "(berhenti setelah 10 langkah tools; minta saya lanjutkan bila perlu)".into();
    }
    sess.updated_at = chrono::Utc::now().timestamp_millis();
    std::fs::write(session_path(&sess.id)?, serde_json::to_string(&sess)?)?;
    Ok(ChatReply { session_id: sess.id, reply, actions, model, episode_id: touched })
}
