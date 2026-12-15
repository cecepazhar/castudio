//! Writes the beats (timing, caption, voice line, picture brief) with CAStudio's AI provider.
//! An agent driving CAStudio over MCP may instead write the beats itself with `shorts_update`.
use super::{get_brand, load, save, validate_beats, Beat, Episode};
use crate::ai::{generate_completion, GenerateAiRequest};
use crate::error::StudioError;
use serde::Deserialize;

#[derive(Deserialize)]
struct Draft {
    #[serde(default)]
    title: Option<String>,
    beats: Vec<Beat>,
}

pub fn prompt_for(ep: &Episode) -> Result<String, StudioError> {
    let b = get_brand(ep.project_id.as_deref())?;
    let lang = if ep.lang == "en" { "English" } else { "Bahasa Indonesia (santai, hangat, sudut pandang founder 'saya')" };
    let words = (ep.duration * if ep.lang == "en" { 2.3 } else { 2.0 }) as u32;
    let end = if ep.end_card.enabled && ep.end_card.append <= 0.0 {
        format!("The last beat starts at {:.1} s, when the end card appears: its voice line names the product and says where to get it.", ep.end_card.at)
    } else {
        "The last beat names the product and says where to get it.".into()
    };
    Ok(format!(
        "Write the beat sheet for a {dur:.0}-second vertical (9:16) short.\n\
         Topic / story: {topic}\n\
         Look: {style}.\n\
         Product: {name} — {tagline}. Get it at {domain} (the voice says it as \"{spoken}\"). Made by {studio}.\n\
         Language of captions and voice: {lang}.\n\n\
         Shape: a hook in the first 2 s, the problem, the turn to the product, 2-3 concrete benefits, the call to action.\n\
         Rules:\n\
         - 5 to 8 beats covering 0 to {dur:.0} s in order, no overlaps; each beat 3-8 s with a 0.3-0.6 s breath between voice lines.\n\
         - About {words} spoken words in total; a voice line must fit its beat at a calm pace (about 2 words per second).\n\
         - caption: at most 8 words, the gist of the line, may use <b>bold</b> for the product name; no emoji.\n\
         - vo: the spoken line; write numbers as words; say the domain exactly as \"{spoken}\".\n\
         - visual: one or two sentences on what the picture shows during the beat (props, characters, motion).\n\
         - {end}\n\n\
         Reply with JSON only, no prose: {{\"title\": \"...\", \"beats\": [{{\"id\": \"b1\", \"start\": 0.5, \"end\": 5.5, \"caption\": \"...\", \"vo\": \"...\", \"visual\": \"...\"}}]}}",
        dur = ep.duration,
        topic = if ep.topic.is_empty() { &ep.title } else { &ep.topic },
        style = ep.style.name(),
        name = b.name,
        tagline = b.tagline,
        domain = b.domain,
        spoken = if b.domain_spoken.is_empty() { &b.domain } else { &b.domain_spoken },
        studio = b.studio,
    ))
}

/// The first JSON object in a model reply (models like to wrap it in prose or code fences).
pub fn extract_json(text: &str) -> Result<serde_json::Value, StudioError> {
    let start = text.find('{').ok_or_else(|| StudioError::Ai("no JSON object in the AI reply".into()))?;
    let end = text.rfind('}').ok_or_else(|| StudioError::Ai("no JSON object in the AI reply".into()))?;
    serde_json::from_str(&text[start..=end]).map_err(|e| StudioError::Ai(format!("AI reply is not valid JSON: {e}")))
}

pub fn generate(id: &str) -> Result<Episode, StudioError> {
    let mut ep = load(id)?;
    let res = generate_completion(GenerateAiRequest {
        project_id: ep.project_id.clone(),
        document_id: None,
        system_instruction: Some("You are a short-form video scriptwriter. You answer with strict JSON only.".into()),
        user_prompt: prompt_for(&ep)?,
        temperature: Some(0.7),
    })?;
    let draft: Draft = serde_json::from_value(extract_json(&res.text)?)?;
    let mut beats = draft.beats;
    for (i, b) in beats.iter_mut().enumerate() {
        if b.id.is_empty() {
            b.id = format!("b{}", i + 1);
        }
        b.end = b.end.min(ep.duration);
    }
    ep.beats = beats;
    if let Some(t) = draft.title.filter(|t| !t.trim().is_empty()) {
        ep.title = t;
    }
    validate_beats(&ep)?;
    ep.approvals = Default::default();
    save(&mut ep)?;
    Ok(ep)
}
