//! The one control surface of Shorts Studio. The MCP server, the HTTP API and the CLI all go through
//! `call(tool, args)`; the Tauri commands call the same functions. Tool names and schemas are listed by `tools()`.
use super::*;
use serde_json::{json, Value};

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

fn id_schema(extra: Value) -> Value {
    let mut props = json!({ "id": { "type": "string", "description": "episode id (from shorts_list / shorts_create)" } });
    if let Value::Object(m) = extra {
        for (k, v) in m {
            props[k] = v;
        }
    }
    json!({ "type": "object", "properties": props, "required": ["id"] })
}

fn wait_prop() -> Value {
    json!({ "type": "boolean", "description": "run to the end before answering (default false: start a background job and poll shorts_job)" })
}

pub fn tools() -> Vec<Tool> {
    vec![
        Tool { name: "shorts_doctor", description: "Check which media tools this machine has (ffmpeg, h264, node, stick-figure engine and kit, papercraft/pixelcore skills, the calakon command and its styles, ElevenLabs key).", schema: json!({"type":"object","properties":{}}) },
        Tool { name: "shorts_styles", description: "List every look Shorts Studio can make: the built-in ones (papercraft, pixelcore, stickman, isometric) and every installed CALakon style, found by scanning the calakon-* skill folders for calakon.json. Each entry has key (use it as the episode style), name and description (id/en), mode (engine = CAStudio drives it end to end, agent = an agent builds the picture), langs, formats, preview (image path) and source.", schema: json!({"type":"object","properties":{}}) },
        Tool { name: "shorts_brand_get", description: "Read the brand kit (product name, tagline, domain and how the voice says it, colours, logo, English terms, sound folder, default voice) for a project, or the global one.", schema: json!({"type":"object","properties":{"project_id":{"type":"string"}}}) },
        Tool { name: "shorts_brand_save", description: "Save the brand kit for a project (or the global one when project_id is omitted). Pass the whole kit as `brand` (fields as shorts_brand_get returns them).", schema: json!({"type":"object","properties":{"project_id":{"type":"string"},"brand":{"type":"object"}},"required":["brand"]}) },
        Tool { name: "shorts_list", description: "List episodes (newest first) with their stage: brief, script-review, building, picture-ready, review, approved.", schema: json!({"type":"object","properties":{"project_id":{"type":"string"}}}) },
        Tool { name: "shorts_get", description: "Read one episode: beats, voice, beds, end card, approvals, job, stage and its folder paths.", schema: id_schema(json!({})) },
        Tool { name: "shorts_create", description: "Create an episode. style: papercraft | pixelcore (scene built by an agent from AGENT_BRIEF.md) or stickman | isometric (built by CAStudio with the stick-figure engine).", schema: json!({"type":"object","properties":{
            "title":{"type":"string"},"topic":{"type":"string","description":"the story or message"},
            "style":{"type":"string","description":"a look key from shorts_styles: papercraft, pixelcore, stickman, isometric, or an installed CALakon style (garis, isometrik, kertas, krayon:naive, krayon:storybook, neon, piksel)"},
            "lang":{"type":"string","enum":["id","en"]},"project_id":{"type":"string"},"duration":{"type":"number","description":"seconds, default 39"}},"required":["title","style"]}) },
        Tool { name: "shorts_from_document", description: "Create an episode from e-book chapters (CAStudio documents): the chapter text becomes the source material shorts_generate_script writes from, so the short says what the book says. Pass document_id or document_ids (same project). style defaults to stickman, which CAStudio builds fully by itself.", schema: json!({"type":"object","properties":{
            "document_id":{"type":"string","description":"a chapter's document id (from ebook chapters / list_documents)"},
            "document_ids":{"type":"array","items":{"type":"string"},"description":"several chapters of one project, used together"},
            "style":{"type":"string","description":"a look key from shorts_styles: papercraft, pixelcore, stickman, isometric, or an installed CALakon style (garis, isometrik, kertas, krayon:naive, krayon:storybook, neon, piksel)"},
            "lang":{"type":"string","enum":["id","en"]},
            "duration":{"type":"number","description":"seconds, 10-90 (default 39)"}}}) },
        Tool { name: "shorts_update", description: "Change an episode: pass a JSON object with any of title, topic, duration, beats [{id,start,end,caption,vo,visual}], voice {provider: elevenlabs|edge|kokoro|file|none, voice, model, en_model, speed, stability, similarity}, beds [{file,from,to,gain,fade}], end_card {enabled,at,append}, burn_captions. Changing beats withdraws the approvals.", schema: id_schema(json!({"patch":{"type":"object"}})) },
        Tool { name: "shorts_suggest", description: "Draft a new episode from a rough idea: title, fuller topic, look (style), language and length, using the project's Bible and brand kit. Returns the fields for shorts_create; creates nothing.", schema: json!({"type":"object","properties":{"idea":{"type":"string"},"project_id":{"type":"string"}},"required":["idea"]}) },
        Tool { name: "shorts_generate_script", description: "Write the beats with CAStudio's own AI provider (uses the Project Bible and brand kit). You may instead write the beats yourself with shorts_update.", schema: id_schema(json!({})) },
        Tool { name: "shorts_approve", description: "Record the USER's approval of a stage: script, stills or final. Call it only after the user said yes to that stage in their own words; never approve on your own.", schema: id_schema(json!({"stage":{"type":"string","enum":["script","stills","final"]},"approved":{"type":"boolean","description":"default true; false withdraws it"}})) },
        Tool { name: "shorts_agent_brief", description: "papercraft/pixelcore: write AGENT_BRIEF.md (beats, timing, file contract) into the episode folder and return it with a one-line prompt for the agent that builds the scene.", schema: id_schema(json!({})) },
        Tool { name: "shorts_stickman_scene", description: "stickman/isometric: save the scene.json you pass as `scene` (or, without it, let CAStudio's AI write one) and run the engine check. Returns the check output and a contact sheet path.", schema: id_schema(json!({"scene":{"type":"object"},"wait":wait_prop()})) },
        Tool { name: "shorts_voice", description: "Make the voice lines (vo/<beat>.wav) with the episode's provider and check each fits its beat. Unchanged lines are reused (no ElevenLabs credits spent twice). `only`: beat ids to remake.", schema: id_schema(json!({"only":{"type":"array","items":{"type":"string"}},"wait":wait_prop()})) },
        Tool { name: "shorts_build", description: "stickman/isometric: voice + render with the stick-figure engine, then finish (end card, loudness, QA). Several minutes.", schema: id_schema(json!({"wait":wait_prop()})) },
        Tool { name: "shorts_finish", description: "Turn render/film.mp4 into the finished short out/<id>.mp4: captions, end card, beds + stems + voice with ducking, -14 LUFS, H.264, then QA (qa/report.json, qa/contact.jpg).", schema: id_schema(json!({"wait":wait_prop()})) },
        Tool { name: "shorts_job", description: "State of the episode's background job (running | done | failed), its result, the last log lines and its entry in CAStudio's queue (queued/running, progress).", schema: id_schema(json!({})) },
        Tool { name: "shorts_cancel_job", description: "Stop the episode's queued or running job.", schema: id_schema(json!({})) },
        Tool { name: "shorts_stills", description: "Write stills at the given seconds (from the finished short, the film, or for stick-figure reels the engine) and return their paths, for the user to review.", schema: id_schema(json!({"at":{"type":"array","items":{"type":"number"}}})) },
        Tool { name: "shorts_publish_pack", description: "After finishing: write the posting copy (YouTube title/description/tags, TikTok, Instagram and X captions with hashtags) and render the cover (out/cover.jpg); saves out/publish.json and a copy-ready out/publish.md.", schema: id_schema(json!({"cover_at":{"type":"number","description":"second of the short to take the cover frame from"},"cover_text":{"type":"string"},"wait":wait_prop()})) },
        Tool { name: "shorts_publish_pack_save", description: "Save an edited publish pack (same shape shorts_get_publish_pack returns); re-renders the cover when cover_text or cover_at changed.", schema: id_schema(json!({"pack":{"type":"object"}})) },
        Tool { name: "shorts_get_publish_pack", description: "Read the publish pack (copy per platform, cover and video paths).", schema: id_schema(json!({})) },
        Tool { name: "shorts_push", description: "Queue the finished short to social platforms (youtube, tiktok, instagram, x, facebook, threads) through CAStudio's n8n publishing channel. Needs the user's final approval and a publish pack. Only when the user asked to post.", schema: id_schema(json!({"platforms":{"type":"array","items":{"type":"string","enum":["youtube","tiktok","instagram","x","facebook","threads"]}},"scheduled_at":{"type":"integer","description":"unix seconds; default in one minute"}})) },
        Tool { name: "shorts_share_text", description: "Ready-to-paste text for one platform (youtube, tiktok, instagram, x, facebook, threads): title, description or caption with hashtags, short caption, tags.", schema: id_schema(json!({"platform":{"type":"string","enum":["youtube","tiktok","instagram","x","facebook","threads"]}})) },
        Tool { name: "shorts_share_zip", description: "Make out/<id>-share.zip: the video (and its 16:9 / 1:1 / 4:5 versions when made), cover, publish.md and one text file per platform (share/<platform>.txt), to upload by hand or send to someone.", schema: id_schema(json!({})) },
        Tool { name: "shorts_reformat", description: "Make another frame shape of the finished short for platforms that prefer it: 16:9 (YouTube, Facebook), 1:1 or 4:5 (feeds). The vertical video sits over a blurred fill of itself; saved as out/<id>-16x9.mp4 etc.", schema: id_schema(json!({"format":{"type":"string","enum":["16:9","1:1","4:5"]}})) },
        Tool { name: "shorts_sounds", description: "List the loopable sounds in the brand kit's sound folder (for beds).", schema: json!({"type":"object","properties":{"project_id":{"type":"string"}}}) },
        Tool { name: "shorts_delete", description: "Move an episode folder to the shorts trash (.trash). Ask the user first.", schema: id_schema(json!({})) },
    ]
}

