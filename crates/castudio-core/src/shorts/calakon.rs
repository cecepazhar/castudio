//! CALakon integration. CALakon (github.com/cecepazhar/calakon) is the open toolkit behind the newer looks: every look
//! is a skill folder `calakon-<id>/` with a `calakon.json` manifest, and one `calakon` command does the pipeline.
//!
//! * styles come from scanning those manifests, not from a fixed list (`styles()`, tool `shorts_styles`);
//! * the media tools are found the way CALakon itself finds them (`cli()`, `kit_dir()`, see `kit.rs`);
//! * an engine-mode look is driven end to end with `calakon`: beats -> `script.json`, AI -> `scene.json`,
//!   `calakon check`, `calakon voice`, `calakon build`; the result lands in `render/film.mp4` and `post::finish`
//!   adds the brand end card, exactly as for the stick-figure looks.
//!
//! A `Style::Calakon(key)` is `id` or `id:look` (krayon has two looks: `krayon:naive`, `krayon:storybook`).
use super::kit::{self, args, log};
use super::script::extract_json;
use super::voice::{LineFit, VoiceReport};
use super::{episode_dir, get_brand, load, Episode, Style};
use crate::ai::{generate_completion, GenerateAiRequest};
use crate::error::StudioError;
use crate::prefs::get_setting;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

// ---------- where things are ----------

fn home() -> PathBuf {
    directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
}

fn setting(key: &str) -> Option<String> {
    get_setting(key).ok().flatten().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// CALakon's kit (node_modules, browsers, venv, models). Never inside the repo.
pub fn kit_dir() -> PathBuf {
    if let Ok(p) = std::env::var("CALAKON_KIT") {
        return PathBuf::from(p);
    }
    if cfg!(windows) {
        std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| home().join("AppData").join("Local")).join("calakon")
    } else {
        std::env::var("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".local/share")).join("calakon")
    }
}

fn config_dir() -> PathBuf {
    if cfg!(windows) {
        std::env::var("APPDATA").map(PathBuf::from).unwrap_or_else(|_| home().join("AppData").join("Roaming")).join("calakon")
    } else {
        std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".config")).join("calakon")
    }
}

/// The repo folder the installer recorded in CALakon's config.
fn repo_dir() -> Option<PathBuf> {
    let s = std::fs::read_to_string(config_dir().join("config.json")).ok()?;
    let v: Value = serde_json::from_str(&s).ok()?;
    v.get("repo").and_then(|r| r.as_str()).map(PathBuf::from).filter(|p| p.join("skills").exists())
}

/// Folders that may hold `calakon-*` skills, in CALakon's own order plus a CAStudio setting.
pub fn skill_roots() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = vec![];
    if let Some(s) = setting("shorts_calakon_skills") {
        v.extend(std::env::split_paths(&s));
    }
    if let Some(p) = std::env::var_os("CALAKON_STYLES_PATH") {
        v.extend(std::env::split_paths(&p));
    }
    if let Some(r) = repo_dir() {
        v.push(r.join("skills"));
    }
    let h = home();
    for d in [".claude/skills", ".hermes/skills", ".agents/skills"] {
        v.push(h.join(d));
    }
    v
}

/// Python of the CALakon kit (edge-tts, kokoro, faster-whisper), when installed.
pub fn kit_python() -> Option<PathBuf> {
    let k = kit_dir();
    [k.join("venv/Scripts/python.exe"), k.join("venv/bin/python")].into_iter().find(|p| p.exists())
}

/// node_modules of the CALakon kit (playwright, ffmpeg-static), when installed.
pub fn kit_node_modules() -> Option<PathBuf> {
    Some(kit_dir().join("node/node_modules")).filter(|p| p.exists())
}

/// Playwright's browsers folder in the CALakon kit; set when a playwright from that kit is used.
pub fn kit_browsers() -> Option<PathBuf> {
    Some(kit_dir().join("browsers")).filter(|p| p.exists())
}

// ---------- styles ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Localized {
    pub id: String,
    pub en: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
struct Manifest {
    id: String,
    name: Localized,
    description: Localized,
    version: String,
    mode: String,
    looks: Vec<String>,
    langs: Vec<String>,
    formats: Vec<String>,
    preview: String,
}

impl Default for Manifest {
    fn default() -> Self {
        Self { id: String::new(), name: Localized::default(), description: Localized::default(), version: String::new(), mode: "engine".into(), looks: vec![], langs: vec![], formats: vec![], preview: String::new() }
    }
}

