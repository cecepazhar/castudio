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

pub const PLATFORMS: [&str; 6] = ["youtube", "tiktok", "instagram", "x", "facebook", "threads"];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct PlatformPost {
    /// YouTube / Facebook title (other platforms leave it empty)
    pub title: String,
    /// the long description under the video (YouTube, Facebook); empty for caption-only platforms
    pub description: String,
    /// caption / post text, ready to paste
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
    pub facebook: PlatformPost,
    pub threads: PlatformPost,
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
            "facebook" => Some(&self.facebook),
            "threads" => Some(&self.threads),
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
         - youtube: title ≤ 70 characters ending with #Shorts; description = 3-6 lines: what the viewer learns, the link, a call to action; caption = 1-2 short lines for the Shorts feed; tags = 10-15 search keywords; hashtags 3.\n\
         - tiktok: caption ≤ 150 characters with a hook; hashtags 4-6.\n\
         - instagram: caption = hook line, 2-3 short lines, call to action with the link (\"link di bio\" style is fine), then hashtags 8-12.\n\
         - x: caption ≤ 250 characters including the link; hashtags 1-2.\n\
         - facebook: title ≤ 80 characters; description = 2-4 lines with the link; caption = 1-2 lines; hashtags 2-4.\n\
         - threads: caption ≤ 400 characters, conversational, ends with a question; hashtags 1 (Threads shows one topic tag).\n\
         - cover_text: 2-5 punchy words for the cover image.\n\
         hashtags and tags without '#'.\n\n\
         Reply with JSON only: {{\"cover_text\":\"\",\"youtube\":{{\"title\":\"\",\"description\":\"\",\"caption\":\"\",\"hashtags\":[],\"tags\":[]}},\"tiktok\":{{\"caption\":\"\",\"hashtags\":[]}},\"instagram\":{{\"caption\":\"\",\"hashtags\":[]}},\"x\":{{\"caption\":\"\",\"hashtags\":[]}},\"facebook\":{{\"title\":\"\",\"description\":\"\",\"caption\":\"\",\"hashtags\":[]}},\"threads\":{{\"caption\":\"\",\"hashtags\":[]}}}}",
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

/// The full text a platform gets: its description (YouTube, Facebook) or caption, then the hashtags.
pub fn post_text(p: &PlatformPost) -> String {
    let body = if p.description.trim().is_empty() { p.caption.trim() } else { p.description.trim() };
    let tags = tags_line(&p.hashtags);
    if tags.is_empty() || body.contains(&tags) { body.to_string() } else { format!("{body}\n\n{tags}") }
}

pub fn platform_label(p: &str) -> &'static str {
    match p {
        "youtube" => "YouTube Shorts",
        "tiktok" => "TikTok",
        "instagram" => "Instagram Reels",
        "x" => "X",
        "facebook" => "Facebook Reels",
        "threads" => "Threads",
        _ => "Lainnya",
    }
}

/// Everything one platform needs, as plain text ready to paste: title, the post text, tags.
pub fn share_text(pack: &PublishPack, platform: &str) -> Result<String, StudioError> {
    let p = pack.get(platform).ok_or_else(|| StudioError::Validation(format!("unknown platform '{platform}' ({})", PLATFORMS.join("|"))))?;
    let mut t = String::new();
    if !p.title.trim().is_empty() {
        t.push_str(&format!("JUDUL\n{}\n\n", p.title.trim()));
    }
    t.push_str(&format!("{}\n{}\n", if p.description.trim().is_empty() { "CAPTION" } else { "DESKRIPSI" }, post_text(p)));
    if !p.description.trim().is_empty() && !p.caption.trim().is_empty() {
        t.push_str(&format!("\nCAPTION SINGKAT\n{}\n", p.caption.trim()));
    }
    if !p.tags.is_empty() {
        t.push_str(&format!("\nTAG\n{}\n", p.tags.join(", ")));
    }
    Ok(t)
}

/// Other frame shapes of the finished short, made from the 9:16 video over a blurred fill of itself.
pub fn reformat(id: &str, format: &str) -> Result<PathBuf, StudioError> {
    let (w, h, tag) = match format {
        "16:9" => (1920, 1080, "16x9"),
        "1:1" => (1080, 1080, "1x1"),
        "4:5" => (1080, 1350, "4x5"),
        f => return Err(StudioError::Validation(format!("format '{f}' (16:9, 1:1, 4:5)"))),
    };
    let dir = episode_dir(id)?;
    let src = output_path(id)?;
    if !src.exists() {
        return Err(StudioError::Validation("finish the short first (no out/<id>.mp4)".into()));
    }
    let out = dir.join("out").join(format!("{id}-{tag}.mp4"));
    let tmp = dir.join("out").join(format!("{id}-{tag}.part.mp4"));
    let graph = format!(
        "[0:v]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},gblur=sigma=30,eq=brightness=-0.08[bg];[0:v]scale={w}:{h}:force_original_aspect_ratio=decrease[fg];[bg][fg]overlay=(W-w)/2:(H-h)/2,format=yuv420p[v]"
    );
    let mut a = args(&["-v", "error", "-y", "-i", &src.to_string_lossy(), "-filter_complex", &graph, "-map", "[v]", "-map", "0:a?"]);
    a.extend(kit::video_codec(&ffmpeg()));
    a.extend(args(&["-c:a", "copy", "-movflags", "+faststart", &tmp.to_string_lossy()]));
    let r = kit::run(&dir, &dir, &ffmpeg(), &a, &[]);
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, &out)?;
    log(&dir, &format!("reformat: {format} -> {}", out.display()));
    Ok(out)
}

