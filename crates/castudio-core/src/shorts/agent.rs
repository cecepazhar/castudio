//! Hand-off to a coding agent (Claude Code, Hermes) for the looks that need a hand-built scene:
//! papercraft and pixelcore. CAStudio writes AGENT_BRIEF.md into the episode folder; the agent builds
//! the scene with the matching skill, renders `render/film.mp4`, and CAStudio does the rest.
use super::{episode_dir, get_brand, load, rel, Episode, FPS, H, W};
use crate::error::StudioError;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct AgentBrief {
    pub episode_dir: String,
    pub brief_path: String,
    pub skill: String,
    /// one line to paste into Claude Code / Hermes
    pub prompt: String,
    pub markdown: String,
}

fn beats_table(ep: &Episode) -> String {
    let mut s = String::from("| beat | time (s) | caption (drawn by CAStudio) | voice line | picture |\n|---|---|---|---|---|\n");
    for b in &ep.beats {
        s.push_str(&format!(
            "| {} | {:.1}–{:.1} | {} | {} | {} |\n",
            b.id,
            b.start,
            b.end,
            b.caption.replace('|', "/"),
            b.vo.replace('|', "/"),
            b.visual.replace('|', "/")
        ));
    }
    s
}

pub fn write(id: &str) -> Result<AgentBrief, StudioError> {
    let ep = load(id)?;
    if ep.style.is_engine() {
        return Err(StudioError::Validation("stick-figure looks are built by CAStudio itself (stickman tools), no agent brief needed".into()));
    }
    if !ep.approvals.script {
        return Err(StudioError::Validation("approve the script first".into()));
    }
    let dir = episode_dir(id)?;
    let brand = get_brand(ep.project_id.as_deref())?;
    let skill = ep.style.name().to_string();
    let card = if ep.end_card.enabled {
        format!(
            "From **{:.1} s** to the end CAStudio lays its end card over the picture (a card in the middle, x 150–850, y 300–1250, with the frame dimmed). \
             Keep that stretch a calm, slowly moving wide shot that still reads around the card; nothing important in the middle.",
            ep.end_card.at
        )
    } else {
        "No end card: the last beat carries the call to action in the picture.".into()
    };
    let md = format!(
        r#"# Agent brief: {title}

Episode `{id}` · look **{skill}** · {dur:.1} s · {W}×{H} · {FPS} fps · language `{lang}`

You build and render the **picture** of this short. CAStudio already owns the script, the voice, the captions,
the end card, the sound mix, loudness and QA: do not draw captions, voice-over text or the end card into the scene.

## Story
{topic}

Product: **{name}** — {tagline}. Domain: {domain}. Studio: {studio}.
Brand colours: primary `{primary}`, ink `{ink}`, card `{cardc}`.{logo}

## Beats
{table}
Captions appear low in the frame (y ≈ 1100–1240); keep faces and key props above y 1080 while a caption is up.
{card}

## Deliver (paths relative to this folder: `{dirs}`)
1. Build the scene with the **{skill}** skill in `scene/` (create it; keep everything for re-renders).
2. Render **`render/film.mp4`**: H.264, {W}×{H}, {FPS} fps, exactly {dur:.2} s, picture only (audio optional).
   Each beat's picture must change on its beat time above.
3. Optional sound stems the scene makes itself (paper flaps, sfx): `render/*.wav`, 48 kHz, starting at 0 s.
   CAStudio mixes them under the voice. Don't add music or voice.
4. Six stills at the beat midpoints in `render/stills/` (PNG or JPG) for the user's review.
5. Then hand back to CAStudio:
   - MCP: call `shorts_finish` with `{{"id": "{id}"}}`, then `shorts_job` until it is done, and show the user `qa/contact.jpg`.
   - or CLI: `castudio-mcp call shorts_finish '{{"id":"{id}","wait":true}}'`
   Do not approve stages yourself: `shorts_approve` is for the user's own yes.

## Safe area
Platforms cover the edges: keep text-like and key things inside x 120–888, y 288–1248.
"#,
        title = ep.title,
        id = ep.id,
        dur = ep.duration,
        lang = ep.lang,
        topic = if ep.topic.is_empty() { &ep.title } else { &ep.topic },
        name = brand.name,
        tagline = brand.tagline,
        domain = brand.domain,
        studio = brand.studio,
        primary = brand.color_primary,
        ink = brand.color_ink,
        cardc = brand.color_card,
        logo = if brand.logo_path.is_empty() { String::new() } else { format!("\nLogo file: `{}`", brand.logo_path) },
        table = beats_table(&ep),
        dirs = dir.display(),
    );
    let path = dir.join("AGENT_BRIEF.md");
    std::fs::write(&path, &md)?;
    std::fs::create_dir_all(dir.join("render/stills"))?;
    let prompt = format!("Pakai skill {skill}: bangun dan render picture untuk episode CAStudio di {} — ikuti {} persis.", dir.display(), rel(&dir, &path));
    Ok(AgentBrief { episode_dir: dir.to_string_lossy().into(), brief_path: path.to_string_lossy().into(), skill, prompt, markdown: md })
}