/// One selectable look in /shorts.
#[derive(Debug, Clone, Serialize)]
pub struct StyleInfo {
    /// what an episode stores: `id` or `id:look`
    pub key: String,
    pub id: String,
    pub look: Option<String>,
    pub name: Localized,
    pub description: Localized,
    pub version: String,
    /// engine (CAStudio drives `calakon` end to end) | agent (an agent builds the picture)
    pub mode: String,
    pub langs: Vec<String>,
    pub formats: Vec<String>,
    /// absolute path of the preview image, when the skill ships one
    pub preview: Option<String>,
    pub dir: String,
    /// calakon | builtin
    pub source: String,
}

fn read_manifests() -> Vec<(Manifest, PathBuf)> {
    let mut out = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    let mut dirs: HashSet<PathBuf> = HashSet::new();
    for root in skill_roots() {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        let mut names: Vec<_> = rd.flatten().collect();
        names.sort_by_key(|e| e.file_name());
        for e in names {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("calakon-") {
                continue;
            }
            let dir = e.path();
            let Ok(text) = std::fs::read_to_string(dir.join("calakon.json")) else { continue };
            let Ok(m) = serde_json::from_str::<Manifest>(&text) else { continue };
            if m.id.is_empty() || name != format!("calakon-{}", m.id) {
                continue;
            }
            // the same folder linked into several agent folders counts once
            let real = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
            if !dirs.insert(real) || !seen.insert(m.id.clone()) {
                continue;
            }
            out.push((m, dir));
        }
    }
    out
}

/// `id` or `id:look` -> (id, look).
pub fn split_key(key: &str) -> (&str, Option<&str>) {
    match key.split_once(':') {
        Some((a, b)) if !b.is_empty() => (a, Some(b)),
        _ => (key, None),
    }
}

/// Every look Shorts Studio can make: the four built-in looks, then the installed CALakon styles.
pub fn catalog() -> Vec<StyleInfo> {
    let builtin = |key: &str, name: &str, mode: &str, en: &str, id: &str| StyleInfo {
        key: key.into(),
        id: key.into(),
        look: None,
        name: Localized { id: name.into(), en: name.into() },
        description: Localized { id: id.into(), en: en.into() },
        version: String::new(),
        mode: mode.into(),
        langs: vec!["id".into(), "en".into()],
        formats: vec!["9:16".into()],
        preview: None,
        dir: String::new(),
        source: "builtin".into(),
    };
    let mut v = vec![
        builtin("papercraft", "Papercraft", "agent", "3D paper diorama, the scene is built by an agent", "Diorama kertas 3D, adegan dibangun agent"),
        builtin("pixelcore", "Pixelcore", "agent", "Layered glowing pixel art, the scene is built by an agent", "Pixel art berlapis dan bercahaya, adegan dibangun agent"),
        builtin("stickman", "Stickman", "engine", "Stick-figure cartoon, fully automatic", "Kartun stickman, otomatis penuh"),
        builtin("isometric", "Isometric", "engine", "Isometric diorama with stick figures, fully automatic", "Diorama isometrik dengan stickman, otomatis penuh"),
    ];
    v.extend(styles());
    v
}

/// Keys for a style's looks: one key when it has a single look; with several, one per look, where the `default`
/// look is the bare id (`pensil`) and the others are `id:look` (`pensil:colored`, `krayon:naive`).
pub fn look_keys(id: &str, looks: &[String]) -> Vec<(String, Option<String>)> {
    if looks.len() <= 1 {
        return vec![(id.to_string(), None)];
    }
    looks.iter().map(|l| if l == "default" { (id.to_string(), None) } else { (format!("{id}:{l}"), Some(l.clone())) }).collect()
}

/// Every look the installed CALakon styles offer (a style with several looks gives one entry per look).
pub fn styles() -> Vec<StyleInfo> {
    let mut v = vec![];
    for (m, dir) in read_manifests() {
        let preview = Some(dir.join(&m.preview)).filter(|p| !m.preview.is_empty() && p.exists()).map(|p| p.to_string_lossy().to_string());
        let keys = look_keys(&m.id, &m.looks);
        for (key, look) in keys {
            let mut name = m.name.clone();
            if let Some(l) = &look {
                name.id = format!("{} · {}", name.id, l);
                name.en = format!("{} · {}", name.en, l);
            }
            v.push(StyleInfo {
                key,
                id: m.id.clone(),
                look,
                name,
                description: m.description.clone(),
                version: m.version.clone(),
                mode: m.mode.clone(),
                langs: m.langs.clone(),
                formats: m.formats.clone(),
                preview: preview.clone(),
                dir: dir.to_string_lossy().to_string(),
                source: "calakon".into(),
            });
        }
    }
    v
}

