//! Shorts Studio: vertical 9:16 promo/explainer shorts in three looks (papercraft, pixelcore, stickman).
//!
//! An episode is a folder (`<data>/shorts/<id>/`) holding `episode.json` and everything made for it:
//! `vo/` (voice lines), `render/film.mp4` (the picture, made by an agent or the stick-figure engine),
//! `out/<id>.mp4` (the finished short), `qa/` (report + contact sheet) and `log.txt`.
//! Every operation lives here and is reached three ways: Tauri commands (the UI), the MCP server
//! (`castudio-mcp`, for Claude Code / Hermes) and the local HTTP API (`/api/v1/shorts/...`); see `api.rs`.

pub mod agent;
pub mod api;
pub mod calakon;
pub mod chat;
pub mod jobs;
pub mod kit;
pub mod mcp;
pub mod post;
pub mod publish;
pub mod script;
pub mod source;
pub mod stickman;
pub mod voice;

use crate::error::StudioError;
use crate::prefs::{get_setting, save_setting};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const W: u32 = 1080;
pub const H: u32 = 1920;
pub const FPS: u32 = 30;

/// A look. The four built-in looks keep their old names (episodes made before CALakon still open); every other name is a
/// CALakon style found by scanning `calakon.json` manifests (see `calakon.rs`): `id` or `id:look`, e.g. `garis`, `krayon:storybook`.
#[derive(Debug, Clone, PartialEq)]
pub enum Style {
    Papercraft,
    Pixelcore,
    Stickman,
    Isometric,
    Calakon(String),
}

impl Serialize for Style {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.name())
    }
}

impl<'de> Deserialize<'de> for Style {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Style::parse(&s).map_err(serde::de::Error::custom)
    }
}