/// A share folder (out/share/<platform>.txt) and one ZIP with the video(s), cover, publish.md and the texts.
pub fn share_zip(id: &str) -> Result<PathBuf, StudioError> {
    use std::io::Write;
    let pack = load_pack(id)?.ok_or_else(|| StudioError::Validation("make the publish pack first".into()))?;
    let dir = episode_dir(id)?;
    let share = dir.join("out/share");
    std::fs::create_dir_all(&share)?;
    for p in PLATFORMS {
        std::fs::write(share.join(format!("{p}.txt")), share_text(&pack, p)?)?;
    }
    let zip_path = dir.join("out").join(format!("{id}-share.zip"));
    let tmp = dir.join("out").join(format!("{id}-share.zip.part"));
    let f = std::fs::File::create(&tmp)?;
    let mut z = zip::ZipWriter::new(f);
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflate = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let ze = |e: zip::result::ZipError| StudioError::Export(e.to_string());
    let mut add = |name: &str, path: &Path, opt: zip::write::SimpleFileOptions| -> Result<(), StudioError> {
        if path.is_file() {
            z.start_file(name, opt).map_err(ze)?;
            let mut src = std::fs::File::open(path)?;
            std::io::copy(&mut src, &mut z)?;
        }
        Ok(())
    };
    add(&format!("{id}.mp4"), Path::new(&pack.video), stored)?;
    for tag in ["16x9", "1x1", "4x5"] {
        add(&format!("{id}-{tag}.mp4"), &dir.join("out").join(format!("{id}-{tag}.mp4")), stored)?;
    }
    add("cover.jpg", Path::new(&pack.cover), stored)?;
    add("publish.md", &dir.join("out/publish.md"), deflate)?;
    for p in PLATFORMS {
        add(&format!("share/{p}.txt"), &share.join(format!("{p}.txt")), deflate)?;
    }
    z.finish().map_err(ze)?.flush()?;
    std::fs::rename(&tmp, &zip_path)?;
    Ok(zip_path)
}