fn skill_folder(id: &str) -> Option<PathBuf> {
    read_manifests().into_iter().find(|(m, _)| m.id == id).map(|(_, d)| d)
}

/// True when the installed style (key = `id` or `id:look`) is an engine-mode look. Unknown styles count as engine,
/// so an episode made on another machine still opens; building it says what is missing.
pub fn is_engine(key: &str) -> bool {
    let (id, _) = split_key(key);
    read_manifests().into_iter().find(|(m, _)| m.id == id).map(|(m, _)| m.mode == "engine").unwrap_or(true)
}

/// The name of the agent skill that builds a non-engine look.
pub fn skill_name(key: &str) -> String {
    format!("calakon-{}", split_key(key).0)
}

// ---------- the command ----------

/// How to start `calakon`: a program plus the arguments that come before the command.
#[derive(Debug, Clone)]
pub struct Cli {
    pub program: String,
    pub pre: Vec<String>,
}

fn from_path(p: &str) -> Cli {
    if p.ends_with(".mjs") || p.ends_with(".js") {
        Cli { program: "node".into(), pre: vec![p.to_string()] }
    } else {
        Cli { program: p.to_string(), pre: vec![] }
    }
}

/// The `calakon` command: the CAStudio setting, `CALAKON_CLI`, the `calakon-inti` skill folder, else `calakon` on PATH.
pub fn cli() -> Option<Cli> {
    if let Some(s) = setting("shorts_calakon") {
        return Some(from_path(&s));
    }
    if let Ok(s) = std::env::var("CALAKON_CLI")
        && !s.trim().is_empty()
    {
        return Some(from_path(s.trim()));
    }
    for root in skill_roots() {
        let main = root.join("calakon-inti/cli/main.mjs");
        if main.exists() {
            return Some(from_path(&main.to_string_lossy()));
        }
    }
    Command::new("calakon").arg("--version").output().ok().filter(|o| o.status.success()).map(|_| Cli { program: "calakon".into(), pre: vec![] })
}

fn need_cli() -> Result<Cli, StudioError> {
    cli().ok_or_else(|| StudioError::Media("the calakon command is not installed (run CALakon's installer, or set it in Shorts settings)".into()))
}

/// Run `calakon -C <project> <cmd...>`; output goes to the episode log. English messages, the styles CAStudio found.
fn run(dir: &Path, project: &Path, cmd: &[&str], envs: &[(String, String)]) -> Result<String, StudioError> {
    let c = need_cli()?;
    let mut a = c.pre.clone();
    a.extend(args(&["-C", &project.to_string_lossy()]));
    a.extend(cmd.iter().map(|s| s.to_string()));
    let mut e: Vec<(String, String)> = vec![("CALAKON_LANG".into(), "en".into())];
    if let Ok(joined) = std::env::join_paths(skill_roots()) {
        e.push(("CALAKON_STYLES_PATH".into(), joined.to_string_lossy().to_string()));
    }
    e.extend(envs.iter().cloned());
    kit::run(dir, dir, &c.program, &a, &e)
}

/// What this machine can do for CALakon looks, for `kit::doctor`.
pub fn doctor() -> Vec<(String, bool, String)> {
    let c = cli();
    let n = styles().iter().filter(|s| s.mode == "engine").count();
    vec![
        ("calakon command".into(), c.is_some(), c.map(|c| format!("{} {}", c.program, c.pre.join(" "))).unwrap_or_else(|| "not found (install CALakon: github.com/cecepazhar/calakon)".into())),
        ("calakon styles".into(), n > 0, if n > 0 { format!("{n} engine looks found") } else { "none found (no calakon-* skill with a calakon.json)".into() }),
        ("calakon kit (python, node, browsers)".into(), kit_python().is_some() && kit_node_modules().is_some(), kit_dir().display().to_string()),
    ]
}

// ---------- one episode ----------

fn reel_dir(dir: &Path) -> PathBuf {
    dir.join("reel")
}