fn s<'a>(a: &'a Value, k: &str) -> Result<&'a str, StudioError> {
    a.get(k).and_then(|v| v.as_str()).ok_or_else(|| StudioError::Validation(format!("missing string argument '{k}'")))
}

fn opt<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty())
}

fn wait(a: &Value) -> bool {
    a.get("wait").and_then(|v| v.as_bool()).unwrap_or(false)
}

fn to<T: serde::Serialize>(v: T) -> Result<Value, StudioError> {
    Ok(serde_json::to_value(v)?)
}

pub fn episode_view(id: &str) -> Result<Value, StudioError> {
    let ep = load(id)?;
    let dir = episode_dir(id)?;
    let out = output_path(id)?;
    let p = |f: &str| {
        let x = dir.join(f);
        x.exists().then(|| x.to_string_lossy().to_string())
    };
    // Voice lines on disk: one vo/<beat>.wav per spoken beat, or one vo/full.wav.
    let spoken: Vec<&str> = ep.beats.iter().filter(|b| !b.vo.trim().is_empty()).map(|b| b.id.as_str()).collect();
    let full = dir.join("vo/full.wav").exists();
    let have = spoken.iter().filter(|b| full || dir.join("vo").join(format!("{b}.wav")).exists()).count();
    Ok(json!({
        "episode": ep,
        "stage": stage(&ep),
        "voice": { "lines": spoken.len(), "ready": have, "done": ep.voice.provider == "none" || (!spoken.is_empty() && have == spoken.len()) },
        "dir": dir,
        "paths": {
            "film": p("render/film.mp4"),
            "output": out.exists().then(|| out.to_string_lossy().to_string()),
            "contact_sheet": p("qa/contact.jpg"),
            "qa_report": p("qa/report.json"),
            "agent_brief": p("AGENT_BRIEF.md"),
            "scene": p("reel/scene.json"),
            "scene_contact_sheet": p("reel/qa/contact.jpg"),
        }
    }))
}

