//! Everything needed to post a finished short: per-platform title / caption / tags, a cover image,
//! a copy-ready publish.md, and pushing it out through CAStudio's publishing queue (n8n flows for
//! YouTube, TikTok, Instagram and X).
use super::kit::{self, args, ffmpeg, log};
use super::post::{file_url, SHOT_JS};
use super::script::extract_json;
use super::{episode_dir, get_brand, load, output_path, Episode};
use crate::ai::{generate_completion, GenerateAiRequest};
use crate::error::StudioError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const PLATFORMS: [&str; 4] = ["youtube", "tiktok", "instagram", "x"];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PlatformPost {
    /// YouTube title (other platforms leave it empty)
    pub title: String,
    /// description / caption / post text, ready to paste
    pub caption: String,
    /// hashtags without '#'
    pub hashtags: Vec<String>,
    /// YouTube keyword tags
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PublishPack {
    pub cover_text: String,
    /// second of the short the cover is taken from
    pub cover_at: f32,
    pub youtube: PlatformPost,
    pub tiktok: PlatformPost,
    pub instagram: PlatformPost,
    pub x: PlatformPost,
    /// filled in by CAStudio
    pub video: String,
    pub cover: String,
}

impl PublishPack {
    pub fn get(&self, p: &str) -> Option<&PlatformPost> {
        match p {
            "youtube" => Some(&self.youtube),
            "tiktok" => Some(&self.tiktok),
            "instagram" => Some(&self.instagram),
            "x" => Some(&self.x),
            _ => None,
        }
    }
}

fn pack_path(dir: &Path) -> PathBuf {
    dir.join("out/publish.json")
}

pub fn load_pack(id: &str) -> Result<Option<PublishPack>, StudioError> {
    let p = pack_path(&episode_dir(id)?);
    Ok(std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok()))
}

fn prompt(ep: &Episode) -> Result<String, StudioError> {
    let b = get_brand(ep.project_id.as_deref())?;
    let vo: Vec<&str> = ep.beats.iter().map(|b| b.vo.as_str()).filter(|s| !s.is_empty()).collect();
    let lang = if ep.lang == "en" { "English" } else { "Bahasa Indonesia" };
    Ok(format!(
        "Write the posting copy for a {dur:.0}-second vertical short.\n\
         Title: {title}\nStory: {topic}\nVoice-over: {vo}\n\
         Product: {name} — {tagline}. Link: {domain}. By {studio}.\n\
         Language: {lang}. Natural, specific, no clickbait lies, no emoji spam (at most 2 emoji per caption).\n\n\
         - youtube: title ≤ 70 characters ending with #Shorts; caption = 2-4 short lines + the link + 3 hashtags; tags = 10-15 search keywords.\n\
         - tiktok: caption ≤ 150 characters with a hook; hashtags 4-6.\n\
         - instagram: caption = hook line, 2-3 short lines, call to action with the link (\"link di bio\" style is fine), then hashtags 8-12.\n\
         - x: caption ≤ 250 characters including the link; hashtags 1-2.\n\
         - cover_text: 2-5 punchy words for the cover image.\n\
         hashtags and tags without '#'.\n\n\
         Reply with JSON only: {{\"cover_text\":\"\",\"youtube\":{{\"title\":\"\",\"caption\":\"\",\"hashtags\":[],\"tags\":[]}},\"tiktok\":{{\"caption\":\"\",\"hashtags\":[]}},\"instagram\":{{\"caption\":\"\",\"hashtags\":[]}},\"x\":{{\"caption\":\"\",\"hashtags\":[]}}}}",
        dur = ep.duration,
        title = ep.title,
        topic = ep.topic,
        vo = vo.join(" "),
        name = b.name,
        tagline = b.tagline,
        domain = b.domain,
        studio = b.studio,
    ))
}