fn style_key(ep: &Episode) -> Result<String, StudioError> {
    match &ep.style {
        Style::Calakon(k) => Ok(k.clone()),
        _ => Err(StudioError::Validation("this episode is not a CALakon look".into())),
    }
}

fn voiced(ep: &Episode) -> Vec<&super::Beat> {
    ep.beats.iter().filter(|b| !b.vo.trim().is_empty()).collect()
}

/// Create the CALakon project in `<episode>/reel/` once and write script.json from the voiced beats.
/// The script approval in CAStudio is the user's; it is mirrored into `calakon approve script`.
fn prepare(ep: &Episode, dir: &Path) -> Result<PathBuf, StudioError> {
    let key = style_key(ep)?;
    let (id, look) = split_key(&key);
    let reel = reel_dir(dir);
    if !reel.join(".calakon").exists() {
        let mut a = vec!["new", "reel", "--style", id, "--lang", ep.lang.as_str(), "--format", "9:16"];
        if let Some(l) = look {
            a.extend(["--look", l]);
        }
        run(dir, dir, &a, &[])?;
    }
    let lines: Vec<String> = voiced(ep).iter().map(|b| b.vo.trim().to_string()).collect();
    if lines.is_empty() {
        return Err(StudioError::Validation("no voice lines in the beats".into()));
    }
    let script = json!({ "calakon": 1, "lang": ep.lang, "title": ep.title, "lines": lines });
    std::fs::write(reel.join("script.json"), serde_json::to_string_pretty(&script)?)?;
    write_brand(ep, &reel)?;
    // the brand end card is CAStudio's (post::finish): no outro and no watermark from CALakon
    run(dir, &reel, &["approve", "script"], &[])?;
    Ok(reel)
}

/// CALakon's brand kit from CAStudio's: colours and caption look. CAStudio adds the end card itself.
fn write_brand(ep: &Episode, reel: &Path) -> Result<(), StudioError> {
    let b = get_brand(ep.project_id.as_deref())?;
    let hex = |s: &str, d: &str| if s.len() == 7 && s.starts_with('#') { s.to_string() } else { d.to_string() };
    let brand = json!({
        "calakon": 1,
        "handle": "",
        "colors": { "primary": hex(&b.color_primary, "#8b5cf6"), "accent": "#ffd23f", "text": "#ffffff", "outline": hex(&b.color_ink, "#1a1420") },
        "font": { "family": if b.caption_font.is_empty() { "Poppins" } else { b.caption_font.as_str() }, "weight": 800, "file": null },
        "captions": { "style": "pop", "case": "lower", "maxWords": 2, "highlight": "keywords" },
        "watermark": { "show": false },
        "intro": { "template": "none", "seconds": 0 },
        "outro": { "template": "none", "seconds": 0 },
        "credit": false
    });
    std::fs::write(reel.join("calakon.brand.json"), serde_json::to_string_pretty(&brand)?)?;
    Ok(())
}