impl Style {
    pub fn parse(s: &str) -> Result<Style, String> {
        match s.trim() {
            "papercraft" => Ok(Style::Papercraft),
            "pixelcore" => Ok(Style::Pixelcore),
            "stickman" => Ok(Style::Stickman),
            "isometric" => Ok(Style::Isometric),
            "" => Err("the style is empty".into()),
            k => Ok(Style::Calakon(k.to_string())),
        }
    }
    /// Engine looks are drawn from data by an engine (the stick-figure engine or `calakon`); the others are built by an agent.
    pub fn is_engine(&self) -> bool {
        match self {
            Style::Stickman | Style::Isometric => true,
            Style::Papercraft | Style::Pixelcore => false,
            Style::Calakon(k) => calakon::is_engine(k),
        }
    }
    pub fn is_calakon(&self) -> bool {
        matches!(self, Style::Calakon(_))
    }
    /// What the episode stores and the UI lists.
    pub fn name(&self) -> String {
        match self {
            Style::Papercraft => "papercraft".into(),
            Style::Pixelcore => "pixelcore".into(),
            Style::Stickman => "stickman".into(),
            Style::Isometric => "isometric".into(),
            Style::Calakon(k) => k.clone(),
        }
    }
    /// The agent skill that builds the picture of a non-engine look.
    pub fn skill_name(&self) -> String {
        match self {
            Style::Calakon(k) => calakon::skill_name(k),
            s => s.name(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Beat {
    pub id: String,
    /// seconds from the start of the short
    pub start: f32,
    pub end: f32,
    /// on-screen caption (short; may be empty)
    #[serde(default)]
    pub caption: String,
    /// what the voice says (empty = silent beat)
    #[serde(default)]
    pub vo: String,
    /// what the picture shows (brief for the scene builder)
    #[serde(default)]
    pub visual: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceConfig {
    /// elevenlabs | edge | kokoro | file | none
    pub provider: String,
    /// ElevenLabs voice id, Edge voice name (id-ID-ArdiNeural), Kokoro voice (am_michael)
    pub voice: String,
    pub model: String,
    /// model for the parts read in English (brand names, domains); Flash takes a language_code
    pub en_model: String,
    pub speed: f32,
    pub stability: f32,
    pub similarity: f32,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            provider: "edge".into(),
            voice: "id-ID-ArdiNeural".into(),
            model: "eleven_multilingual_v2".into(),
            en_model: "eleven_flash_v2_5".into(),
            speed: 1.0,
            stability: 0.5,
            similarity: 0.8,
        }
    }
}

/// A looping sound under the picture (rain, cafe, music), faded in and out.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Bed {
    pub file: String,
    pub from: f32,
    pub to: f32,
    pub gain: f32,
    pub fade: f32,
}

impl Default for Bed {
    fn default() -> Self {
        Self { file: String::new(), from: 0.0, to: 999.0, gain: 0.4, fade: 1.5 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EndCard {
    pub enabled: bool,
    /// when it appears (seconds); ignored when `append` > 0
    pub at: f32,
    /// seconds of held last frame added after the picture, with the card on it (stick-figure reels)
    pub append: f32,
}

impl Default for EndCard {
    fn default() -> Self {
        Self { enabled: true, at: 30.5, append: 0.0 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Approvals {
    pub script: bool,
    pub stills: bool,
    #[serde(rename = "final")]
    pub final_: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Job {
    pub kind: String,
    /// running | done | failed
    pub state: String,
    pub started_at: i64,
    pub finished_at: i64,
    pub message: String,
    /// process that started it (jobs from before the queue only have this)
    pub pid: u32,
    /// the job's id in CAStudio's queue (`crate::queue`)
    pub queue_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Episode {
    pub id: String,
    pub title: String,
    pub project_id: Option<String>,
    pub style: Style,
    /// id | en
    pub lang: String,
    pub topic: String,
    /// target length in seconds
    pub duration: f32,
    pub beats: Vec<Beat>,
    pub voice: VoiceConfig,
    pub beds: Vec<Bed>,
    pub end_card: EndCard,
    /// burn the beat captions in (stick-figure reels draw their own word captions)
    pub burn_captions: bool,
    pub approvals: Approvals,
    pub job: Job,
    /// CAStudio documents (e-book chapters) the script is written from
    pub sources: Vec<SourceRef>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A CAStudio document an episode is made from.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceRef {
    pub document_id: String,
    pub title: String,
}

impl Default for Episode {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            project_id: None,
            style: Style::Papercraft,
            lang: "id".into(),
            topic: String::new(),
            duration: 39.0,
            beats: vec![],
            voice: VoiceConfig::default(),
            beds: vec![],
            end_card: EndCard::default(),
            burn_captions: true,
            approvals: Approvals::default(),
            job: Job::default(),
            sources: vec![],
            created_at: 0,
            updated_at: 0,
        }
    }
}

/// What the end card and the voice say about the product. One per project (falls back to the global kit).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BrandKit {
    pub name: String,
    pub tagline: String,
    pub badge: String,
    pub platforms: String,
    pub cta: String,
    pub domain: String,
    /// how the voice says the domain ("cacalm dot fathforce dot com")
    pub domain_spoken: String,
    pub secondary_url: String,
    pub studio: String,
    /// absolute path to an svg/png logo
    pub logo_path: String,
    pub color_primary: String,
    pub color_ink: String,
    pub color_card: String,
    pub caption_font: String,
    /// words the voice reads in English inside Indonesian lines (product name, spoken domain)
    pub en_terms: Vec<String>,
    /// folder of loopable sounds offered as beds
    pub sound_dir: String,
    pub voice: VoiceConfig,
}

impl Default for BrandKit {
    fn default() -> Self {
        Self {
            name: String::new(),
            tagline: String::new(),
            badge: "Gratis".into(),
            platforms: String::new(),
            cta: "Download di".into(),
            domain: String::new(),
            domain_spoken: String::new(),
            secondary_url: String::new(),
            studio: String::new(),
            logo_path: String::new(),
            color_primary: "#1f8f84".into(),
            color_ink: "#1d2433".into(),
            color_card: "#f6eedf".into(),
            caption_font: "Poppins".into(),
            en_terms: vec![],
            sound_dir: String::new(),
            voice: VoiceConfig::default(),
        }
    }
}

fn now() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn shorts_root() -> PathBuf {
    let dir = get_setting("shorts_dir")
        .ok()
        .flatten()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::paths::data_dir().join("shorts"));
    std::fs::create_dir_all(&dir).ok();
    dir
}

fn valid_id(id: &str) -> Result<(), StudioError> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(StudioError::Validation(format!("invalid episode id '{id}'")));
    }
    Ok(())
}

pub fn episode_dir(id: &str) -> Result<PathBuf, StudioError> {
    valid_id(id)?;
    Ok(shorts_root().join(id))
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').chars().take(40).collect::<String>();
    if out.is_empty() { "short".into() } else { out }
}

pub fn load(id: &str) -> Result<Episode, StudioError> {
    let p = episode_dir(id)?.join("episode.json");
    let s = std::fs::read_to_string(&p).map_err(|_| StudioError::NotFound(format!("episode {id}")))?;
    Ok(serde_json::from_str(&s)?)
}

pub fn save(ep: &mut Episode) -> Result<(), StudioError> {
    let dir = episode_dir(&ep.id)?;
    std::fs::create_dir_all(&dir)?;
    ep.updated_at = now();
    let tmp = dir.join("episode.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(ep)?)?;
    std::fs::rename(&tmp, dir.join("episode.json"))?;
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct CreateEpisodeInput {
    pub title: String,
    #[serde(default)]
    pub topic: String,
    pub style: Style,
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub duration: Option<f32>,
}

pub fn create(input: CreateEpisodeInput) -> Result<Episode, StudioError> {
    if input.title.trim().is_empty() {
        return Err(StudioError::Validation("title is empty".into()));
    }
    // The user's own date, not UTC: an episode made at 05:00 in Jakarta belongs to that day.
    let base = format!("{}-{}", chrono::Local::now().format("%Y%m%d"), slugify(&input.title));
    let mut id = base.clone();
    let mut n = 2;
    while shorts_root().join(&id).exists() {
        id = format!("{base}-{n}");
        n += 1;
    }
    if let Style::Calakon(k) = &input.style
        && !calakon::styles().iter().any(|s| &s.key == k)
    {
        let known: Vec<String> = calakon::styles().into_iter().map(|s| s.key).collect();
        return Err(StudioError::Validation(format!("unknown style '{k}' (installed CALakon styles: {})", if known.is_empty() { "none".into() } else { known.join(", ") })));
    }
    let brand = get_brand(input.project_id.as_deref())?;
    let engine = input.style.is_engine();
    let mut ep = Episode {
        id,
        title: input.title.trim().into(),
        project_id: input.project_id,
        style: input.style,
        lang: input.lang.unwrap_or_else(|| "id".into()),
        topic: input.topic,
        duration: input.duration.unwrap_or(39.0).clamp(10.0, 90.0),
        voice: brand.voice.clone(),
        burn_captions: !engine,
        end_card: EndCard { enabled: true, at: 0.0, append: if engine { 4.0 } else { 0.0 } },
        created_at: now(),
        ..Default::default()
    };
    ep.end_card.at = (ep.duration - 8.5).max(0.0);
    let dir = episode_dir(&ep.id)?;
    for sub in ["vo", "render", "out", "qa"] {
        std::fs::create_dir_all(dir.join(sub))?;
    }
    save(&mut ep)?;
    Ok(ep)
}

#[derive(Debug, Clone, Serialize)]
pub struct EpisodeSummary {
    pub id: String,
    pub title: String,
    pub style: Style,
    pub project_id: Option<String>,
    pub stage: String,
    pub job_state: String,
    pub updated_at: i64,
    pub output: Option<String>,
}

/// Where an episode stands, from the files it has.
pub fn stage(ep: &Episode) -> String {
    let dir = match episode_dir(&ep.id) {
        Ok(d) => d,
        Err(_) => return "unknown".into(),
    };
    if ep.approvals.final_ {
        "approved"
    } else if output_path(&ep.id).map(|p| p.exists()).unwrap_or(false) {
        "review"
    } else if dir.join("render/film.mp4").exists() {
        "picture-ready"
    } else if ep.approvals.script {
        "building"
    } else if !ep.beats.is_empty() {
        "script-review"
    } else {
        "brief"
    }
    .into()
}

pub fn output_path(id: &str) -> Result<PathBuf, StudioError> {
    Ok(episode_dir(id)?.join("out").join(format!("{id}.mp4")))
}

pub fn list(project_id: Option<&str>) -> Result<Vec<EpisodeSummary>, StudioError> {
    let mut out = vec![];
    for e in std::fs::read_dir(shorts_root())?.flatten() {
        let Some(id) = e.file_name().to_str().map(String::from) else { continue };
        let Ok(mut ep) = load(&id) else { continue };
        if ep.job.state == "running"
            && let Ok(j) = jobs::current(&id)
        {
            ep.job = j;
        }
        if let Some(pid) = project_id {
            if ep.project_id.as_deref() != Some(pid) {
                continue;
            }
        }
        let outp = output_path(&id).ok().filter(|p| p.exists()).map(|p| p.to_string_lossy().to_string());
        out.push(EpisodeSummary {
            stage: stage(&ep),
            id: ep.id,
            title: ep.title,
            style: ep.style,
            project_id: ep.project_id,
            job_state: ep.job.state,
            updated_at: ep.updated_at,
            output: outp,
        });
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(out)
}

/// Shallow-merge a JSON patch into the episode (id, created_at and job are kept).
/// Changing the beats withdraws the script approval, so a changed script is looked at again.
pub fn update(id: &str, patch: serde_json::Value) -> Result<Episode, StudioError> {
    let ep = load(id)?;
    if ep.job.state == "running" {
        return Err(StudioError::Validation(format!("episode {id} has a {} job running", ep.job.kind)));
    }
    let mut v = serde_json::to_value(&ep)?;
    let serde_json::Value::Object(p) = patch else {
        return Err(StudioError::Validation("patch must be a JSON object".into()));
    };
    let beats_changed = p.contains_key("beats") && p.get("beats") != v.get("beats");
    for (k, val) in p {
        if matches!(k.as_str(), "id" | "created_at" | "updated_at" | "job") {
            continue;
        }
        v[k] = val;
    }
    let mut new: Episode = serde_json::from_value(v)?;
    if beats_changed && !new.beats.is_empty() {
        validate_beats(&new)?;
        new.approvals = Approvals::default();
    }
    save(&mut new)?;
    Ok(new)
}

pub fn validate_beats(ep: &Episode) -> Result<(), StudioError> {
    let mut last = 0.0f32;
    for (i, b) in ep.beats.iter().enumerate() {
        if b.id.is_empty() {
            return Err(StudioError::Validation(format!("beat {i} has no id")));
        }
        if b.end <= b.start {
            return Err(StudioError::Validation(format!("beat {} ends before it starts", b.id)));
        }
        if b.start + 0.001 < last {
            return Err(StudioError::Validation(format!("beat {} overlaps the beat before it", b.id)));
        }
        if b.end > ep.duration + 0.01 {
            return Err(StudioError::Validation(format!("beat {} runs past the {} s length", b.id, ep.duration)));
        }
        last = b.end;
    }
    Ok(())
}

pub fn approve(id: &str, stage: &str, value: bool) -> Result<Episode, StudioError> {
    let mut ep = load(id)?;
    match stage {
        "script" => {
            if value && ep.beats.is_empty() {
                return Err(StudioError::Validation("no beats to approve".into()));
            }
            if value {
                validate_beats(&ep)?;
            }
            ep.approvals.script = value
        }
        "stills" => ep.approvals.stills = value,
        "final" => {
            if value && !output_path(id)?.exists() {
                return Err(StudioError::Validation("no finished video yet (run finish)".into()));
            }
            ep.approvals.final_ = value
        }
        _ => return Err(StudioError::Validation(format!("unknown stage '{stage}' (script|stills|final)"))),
    }
    save(&mut ep)?;
    Ok(ep)
}

pub fn delete(id: &str) -> Result<(), StudioError> {
    let dir = episode_dir(id)?;
    if !dir.join("episode.json").exists() {
        return Err(StudioError::NotFound(format!("episode {id}")));
    }
    // move to a trash folder rather than deleting the renders outright
    let trash = shorts_root().join(".trash");
    std::fs::create_dir_all(&trash)?;
    std::fs::rename(&dir, trash.join(format!("{id}-{}", now())))?;
    Ok(())
}

// ---------- brand kit & settings ----------

fn brand_key(project_id: Option<&str>) -> String {
    match project_id {
        Some(p) if !p.is_empty() => format!("shorts_brand_kit:{p}"),
        _ => "shorts_brand_kit".into(),
    }
}

pub fn get_brand(project_id: Option<&str>) -> Result<BrandKit, StudioError> {
    for key in [brand_key(project_id), brand_key(None)] {
        if let Some(s) = get_setting(&key)? {
            return Ok(serde_json::from_str(&s)?);
        }
    }
    Ok(BrandKit::default())
}

pub fn save_brand(project_id: Option<&str>, kit: &BrandKit) -> Result<(), StudioError> {
    save_setting(&brand_key(project_id), &serde_json::to_string(kit)?)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortsSettings {
    /// never sent back out: the getter masks it
    pub elevenlabs_api_key: String,
    /// most characters one voice run may send to ElevenLabs
    pub elevenlabs_max_chars: u32,
    pub shorts_dir: String,
    pub sf_engine: String,
    pub ffmpeg: String,
}

impl Default for ShortsSettings {
    fn default() -> Self {
        Self { elevenlabs_api_key: String::new(), elevenlabs_max_chars: 2500, shorts_dir: String::new(), sf_engine: String::new(), ffmpeg: String::new() }
    }
}

pub fn get_settings(masked: bool) -> Result<ShortsSettings, StudioError> {
    let key = get_setting("elevenlabs_api_key")?.unwrap_or_default();
    Ok(ShortsSettings {
        elevenlabs_api_key: if masked {
            if key.is_empty() { String::new() } else { format!("••••{}", &key[key.len().saturating_sub(4)..]) }
        } else {
            key
        },
        elevenlabs_max_chars: get_setting("elevenlabs_max_chars")?.and_then(|s| s.parse().ok()).unwrap_or(2500),
        shorts_dir: get_setting("shorts_dir")?.unwrap_or_default(),
        sf_engine: get_setting("shorts_sf_engine")?.unwrap_or_default(),
        ffmpeg: get_setting("shorts_ffmpeg")?.unwrap_or_default(),
    })
}

/// Save settings; an empty or masked key leaves the stored key as it is.
pub fn save_settings(s: &ShortsSettings) -> Result<(), StudioError> {
    let k = s.elevenlabs_api_key.trim();
    if !k.is_empty() && !k.starts_with('•') {
        save_setting("elevenlabs_api_key", k)?;
    }
    save_setting("elevenlabs_max_chars", &s.elevenlabs_max_chars.to_string())?;
    save_setting("shorts_dir", s.shorts_dir.trim())?;
    save_setting("shorts_sf_engine", s.sf_engine.trim())?;
    save_setting("shorts_ffmpeg", s.ffmpeg.trim())?;
    Ok(())
}

pub fn elevenlabs_key() -> Result<String, StudioError> {
    let k = get_setting("elevenlabs_api_key")?.unwrap_or_default();
    if !k.trim().is_empty() {
        return Ok(k.trim().into());
    }
    std::env::var("ELEVENLABS_API_KEY")
        .map_err(|_| StudioError::Validation("no ElevenLabs API key: set it in Shorts settings (or ELEVENLABS_API_KEY)".into()))
}

pub(crate) fn rel(dir: &Path, p: &Path) -> String {
    p.strip_prefix(dir).unwrap_or(p).to_string_lossy().replace('\\', "/")
}