fn write_md(dir: &Path, pack: &PublishPack) -> Result<(), StudioError> {
    let mut md = format!("# Publish pack\n\nVideo: `{}`\nCover: `{}`\n\n", pack.video, pack.cover);
    for p in PLATFORMS {
        let post = pack.get(p).expect("platform");
        if post.caption.trim().is_empty() && post.description.trim().is_empty() && post.title.trim().is_empty() {
            continue;
        }
        md.push_str(&format!("## {}\n\n", platform_label(p)));
        if !post.title.trim().is_empty() {
            md.push_str(&format!("**Judul**\n\n{}\n\n", post.title.trim()));
        }
        if !post.description.trim().is_empty() {
            md.push_str(&format!("**Deskripsi**\n\n{}\n\n", post_text(post)));
            if !post.caption.trim().is_empty() {
                md.push_str(&format!("**Caption singkat**\n\n{}\n\n", post.caption.trim()));
            }
        } else {
            md.push_str(&format!("{}\n\n", post_text(post)));
        }
        if !post.tags.is_empty() {
            md.push_str(&format!("**Tag**\n\n{}\n\n", post.tags.join(", ")));
        }
    }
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
        let post = pack.get(p).ok_or_else(|| StudioError::Validation(format!("unknown platform '{p}' ({})", PLATFORMS.join("|"))))?;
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
            "extra": { "platform": p, "episode": id, "title": title, "description": post.description, "caption": post.caption, "tags": post.tags, "hashtags": post.hashtags, "video_path": pack.video, "cover_path": pack.cover, "format": "vertical 9:16" }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pack() -> PublishPack {
        PublishPack {
            youtube: PlatformPost { title: "Judul #Shorts".into(), description: "Baris satu\nlink.id".into(), caption: "Singkat".into(), hashtags: vec!["ai".into(), "#belajar".into()], tags: vec!["ai agent".into(), "tutorial".into()] },
            tiktok: PlatformPost { caption: "Hook!".into(), hashtags: vec!["fyp".into()], ..Default::default() },
            threads: PlatformPost { caption: "Setuju?".into(), hashtags: vec!["ai".into()], ..Default::default() },
            ..Default::default()
        }
    }

    #[test]
    fn share_text_has_everything_to_paste() {
        let p = pack();
        let yt = share_text(&p, "youtube").unwrap();
        assert!(yt.starts_with("JUDUL\nJudul #Shorts"));
        assert!(yt.contains("DESKRIPSI\nBaris satu\nlink.id\n\n#ai #belajar"));
        assert!(yt.contains("CAPTION SINGKAT\nSingkat") && yt.contains("TAG\nai agent, tutorial"));
        let tt = share_text(&p, "tiktok").unwrap();
        assert_eq!(tt, "CAPTION\nHook!\n\n#fyp\n");
        assert!(share_text(&p, "threads").unwrap().contains("#ai"));
        assert!(share_text(&p, "myspace").is_err());
        assert_eq!(PLATFORMS.len(), 6);
        for k in PLATFORMS {
            assert!(p.get(k).is_some(), "{k}");
        }
    }

    /// Real ffmpeg: a finished episode gets a 16:9 version and a share ZIP with everything in it.
    #[test]
    fn reformat_and_share_zip() {
        if std::process::Command::new(ffmpeg()).arg("-version").output().map(|o| !o.status.success()).unwrap_or(true) {
            eprintln!("ffmpeg not found: skipped");
            return;
        }
        let ep = super::super::create(super::super::CreateEpisodeInput { title: "Uji share".into(), topic: String::new(), style: super::super::Style::Stickman, lang: None, project_id: None, duration: Some(3.0) }).unwrap();
        let out = output_path(&ep.id).unwrap();
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        let st = std::process::Command::new(ffmpeg())
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=270x480:rate=15:duration=2", "-f", "lavfi", "-i", "sine=duration=2", "-c:v", "mpeg4", "-c:a", "aac", "-shortest"])
            .arg(&out)
            .status()
            .unwrap();
        assert!(st.success());
        save_pack(&ep.id, pack()).unwrap();
        let wide = reformat(&ep.id, "16:9").unwrap();
        assert!(kit::duration(&wide).map(|d| (d - 2.0).abs() < 0.3).unwrap_or(false));
        let probe = crate::convert::probe_with(&ffmpeg(), &wide).unwrap();
        assert_eq!((probe.width, probe.height, probe.has_audio), (1920, 1080, true));
        assert!(reformat(&ep.id, "3:2").is_err());
        let zip = share_zip(&ep.id).unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
        let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().to_string()).collect();
        for n in [format!("{}.mp4", ep.id), format!("{}-16x9.mp4", ep.id), "publish.md".into(), "share/youtube.txt".into(), "share/threads.txt".into()] {
            assert!(names.contains(&n), "{n} missing in {names:?}");
        }
        let md = std::fs::read_to_string(episode_dir(&ep.id).unwrap().join("out/publish.md")).unwrap();
        assert!(md.contains("## YouTube Shorts") && md.contains("**Deskripsi**") && md.contains("## Threads"));
        assert!(!md.contains("## Facebook Reels"), "empty platforms are left out");
        let _ = std::fs::remove_dir_all(episode_dir(&ep.id).unwrap());
    }

    #[test]
    fn old_packs_without_new_fields_still_load() {
        let old = r#"{"cover_text":"x","cover_at":2,"youtube":{"title":"t","caption":"c","hashtags":[],"tags":[]},"tiktok":{"caption":"","hashtags":[]},"instagram":{"caption":"","hashtags":[]},"x":{"caption":"","hashtags":[]},"video":"","cover":""}"#;
        let p: PublishPack = serde_json::from_str(old).unwrap();
        assert_eq!(p.youtube.description, "");
        assert_eq!(post_text(&p.youtube), "c");
        assert!(p.facebook.caption.is_empty());
    }
}