fn read_text(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

/// The style's guide (SKILL.md without its front matter) and its example scene, for the AI.
fn guide(id: &str) -> (String, String) {
    let Some(folder) = skill_folder(id) else { return (String::new(), String::new()) };
    let md = read_text(&folder.join("SKILL.md"));
    let body = match md.strip_prefix("---") {
        Some(rest) => rest.split_once("\n---").map(|(_, b)| b.to_string()).unwrap_or(md.clone()),
        None => md,
    };
    let example = std::fs::read_dir(folder.join("examples"))
        .ok()
        .and_then(|rd| rd.flatten().map(|e| e.path().join("scene.json")).find(|p| p.exists()))
        .map(|p| read_text(&p))
        .unwrap_or_default();
    (body, example)
}

fn core_guide() -> String {
    for root in skill_roots() {
        let p = root.join("calakon-inti/SKILL.md");
        if p.exists() {
            return read_text(&p);
        }
    }
    String::new()
}

fn scene_prompt(ep: &Episode, key: &str, vocab: &str, feedback: Option<&str>) -> String {
    let (id, look) = split_key(key);
    let (style_md, example) = guide(id);
    let beats = voiced(ep)
        .iter()
        .enumerate()
        .map(|(i, b)| format!("line {i}: \"{}\"  — picture: {}", b.vo.trim(), b.visual))
        .collect::<Vec<_>>()
        .join("\n");
    let mut p = format!(
        "Write scene.json for a CALakon reel (style \"{id}\"{look}, script language \"{lang}\").\n\n\
         The script.json lines and what each should show:\n{beats}\n\n\
         Rules: 8-12 shots (a shot's \"start\" is a line index, or \"line:word\" to split a long line); the first shot opens in action \
         (camera \"punch\" or a strong pose); every shot changes at a spoken word (a cue, a prop with \"on\", or a text with \"on\"); \
         at most 3 actors and 6 props per shot; words in \"on\", \"grow\" and \"start\" must be spoken in that shot (lowercase, as spoken); \
         text.value is 1-3 words that add information; never invent a name that is not in the vocabulary.\n\n\
         STYLE GUIDE:\n{style_md}\n\nCORE GUIDE:\n{core}\n\nACCEPTED NAMES (calakon vocab):\n{vocab}\n\n\
         A WORKING EXAMPLE scene.json (copy its structure):\n{example}\n\n\
         Reply with the scene.json object only.",
        look = look.map(|l| format!(", look \"{l}\"")).unwrap_or_default(),
        lang = ep.lang,
        core = core_guide(),
    );
    if let Some(f) = feedback {
        p.push_str(&format!("\n\nYour previous scene.json failed `calakon check`. Fix every FAIL:\n{f}"));
    }
    p
}

#[derive(Debug, Serialize)]
pub struct SceneResult {
    pub ok: bool,
    pub attempts: u32,
    pub check: String,
    pub contact_sheet: Option<String>,
}

fn tail(s: &str) -> String {
    let v: Vec<&str> = s.lines().collect();
    v[v.len().saturating_sub(25)..].join("\n")
}

/// Keep CAStudio's paths (`reel/qa/contact.jpg`) pointing at CALakon's contact sheet.
fn contact(reel: &Path) -> Option<String> {
    let src = reel.join("qa/contact-9x16.jpg");
    let dst = reel.join("qa/contact.jpg");
    if src.exists() {
        let _ = std::fs::copy(&src, &dst);
    }
    dst.exists().then(|| dst.to_string_lossy().to_string())
}

fn write_scene(reel: &Path, key: &str, mut scene: Value) -> Result<(), StudioError> {
    let (id, look) = split_key(key);
    scene["calakon"] = json!(1);
    scene["style"] = json!(id);
    if let Some(l) = look {
        scene["look"] = json!(l);
    }
    if let Some(o) = scene.as_object_mut() {
        o.remove("lang");
    }
    std::fs::write(reel.join("scene.json"), serde_json::to_string_pretty(&scene)?)?;
    Ok(())
}

/// `calakon check` on the scene: (passed, text to show or to feed back to the AI).
fn check(dir: &Path, reel: &Path) -> (bool, String) {
    match run(dir, reel, &["check", "--format", "9:16"], &[]) {
        Ok(out) => (true, out),
        Err(e) => {
            let report = read_text(&reel.join("qa/report.json"));
            (false, if report.trim().is_empty() { e.to_string() } else { report })
        }
    }
}

/// Let CAStudio's AI write scene.json and fix it until `calakon check` passes (3 tries).
pub fn generate_scene(id: &str) -> Result<SceneResult, StudioError> {
    let ep = load(id)?;
    if !ep.approvals.script {
        return Err(StudioError::Validation("approve the script first".into()));
    }
    let key = style_key(&ep)?;
    let dir = episode_dir(id)?;
    let reel = prepare(&ep, &dir)?;
    let vocab = run(&dir, &reel, &["vocab", "--style", split_key(&key).0], &[]).unwrap_or_default();
    let mut feedback: Option<String> = None;
    for attempt in 1..=3 {
        log(&dir, &format!("scene: AI draft {attempt}"));
        let res = generate_completion(GenerateAiRequest {
            project_id: ep.project_id.clone(),
            document_id: None,
            system_instruction: Some("You write scene.json files for the CALakon animation engine. Answer with strict JSON only.".into()),
            user_prompt: scene_prompt(&ep, &key, &vocab, feedback.as_deref()),
            temperature: Some(0.5),
        })?;
        write_scene(&reel, &key, extract_json(&res.text)?)?;
        let (ok, out) = check(&dir, &reel);
        if ok {
            return Ok(SceneResult { ok, attempts: attempt, check: tail(&out), contact_sheet: contact(&reel) });
        }
        feedback = Some(out.chars().take(4000).collect());
    }
    Ok(SceneResult { ok: false, attempts: 3, check: feedback.unwrap_or_default(), contact_sheet: contact(&reel) })
}

/// Save a scene.json written elsewhere (an agent) and check it.
pub fn save_scene(id: &str, scene: Value) -> Result<SceneResult, StudioError> {
    let ep = load(id)?;
    let key = style_key(&ep)?;
    let dir = episode_dir(id)?;
    let reel = prepare(&ep, &dir)?;
    write_scene(&reel, &key, scene)?;
    let (ok, out) = check(&dir, &reel);
    Ok(SceneResult { ok, attempts: 1, check: tail(&out), contact_sheet: contact(&reel) })
}

/// `calakon voice` with the episode's voice settings. CALakon times the picture by the words it hears.
pub fn voice(id: &str) -> Result<VoiceReport, StudioError> {
    let ep = load(id)?;
    if !ep.approvals.script {
        return Err(StudioError::Validation("approve the script first (approval: script)".into()));
    }
    let dir = episode_dir(id)?;
    let reel = prepare(&ep, &dir)?;
    let v = &ep.voice;
    let mut cmd: Vec<String> = vec!["voice".into()];
    let mut envs: Vec<(String, String)> = vec![];
    match v.provider.as_str() {
        "edge" | "kokoro" => {
            cmd.extend(args(&["--provider", &v.provider]));
            if !v.voice.trim().is_empty() {
                cmd.extend(args(&["--voice", v.voice.trim()]));
            }
            if v.provider == "edge" && (v.speed - 1.0).abs() > 0.01 {
                cmd.extend(args(&["--rate", &format!("{:+}%", ((v.speed - 1.0) * 100.0).round() as i32)]));
            } else if v.provider == "kokoro" && (v.speed - 1.0).abs() > 0.01 {
                cmd.extend(args(&["--speed", &format!("{:.2}", v.speed)]));
            }
        }
        "elevenlabs" => {
            cmd.extend(args(&["--provider", "elevenlabs"]));
            if v.voice.trim().is_empty() {
                return Err(StudioError::Validation("set the ElevenLabs voice id".into()));
            }
            cmd.extend(args(&["--voice", v.voice.trim()]));
            if !v.model.trim().is_empty() {
                cmd.extend(args(&["--model", v.model.trim()]));
            }
            // the key goes in the environment only, never on the command line or in the log
            envs.push(("ELEVENLABS_API_KEY".into(), super::elevenlabs_key()?));
        }
        "file" => {
            let full = dir.join("vo/full.wav");
            if !full.exists() {
                return Err(StudioError::Validation("put your recording in vo/full.wav (the whole voice-over)".into()));
            }
            cmd.extend(args(&["--provider", "recording"]));
            cmd.push(full.to_string_lossy().to_string());
        }
        p => return Err(StudioError::Validation(format!("a CALakon reel is timed by its voice; pick a voice provider (got '{p}')"))),
    }
    let refs: Vec<&str> = cmd.iter().map(|s| s.as_str()).collect();
    log(&dir, &format!("voice: {} via calakon ({})", v.voice, v.provider));
    run(&dir, &reel, &refs, &envs)?;
    // one entry per voiced beat: how long CALakon's voice takes for its line
    let words: Value = serde_json::from_str(&read_text(&reel.join("vo/words.json"))).unwrap_or(Value::Null);
    let all = words.get("words").and_then(|w| w.as_array()).cloned().unwrap_or_default();
    let mut lines = vec![];
    for (i, b) in voiced(&ep).iter().enumerate() {
        let of_line: Vec<&Value> = all.iter().filter(|w| w.get("line").and_then(|l| l.as_u64()) == Some(i as u64)).collect();
        let first = of_line.first().and_then(|w| w.get("s")).and_then(|s| s.as_f64()).unwrap_or(0.0);
        let last = of_line.last().and_then(|w| w.get("e")).and_then(|s| s.as_f64()).unwrap_or(0.0);
        let secs = (last - first).max(0.0) as f32;
        let window = (b.end - b.start - 0.1).max(0.5);
        lines.push(LineFit { beat: b.id.clone(), seconds: secs, window, tempo: 1.0, fits: true });
    }
    Ok(VoiceReport { provider: format!("calakon:{}", v.provider), lines, characters_sent: 0, all_fit: true })
}

/// Voice + render with `calakon`; the result lands in render/film.mp4 for `post::finish`.
pub fn build(id: &str) -> Result<String, StudioError> {
    let ep = load(id)?;
    if !ep.approvals.script {
        return Err(StudioError::Validation("approve the script first".into()));
    }
    let dir = episode_dir(id)?;
    let reel = prepare(&ep, &dir)?;
    if !reel.join("scene.json").exists() {
        return Err(StudioError::Validation("no scene.json yet: generate the scene first".into()));
    }
    if ep.voice.provider == "none" {
        return Err(StudioError::Validation("a CALakon reel is timed by its voice; pick a voice provider".into()));
    }
    if !reel.join("vo/words.json").exists() || script_changed(&reel) {
        voice(id)?;
    }
    let (ok, out) = check(&dir, &reel);
    if !ok {
        return Err(StudioError::Validation(format!("calakon check failed:\n{}", tail(&out))));
    }
    let out = run(&dir, &reel, &["build", "--format", "9:16"], &[])?;
    let built = reel.join("out/reel-9x16.mp4");
    if !built.exists() {
        return Err(StudioError::Media("calakon finished without out/reel-9x16.mp4".into()));
    }
    std::fs::create_dir_all(dir.join("render"))?;
    std::fs::copy(&built, dir.join("render/film.mp4"))?;
    let _ = contact(&reel);
    Ok(tail(&out))
}

/// True when the voice in `vo/` was made for another script (calakon records the script hash in vo/source.json).
fn script_changed(reel: &Path) -> bool {
    let src: Value = serde_json::from_str(&read_text(&reel.join("vo/source.json"))).unwrap_or(Value::Null);
    let state: Value = serde_json::from_str(&read_text(&reel.join(".calakon/state.json"))).unwrap_or(Value::Null);
    match (src.get("scriptHash").and_then(|v| v.as_str()), state.get("approvedHash").and_then(|v| v.as_str())) {
        (Some(a), Some(b)) => a != b,
        _ => false,
    }
}

/// Stills of the scene at the given seconds (before the voice exists the timing is estimated).
pub fn stills(id: &str, at: &[f32]) -> Result<Vec<String>, StudioError> {
    let ep = load(id)?;
    let dir = episode_dir(id)?;
    let reel = prepare(&ep, &dir)?;
    let list = at.iter().map(|t| format!("{t}")).collect::<Vec<_>>().join(",");
    run(&dir, &reel, &["stills", &list, "--format", "9:16"], &[])?;
    let mut v: Vec<String> = std::fs::read_dir(reel.join("stills"))?.flatten().map(|e| e.path().to_string_lossy().to_string()).collect();
    v.sort();
    Ok(v)
}

#[cfg(test)]
mod tests {

    #[test]
    fn look_keys_keep_the_default_look() {
        let k = |v: &[&str]| look_keys("pensil", &v.iter().map(|s| s.to_string()).collect::<Vec<_>>()).into_iter().map(|(k, _)| k).collect::<Vec<_>>();
        assert_eq!(k(&["default", "colored"]), vec!["pensil", "pensil:colored"]);
        assert_eq!(k(&["default"]), vec!["pensil"]);
        assert_eq!(k(&[]), vec!["pensil"]);
        assert_eq!(k(&["naive", "storybook"]), vec!["pensil:naive", "pensil:storybook"]);
    }

    use super::*;

    #[test]
    fn splits_style_keys() {
        assert_eq!(split_key("garis"), ("garis", None));
        assert_eq!(split_key("krayon:storybook"), ("krayon", Some("storybook")));
        assert_eq!(split_key("krayon:"), ("krayon:", None));
    }

    #[test]
    fn styles_round_trip_and_old_episodes_still_open() {
        for (text, style) in [("\"stickman\"", Style::Stickman), ("\"papercraft\"", Style::Papercraft), ("\"krayon:storybook\"", Style::Calakon("krayon:storybook".into()))] {
            let parsed: Style = serde_json::from_str(text).unwrap();
            assert_eq!(parsed, style);
            assert_eq!(serde_json::to_string(&style).unwrap(), text);
        }
        assert!(serde_json::from_str::<Style>("\"\"").is_err());
        assert_eq!(Style::Calakon("garis".into()).skill_name(), "calakon-garis");
        assert_eq!(Style::Isometric.skill_name(), "isometric");
    }

    /// Needs CALAKON_STYLES_PATH to point at the CALakon repo's skills folder (the test is skipped otherwise).
    #[test]
    fn scans_manifests() {
        if std::env::var_os("CALAKON_STYLES_PATH").is_none() {
            eprintln!("skipped: CALAKON_STYLES_PATH not set");
            return;
        }
        let v = styles();
        let keys: Vec<&str> = v.iter().map(|s| s.key.as_str()).collect();
        for k in ["garis", "isometrik", "kertas", "krayon:naive", "krayon:storybook", "neon", "piksel"] {
            assert!(keys.contains(&k), "missing {k} in {keys:?}");
        }
        assert!(!keys.contains(&"krayon"), "a style with two looks is listed per look");
        assert!(v.iter().all(|s| s.mode == "engine" && s.preview.is_some()));
        assert!(is_engine("neon") && is_engine("krayon:naive"));
        let all = catalog();
        assert_eq!(all.iter().filter(|s| s.source == "builtin").count(), 4);
        assert!(cli().is_some(), "the calakon command is found next to the styles");
    }

    /// End to end with a throwaway episode: beats -> approve -> scene -> voice (online) -> build -> finish.
    /// Run: CALAKON_STYLES_PATH=<repo>/skills CALAKON_E2E_EXAMPLE=<repo>/skills/calakon-piksel/examples/retro cargo test -p castudio-core e2e -- --ignored --nocapture
    #[test]
    #[ignore = "runs calakon end to end: online voice, several minutes"]
    fn e2e_engine_episode() {
        let Ok(example) = std::env::var("CALAKON_E2E_EXAMPLE") else { panic!("set CALAKON_E2E_EXAMPLE to an examples/<name> folder") };
        let example = PathBuf::from(example);
        let script: Value = serde_json::from_str(&std::fs::read_to_string(example.join("script.json")).unwrap()).unwrap();
        let scene: Value = serde_json::from_str(&std::fs::read_to_string(example.join("scene.json")).unwrap()).unwrap();
        let style = scene["style"].as_str().unwrap().to_string();
        let lines: Vec<String> = script["lines"].as_array().unwrap().iter().map(|l| l.as_str().map(String::from).unwrap_or_else(|| l["text"].as_str().unwrap().to_string())).collect();
        let ep = crate::shorts::create(crate::shorts::CreateEpisodeInput { title: "calakon e2e test".into(), topic: String::new(), style: Style::Calakon(style), lang: Some("id".into()), project_id: None, duration: Some(lines.len() as f32 * 5.0) }).unwrap();
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                if let Ok(d) = episode_dir(&self.0) {
                    let _ = std::fs::remove_dir_all(d);
                }
            }
        }
        let _guard = Cleanup(ep.id.clone());
        let id = ep.id.clone();
        let beats: Vec<Value> = lines.iter().enumerate().map(|(i, l)| json!({ "id": format!("b{i}"), "start": i as f32 * 5.0, "end": (i as f32 + 1.0) * 5.0, "caption": "", "vo": l, "visual": "" })).collect();
        crate::shorts::update(&id, json!({ "beats": beats })).unwrap();
        // the brand kit of this machine may be empty: the end card is CAStudio's own step, tested elsewhere
        crate::shorts::update(&id, json!({ "end_card": { "enabled": false, "at": 0.0, "append": 0.0 } })).unwrap();
        crate::shorts::approve(&id, "script", true).unwrap();
        let r = save_scene(&id, scene).unwrap();
        assert!(r.ok, "scene check failed: {}", r.check);
        assert!(r.contact_sheet.is_some());
        let v = voice(&id).unwrap();
        assert_eq!(v.lines.len(), lines.len());
        eprintln!("voice: {} lines via {}", v.lines.len(), v.provider);
        build(&id).unwrap();
        let film = episode_dir(&id).unwrap().join("render/film.mp4");
        assert!(film.exists(), "render/film.mp4 missing");
        let qa = crate::shorts::post::finish(&id).unwrap();
        eprintln!("finish: ok={} {:.2} s {:?} LUFS", qa.ok, qa.duration, qa.loudness_lufs);
        assert!(qa.ok, "QA failed: {:?}", qa.checks.iter().filter(|c| !c.ok).map(|c| format!("{} {}", c.name, c.detail)).collect::<Vec<_>>());
        assert!(crate::shorts::output_path(&id).unwrap().exists());
    }
}