pub fn call(name: &str, a: Value) -> Result<Value, StudioError> {
    match name {
        "shorts_doctor" => to(kit::doctor()),
        "shorts_styles" => to(calakon::catalog()),
        "shorts_brand_get" => to(get_brand(opt(&a, "project_id"))?),
        "shorts_brand_save" => {
            let b: BrandKit = serde_json::from_value(a.get("brand").cloned().unwrap_or(Value::Null))?;
            save_brand(opt(&a, "project_id"), &b)?;
            to(b)
        }
        "shorts_list" => to(list(opt(&a, "project_id"))?),
        "shorts_get" => episode_view(s(&a, "id")?),
        "shorts_create" => {
            let ep = create(serde_json::from_value(a)?)?;
            episode_view(&ep.id)
        }
        "shorts_from_document" => {
            let mut ids: Vec<String> = a
                .get("document_ids")
                .and_then(|v| v.as_array())
                .map(|l| l.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                .unwrap_or_default();
            if let Some(id) = opt(&a, "document_id")
                && !ids.iter().any(|x| x == id)
            {
                ids.insert(0, id.to_string());
            }
            let style = match opt(&a, "style") {
                Some(st) => Some(serde_json::from_value::<Style>(Value::String(st.to_string()))?),
                None => None,
            };
            let ep = source::create_from(&ids, style, opt(&a, "lang").map(String::from), a.get("duration").and_then(|v| v.as_f64()).map(|d| d as f32))?;
            episode_view(&ep.id)
        }
        "shorts_update" => {
            let id = s(&a, "id")?;
            update(id, a.get("patch").cloned().unwrap_or(json!({})))?;
            episode_view(id)
        }
        "shorts_suggest" => to(script::suggest(s(&a, "idea").unwrap_or(""), opt(&a, "project_id"))?),
        "shorts_generate_script" => {
            let id = s(&a, "id")?;
            script::generate(id)?;
            episode_view(id)
        }
        "shorts_approve" => {
            let id = s(&a, "id")?;
            approve(id, s(&a, "stage")?, a.get("approved").and_then(|v| v.as_bool()).unwrap_or(true))?;
            episode_view(id)
        }
        "shorts_agent_brief" => to(agent::write(s(&a, "id")?)?),
        "shorts_stickman_scene" => {
            let id = s(&a, "id")?.to_string();
            let ep = load(&id)?;
            if !ep.style.is_engine() {
                return Err(StudioError::Validation("this episode is not a stick-figure look".into()));
            }
            match a.get("scene").cloned() {
                Some(scene) if scene.is_object() => to(stickman::save_scene(&id, scene)?),
                _ => to(jobs::start(&id, "scene", wait(&a), json!({}))?),
            }
        }
        "shorts_voice" => {
            let id = s(&a, "id")?.to_string();
            let only: Vec<String> = a.get("only").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            to(jobs::start(&id, "voice", wait(&a), json!({ "only": only }))?)
        }
        "shorts_build" => {
            let id = s(&a, "id")?.to_string();
            if !load(&id)?.style.is_engine() {
                return Err(StudioError::Validation("papercraft/pixelcore pictures are built by an agent: use shorts_agent_brief, then shorts_finish".into()));
            }
            to(jobs::start(&id, "build", wait(&a), json!({}))?)
        }
        "shorts_finish" => {
            let id = s(&a, "id")?.to_string();
            to(jobs::start(&id, "finish", wait(&a), json!({}))?)
        }
        "shorts_job" => to(jobs::view(s(&a, "id")?)?),
        "shorts_cancel_job" => to(jobs::cancel(s(&a, "id")?)?),
        "shorts_stills" => {
            let id = s(&a, "id")?;
            let ep = load(id)?;
            let at: Vec<f32> = a.get("at").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_else(|| {
                ep.beats.iter().map(|b| (b.start + b.end) / 2.0).collect()
            });
            let film = episode_dir(id)?.join("render/film.mp4");
            if ep.style.is_engine() && !film.exists() {
                to(stickman::stills(id, &at)?)
            } else {
                to(post::stills(id, &at)?)
            }
        }
        "shorts_publish_pack" => {
            let id = s(&a, "id")?.to_string();
            let args = json!({ "cover_at": a.get("cover_at").cloned().unwrap_or(Value::Null), "cover_text": opt(&a, "cover_text").unwrap_or("") });
            to(jobs::start(&id, "publish-pack", wait(&a), args)?)
        }
        "shorts_publish_pack_save" => {
            let id = s(&a, "id")?;
            let pack: publish::PublishPack = serde_json::from_value(a.get("pack").cloned().unwrap_or(Value::Null))?;
            let old = publish::load_pack(id)?;
            let cover_changed = old.as_ref().map(|o| o.cover_text != pack.cover_text || (o.cover_at - pack.cover_at).abs() > 0.01).unwrap_or(true);
            if cover_changed && !pack.cover_text.trim().is_empty() {
                publish::render_cover(id, pack.cover_at, &pack.cover_text)?;
            }
            to(publish::save_pack(id, pack)?)
        }
        "shorts_get_publish_pack" => to(publish::load_pack(s(&a, "id")?)?),
        "shorts_share_text" => {
            let id = s(&a, "id")?;
            let pack = publish::load_pack(id)?.ok_or_else(|| StudioError::Validation("make the publish pack first".into()))?;
            let p = s(&a, "platform")?;
            Ok(json!({ "platform": p, "label": publish::platform_label(p), "text": publish::share_text(&pack, p)? }))
        }
        "shorts_share_zip" => Ok(json!({ "zip": publish::share_zip(s(&a, "id")?)? })),
        "shorts_reformat" => Ok(json!({ "output": publish::reformat(s(&a, "id")?, s(&a, "format")?)? })),
        "shorts_push" => {
            let id = s(&a, "id")?;
            let platforms: Vec<String> = a.get("platforms").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_else(|| publish::PLATFORMS.iter().map(|s| s.to_string()).collect());
            to(publish::push(id, &platforms, a.get("scheduled_at").and_then(|v| v.as_i64()))?)
        }
        "shorts_sounds" => {
            let b = get_brand(opt(&a, "project_id"))?;
            let mut v: Vec<String> = vec![];
            if !b.sound_dir.is_empty() {
                fn walk(dir: &std::path::Path, root: &std::path::Path, v: &mut Vec<String>) {
                    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                        let p = e.path();
                        if p.is_dir() {
                            walk(&p, root, v);
                        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| ["opus", "ogg", "mp3", "wav", "flac", "m4a"].contains(&x)) {
                            v.push(rel(root, &p));
                        }
                    }
                }
                let root = std::path::PathBuf::from(&b.sound_dir);
                walk(&root, &root, &mut v);
            }
            v.sort();
            to(json!({ "sound_dir": b.sound_dir, "files": v }))
        }
        "shorts_delete" => {
            delete(s(&a, "id")?)?;
            Ok(json!({ "ok": true }))
        }
        _ => Err(StudioError::NotFound(format!("tool {name}"))),
    }
}
