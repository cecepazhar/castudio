//! Stick-figure looks (stickman, isometric): the picture is drawn from data by the stick-figure engine,
//! so CAStudio can do the whole reel itself: beats -> script.json, AI (or an agent) -> scene.json,
//! `sf check`, voice, `sf build`, then the brand end card is appended in `post::finish`.
use super::kit::{self, log};
use super::script::extract_json;
use super::voice;
use super::{episode_dir, load, Episode};
use crate::ai::{generate_completion, GenerateAiRequest};
use crate::error::StudioError;
use serde::Serialize;
use std::path::{Path, PathBuf};

fn sf() -> Result<PathBuf, StudioError> {
    kit::sf_engine()
        .map(|e| e.join("sf"))
        .ok_or_else(|| StudioError::Media("the stick-figure engine is not installed (skill stick-figure)".into()))
}

pub fn reel_dir(dir: &Path) -> PathBuf {
    dir.join("reel")
}

fn run_sf(dir: &Path, cmd: &[&str]) -> Result<String, StudioError> {
    let reel = reel_dir(dir);
    let mut a = vec![sf()?.to_string_lossy().to_string()];
    a.extend(cmd.iter().map(|s| s.to_string()));
    kit::run(dir, &reel, "bash", &a, &[])
}

fn script_lines(ep: &Episode) -> Vec<String> {
    ep.beats.iter().map(|b| b.vo.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// Write script.json (one sentence per voiced beat) into the reel folder.
pub fn write_script(ep: &Episode, dir: &Path) -> Result<Vec<String>, StudioError> {
    let reel = reel_dir(dir);
    std::fs::create_dir_all(&reel)?;
    let lines = script_lines(ep);
    if lines.is_empty() {
        return Err(StudioError::Validation("no voice lines in the beats".into()));
    }
    std::fs::write(reel.join("script.json"), serde_json::to_string_pretty(&lines)?)?;
    if !reel.join("captions.json").exists() {
        std::fs::write(reel.join("captions.json"), "{}\n")?;
    }
    Ok(lines)
}

fn reference() -> String {
    kit::skill_dir("stick-figure").and_then(|d| std::fs::read_to_string(d.join("reference/scene.md")).ok()).unwrap_or_default()
}

fn scene_prompt(ep: &Episode, lines: &[String], vocab: &str, feedback: Option<&str>) -> String {
    let beats = ep
        .beats
        .iter()
        .filter(|b| !b.vo.trim().is_empty())
        .enumerate()
        .map(|(i, b)| format!("line {i}: \"{}\"  — picture: {}", b.vo.trim(), b.visual))
        .collect::<Vec<_>>()
        .join("\n");
    let mut p = format!(
        "Write scene.json for a stick-figure reel (style \"{style}\", lang \"{lang}\").\n\n\
         The script.json sentences and what each should show:\n{beats}\n\n\
         Rules: 8-12 shots (split long sentences with \"from\"), first shot camera \"zoomPunch\" with a shocked or moving actor, \
         every shot changes something at a spoken word (beats, prop show, title), at most 3 actors and 6 props per shot, \
         words in at/show/from must be words spoken in that shot (lowercase as spoken), titles 1-3 words that add information.\n\n\
         FORMAT REFERENCE:\n{reference}\n\nACCEPTED NAMES (sf vocab):\n{vocab}\n\n\
         Reply with the scene.json object only.",
        style = ep.style.name(),
        lang = ep.lang,
        reference = reference(),
    );
    if let Some(f) = feedback {
        p.push_str(&format!("\n\nYour previous scene.json failed the engine check. Fix every FAIL:\n{f}"));
    }
    let _ = lines;
    p
}

#[derive(Debug, Serialize)]
pub struct SceneResult {
    pub ok: bool,
    pub attempts: u32,
    pub check: String,
    pub contact_sheet: Option<String>,
}

/// Check scene.json with the engine. Returns (passed, output).
pub fn check(dir: &Path) -> (bool, String) {
    match run_sf(dir, &["check"]) {
        Ok(out) => (true, out),
        Err(e) => (false, e.to_string()),
    }
}

/// Let CAStudio's AI write scene.json and fix it until `sf check` passes (3 tries).
pub fn generate_scene(id: &str) -> Result<SceneResult, StudioError> {
    let ep = load(id)?;
    if ep.style.is_calakon() {
        let r = super::calakon::generate_scene(id)?;
        return Ok(SceneResult { ok: r.ok, attempts: r.attempts, check: r.check, contact_sheet: r.contact_sheet });
    }
    if !ep.approvals.script {
        return Err(StudioError::Validation("approve the script first".into()));
    }
    let dir = episode_dir(id)?;
    let lines = write_script(&ep, &dir)?;
    let vocab = run_sf(&dir, &["vocab"]).unwrap_or_default();
    let mut feedback: Option<String> = None;
    for attempt in 1..=3 {
        log(&dir, &format!("scene: AI draft {attempt}"));
        let res = generate_completion(GenerateAiRequest {
            project_id: ep.project_id.clone(),
            document_id: None,
            system_instruction: Some("You write scene.json files for a stick-figure animation engine. Answer with strict JSON only.".into()),
            user_prompt: scene_prompt(&ep, &lines, &vocab, feedback.as_deref()),
            temperature: Some(0.5),
        })?;
        let mut scene = extract_json(&res.text)?;
        scene["style"] = serde_json::json!(ep.style.name());
        scene["lang"] = serde_json::json!(ep.lang);
        std::fs::write(reel_dir(&dir).join("scene.json"), serde_json::to_string_pretty(&scene)?)?;
        let (ok, out) = check(&dir);
        if ok {
            return Ok(SceneResult { ok, attempts: attempt, check: tail(&out), contact_sheet: contact(&dir) });
        }
        let report = std::fs::read_to_string(reel_dir(&dir).join("qa/report.json")).unwrap_or(out);
        feedback = Some(report.chars().take(4000).collect());
    }
    Ok(SceneResult { ok: false, attempts: 3, check: feedback.unwrap_or_default(), contact_sheet: contact(&dir) })
}

/// Save a scene.json written elsewhere (an agent) and check it.
pub fn save_scene(id: &str, scene: serde_json::Value) -> Result<SceneResult, StudioError> {
    let ep = load(id)?;
    if ep.style.is_calakon() {
        let r = super::calakon::save_scene(id, scene)?;
        return Ok(SceneResult { ok: r.ok, attempts: r.attempts, check: r.check, contact_sheet: r.contact_sheet });
    }
    let dir = episode_dir(id)?;
    write_script(&ep, &dir)?;
    let mut scene = scene;
    scene["style"] = serde_json::json!(ep.style.name());
    scene["lang"] = serde_json::json!(ep.lang);
    std::fs::write(reel_dir(&dir).join("scene.json"), serde_json::to_string_pretty(&scene)?)?;
    let (ok, out) = check(&dir);
    Ok(SceneResult { ok, attempts: 1, check: tail(&out), contact_sheet: contact(&dir) })
}

fn tail(s: &str) -> String {
    let v: Vec<&str> = s.lines().collect();
    v[v.len().saturating_sub(25)..].join("\n")
}

fn contact(dir: &Path) -> Option<String> {
    let p = reel_dir(dir).join("qa/contact.jpg");
    p.exists().then(|| p.to_string_lossy().to_string())
}

/// Voice + render with the engine; the result lands in render/film.mp4 for `post::finish`.
pub fn build(id: &str) -> Result<String, StudioError> {
    let ep = load(id)?;
    if ep.style.is_calakon() {
        return super::calakon::build(id);
    }
    if !ep.approvals.script {
        return Err(StudioError::Validation("approve the script first".into()));
    }
    let dir = episode_dir(id)?;
    let reel = reel_dir(&dir);
    write_script(&ep, &dir)?;
    if !reel.join("scene.json").exists() {
        return Err(StudioError::Validation("no scene.json yet: generate the scene first".into()));
    }
    // voice: engine voices directly, everything else through CAStudio's voice pipeline joined into one take
    let v = &ep.voice;
    match v.provider.as_str() {
        "edge" | "kokoro" => {
            run_sf(&dir, &["voice", &v.provider, &v.voice])?;
        }
        "none" => return Err(StudioError::Validation("a stick-figure reel is timed by its voice; pick a voice provider".into())),
        _ => {
            let full = dir.join("vo/full.wav");
            if v.provider != "file" || !full.exists() {
                voice::generate(id, &[])?;
                let mut a = kit::args(&["-v", "error", "-y"]);
                let files: Vec<PathBuf> = ep.beats.iter().filter(|b| !b.vo.trim().is_empty()).map(|b| voice::beat_file(&dir, &b.id)).collect();
                for f in &files {
                    a.push("-i".into());
                    a.push(f.to_string_lossy().into());
                }
                let mut chain = String::new();
                for i in 0..files.len() {
                    chain.push_str(&format!("[{i}:a]apad=pad_dur=0.25[p{i}];"));
                }
                for i in 0..files.len() {
                    chain.push_str(&format!("[p{i}]"));
                }
                chain.push_str(&format!("concat=n={}:v=0:a=1[o]", files.len()));
                a.extend(kit::args(&["-filter_complex", &chain, "-map", "[o]", "-ac", "1", "-ar", "44100", "vo/full.wav"]));
                kit::run(&dir, &dir, &kit::ffmpeg(), &a, &[])?;
            }
            run_sf(&dir, &["voice", &full.to_string_lossy()])?;
        }
    }
    let out = run_sf(&dir, &["build"])?;
    let built = reel.join("reel.mp4");
    if !built.exists() {
        return Err(StudioError::Media("the engine finished without reel/reel.mp4".into()));
    }
    std::fs::create_dir_all(dir.join("render"))?;
    std::fs::copy(&built, dir.join("render/film.mp4"))?;
    Ok(tail(&out))
}

/// Stills from the engine (before the voice exists the timing is estimated).
pub fn stills(id: &str, at: &[f32]) -> Result<Vec<String>, StudioError> {
    if load(id)?.style.is_calakon() {
        return super::calakon::stills(id, at);
    }
    let dir = episode_dir(id)?;
    let list = at.iter().map(|t| format!("{t}")).collect::<Vec<_>>().join(",");
    run_sf(&dir, &["stills", &list])?;
    let mut v: Vec<String> = std::fs::read_dir(reel_dir(&dir).join("stills"))?.flatten().map(|e| e.path().to_string_lossy().to_string()).collect();
    v.sort();
    Ok(v)
}