fn cover_html(still: &Path, text: &str, brand: &super::BrandKit) -> String {
    let fonts = kit::sf_engine().map(|e| e.join("core/fonts/Poppins-Bold.ttf"));
    let face = fonts.map(|f| format!("@font-face{{font-family:Poppins;font-weight:700;src:url('{}')}}", file_url(&f))).unwrap_or_default();
    let logo = if !brand.logo_path.is_empty() && Path::new(&brand.logo_path).exists() {
        format!("<img class=\"logo\" src=\"{}\">", file_url(Path::new(&brand.logo_path)))
    } else {
        String::new()
    };
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><style>{face}
html,body{{margin:0;width:1080px;height:1920px;overflow:hidden}}
.bg{{position:absolute;inset:0;background:url('{bg}') center/cover}}
.shade{{position:absolute;inset:0;background:linear-gradient(180deg,rgba(0,0,0,.05) 30%,rgba(0,0,0,.72) 78%)}}
.t{{position:absolute;left:120px;right:192px;bottom:640px;font-family:Poppins,sans-serif;font-weight:700;font-size:118px;line-height:1.02;
color:#fff;text-transform:uppercase;letter-spacing:-1px;text-shadow:0 6px 0 rgba(0,0,0,.35)}}
.t:after{{content:"";display:block;width:180px;height:16px;border-radius:8px;background:{primary};margin-top:34px}}
.logo{{position:absolute;left:120px;top:300px;width:140px;height:140px;object-fit:contain;filter:drop-shadow(0 8px 16px rgba(0,0,0,.4))}}
.name{{position:absolute;left:284px;top:340px;font-family:Poppins,sans-serif;font-weight:700;font-size:56px;color:#fff;text-shadow:0 4px 10px rgba(0,0,0,.5)}}
</style></head><body><div class="bg"></div><div class="shade"></div>{logo}<div class="name">{name}</div><div class="t">{text}</div></body></html>"#,
        bg = file_url(still),
        primary = brand.color_primary,
        name = esc(&brand.name),
        text = esc(text),
    )
}

/// Render out/cover.jpg: a frame of the short with the cover text over it.
pub fn render_cover(id: &str, at: f32, text: &str) -> Result<PathBuf, StudioError> {
    let ep = load(id)?;
    let dir = episode_dir(id)?;
    let out = output_path(id)?;
    if !out.exists() {
        return Err(StudioError::Validation("finish the short first (no out/<id>.mp4)".into()));
    }
    let brand = get_brand(ep.project_id.as_deref())?;
    let still = dir.join("out/cover-frame.jpg");
    // the picture without CAStudio's captions or end card, so they don't collide with the cover text
    let film = dir.join("render/film.mp4");
    let src = if film.exists() && at < kit::duration(&film).unwrap_or(0.0) { film } else { out };
    kit::run(&dir, &dir, &ffmpeg(), &args(&["-v", "error", "-y", "-ss", &format!("{at:.2}"), "-i", &src.to_string_lossy(), "-frames:v", "1", "-q:v", "2", &still.to_string_lossy()]), &[])?;
    let html = dir.join("out/cover.html");
    std::fs::write(&html, cover_html(&still, text, &brand))?;
    let tools = dir.join(".tools");
    std::fs::create_dir_all(&tools)?;
    std::fs::write(tools.join("shot.js"), SHOT_JS)?;
    let png = dir.join("out/cover.png");
    let np = kit::node_path().ok_or_else(|| StudioError::Media("playwright not found (install the stick-figure kit)".into()))?;
    kit::run(&dir, &dir, "node", &[tools.join("shot.js").to_string_lossy().into(), file_url(&html), png.to_string_lossy().into()], &[("NODE_PATH".into(), np.to_string_lossy().into())])?;
    let jpg = dir.join("out/cover.jpg");
    kit::run(&dir, &dir, &ffmpeg(), &args(&["-v", "error", "-y", "-i", &png.to_string_lossy(), "-q:v", "2", &jpg.to_string_lossy()]), &[])?;
    let _ = std::fs::remove_file(&png);
    Ok(jpg)
}

fn tags_line(v: &[String]) -> String {
    v.iter().map(|t| format!("#{}", t.trim_start_matches('#').replace(' ', ""))).collect::<Vec<_>>().join(" ")
}

/// The full text a platform gets (caption + hashtags).
pub fn post_text(p: &PlatformPost) -> String {
    let tags = tags_line(&p.hashtags);
    if tags.is_empty() || p.caption.contains(&tags) { p.caption.trim().to_string() } else { format!("{}\n\n{tags}", p.caption.trim()) }
}

fn write_md(dir: &Path, pack: &PublishPack) -> Result<(), StudioError> {
    let mut md = format!("# Publish pack\n\nVideo: `{}`\nCover: `{}`\n\n", pack.video, pack.cover);
    md.push_str(&format!("## YouTube Shorts\n\n**Title**\n\n{}\n\n**Description**\n\n{}\n\n**Tags**\n\n{}\n\n", pack.youtube.title, post_text(&pack.youtube), pack.youtube.tags.join(", ")));
    md.push_str(&format!("## TikTok\n\n{}\n\n", post_text(&pack.tiktok)));
    md.push_str(&format!("## Instagram Reels\n\n{}\n\n", post_text(&pack.instagram)));
    md.push_str(&format!("## X\n\n{}\n", post_text(&pack.x)));
    std::fs::write(dir.join("out/publish.md"), md)?;
    Ok(())
}

pub fn save_pack(id: &str, mut pack: PublishPack) -> Result<PublishPack, StudioError> {
    let dir = episode_dir(id)?;
    let out = output_path(id)?;
    pack.video = out.to_string_lossy().into();
    let cover = dir.join("out/cover.jpg");
    if cover.exists() {
        pack.cover = cover.to_string_lossy().into();
    }
    std::fs::create_dir_all(dir.join("out"))?;
    std::fs::write(pack_path(&dir), serde_json::to_string_pretty(&pack)?)?;
    write_md(&dir, &pack)?;
    Ok(pack)
}

/// Write the copy with the AI and render the cover. `cover_at` / `cover_text` override the AI's picks.
pub fn generate(id: &str, cover_at: Option<f32>, cover_text: Option<String>) -> Result<PublishPack, StudioError> {
    let ep = load(id)?;
    let dir = episode_dir(id)?;
    let res = generate_completion(GenerateAiRequest {
        project_id: ep.project_id.clone(),
        document_id: None,
        system_instruction: Some("You write social media posting copy. You answer with strict JSON only.".into()),
        user_prompt: prompt(&ep)?,
        temperature: Some(0.7),
    })?;
    let mut pack: PublishPack = serde_json::from_value(extract_json(&res.text)?)?;
    if let Some(t) = cover_text.filter(|t| !t.trim().is_empty()) {
        pack.cover_text = t;
    }
    // default cover frame: the middle of the second beat (past the hook, before the end card)
    pack.cover_at = cover_at.unwrap_or_else(|| ep.beats.get(1).or(ep.beats.first()).map(|b| (b.start + b.end) / 2.0).unwrap_or(2.0));
    log(&dir, "publish: copy written, rendering the cover");
    render_cover(id, pack.cover_at, if pack.cover_text.is_empty() { &ep.title } else { &pack.cover_text })?;
    save_pack(id, pack)
}

#[derive(Debug, Serialize)]
pub struct Queued {
    pub platform: String,
    pub schedule_id: String,
    pub scheduled_at: i64,
}

/// Queue the short for the given platforms through an active n8n_webhook publishing channel.
/// The n8n flow receives the caption, `media_urls` (video, cover) and `extra` (title, tags, platform).
pub fn push(id: &str, platforms: &[String], scheduled_at: Option<i64>) -> Result<Vec<Queued>, StudioError> {
    let ep = load(id)?;
    if !ep.approvals.final_ {
        return Err(StudioError::Validation("the user has not approved the finished short yet (approval: final)".into()));
    }
    let pack = load_pack(id)?.ok_or_else(|| StudioError::Validation("make the publish pack first".into()))?;
    let channels = crate::automation::list_publishing_channels()?;
    if !channels.iter().any(|c| c.channel_type == "n8n_webhook" && c.is_active && c.endpoint_url.as_deref().is_some_and(|u| !u.trim().is_empty())) {
        return Err(StudioError::Validation("no active n8n_webhook publishing channel: add one in Automation & Drip (its n8n flow uploads to each platform)".into()));
    }
    let when = scheduled_at.unwrap_or_else(|| chrono::Utc::now().timestamp() + 60);
    let campaign = crate::repurposing::create_campaign(crate::repurposing::CreateCampaignInput {
        project_id: ep.project_id.clone(),
        title: format!("Short: {}", ep.title),
        source_type: "shorts".into(),
        source_content: format!("Shorts Studio episode {id}"),
        source_url: None,
    })?;
    let file = |p: &str| if p.is_empty() { None } else { Some(file_url(Path::new(p))) };
    let mut out = vec![];
    for p in platforms {
        let post = pack.get(p).ok_or_else(|| StudioError::Validation(format!("unknown platform '{p}' (youtube|tiktok|instagram|x)")))?;
        let title = if post.title.is_empty() { ep.title.clone() } else { post.title.clone() };
        let asset_id = format!("ast-{}", uuid::Uuid::new_v4().simple());
        {
            let pool = crate::db::get_connection()?;
            let conn = pool.lock();
            let now = chrono::Utc::now().timestamp();
            conn.execute(
                "INSERT INTO content_assets (id, campaign_id, channel, title, content, meta, status, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'approved', ?7, ?7)",
                rusqlite::params![asset_id, campaign.id, p, title, post_text(post), serde_json::json!({ "shorts_episode": id }).to_string(), now],
            )?;
        }
        let media: Vec<String> = [file(&pack.video), file(&pack.cover)].into_iter().flatten().collect();
        let config = serde_json::json!({
            "media_urls": media,
            "extra": { "platform": p, "episode": id, "title": title, "tags": post.tags, "hashtags": post.hashtags, "video_path": pack.video, "cover_path": pack.cover, "format": "vertical 9:16" }
        });
        let s = crate::automation::create_schedule(crate::automation::CreateScheduleInput {
            campaign_id: campaign.id.clone(),
            asset_id,
            channel: p.clone(),
            target_platform: "n8n_webhook".into(),
            scheduled_at: when,
            channel_config_json: Some(config.to_string()),
        })?;
        out.push(Queued { platform: p.clone(), schedule_id: s.id, scheduled_at: when });
    }
    log(&episode_dir(id)?, &format!("publish: queued for {}", platforms.join(", ")));
    Ok(out)
}
