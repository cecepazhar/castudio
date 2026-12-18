//! Makes an episode out of e-book chapters (or any other CAStudio document): the chapter text becomes the
//! source material the script is written from, so a short says what the book says.
use super::{create, save, CreateEpisodeInput, Episode, SourceRef, Style};
use crate::document::{get_blocks, get_document, Block};
use crate::error::StudioError;

/// How much chapter text goes into the script prompt (all sources together, in characters).
const MATERIAL_MAX: usize = 3600;
/// How much of it is kept as the episode's visible topic.
const TOPIC_MAX: usize = 600;

/// The spoken-relevant text of a document: no pictures, slide breaks, buttons or code.
pub fn plain_text(blocks: &[Block]) -> String {
    let mut out = String::new();
    for b in blocks {
        if matches!(b.block_type.as_str(), "image" | "slide_break" | "button" | "code") {
            continue;
        }
        let c = b.content.replace("\r\n", "\n");
        let c = c.trim();
        if c.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(c);
    }
    out
}

/// At most `max` characters, cut at a paragraph or sentence end when there is one in the second half.
pub fn cut(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max).collect();
    let half = head.len() / 2;
    let end = head
        .rfind("\n\n")
        .filter(|&i| i > half)
        .or_else(|| head.rfind(". ").map(|i| i + 1).filter(|&i| i > half))
        .unwrap_or(head.len());
    format!("{} […]", head[..end].trim_end())
}

/// The title and text of one document.
pub fn text_of(document_id: &str) -> Result<(String, String), StudioError> {
    let doc = get_document(document_id)?;
    Ok((doc.title, plain_text(&get_blocks(document_id)?)))
}

/// The source text the script prompt gets for an episode: every source document as it is now (edits to
/// the chapter after the episode was made are picked up), shared out evenly. Empty when it has no sources.
pub fn material(ep: &Episode) -> String {
    let texts: Vec<(String, String)> = ep
        .sources
        .iter()
        .filter_map(|s| text_of(&s.document_id).ok())
        .filter(|(_, body)| !body.is_empty())
        .collect();
    if texts.is_empty() {
        return String::new();
    }
    let each = MATERIAL_MAX / texts.len();
    texts.iter().map(|(title, body)| format!("[{title}]\n{}", cut(body, each))).collect::<Vec<_>>().join("\n\n---\n\n")
}

/// A new episode from one or more chapters of the same project. The title is the chapter's, the topic its
/// opening; the full text reaches the script writer through `material`.
pub fn create_from(ids: &[String], style: Option<Style>, lang: Option<String>, duration: Option<f32>) -> Result<Episode, StudioError> {
    if ids.is_empty() {
        return Err(StudioError::Validation("no document given".into()));
    }
    let mut project_id: Option<String> = None;
    let mut sources: Vec<SourceRef> = vec![];
    let mut bodies: Vec<String> = vec![];
    for id in ids {
        let doc = get_document(id)?;
        match &project_id {
            None => project_id = Some(doc.project_id.clone()),
            Some(p) if *p != doc.project_id => {
                return Err(StudioError::Validation("the chapters belong to different projects".into()));
            }
            _ => {}
        }
        let body = plain_text(&get_blocks(id)?);
        if body.is_empty() {
            return Err(StudioError::Validation(format!("'{}' has no text yet", doc.title)));
        }
        sources.push(SourceRef { document_id: id.clone(), title: doc.title });
        bodies.push(body);
    }
    let title = match sources.len() {
        1 => sources[0].title.clone(),
        n => format!("{} (+{} bab)", sources[0].title, n - 1),
    };
    let topic = format!("Dari e-book, bab \"{}\": {}", sources[0].title, cut(&bodies.join("\n\n"), TOPIC_MAX));
    let mut ep = create(CreateEpisodeInput {
        title: cut(&title, 80),
        topic,
        style: style.unwrap_or(Style::Stickman),
        lang,
        project_id,
        duration,
    })?;
    ep.sources = sources;
    save(&mut ep)?;
    Ok(ep)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(kind: &str, content: &str) -> Block {
        Block {
            id: "b".into(),
            document_id: "d".into(),
            parent_id: None,
            block_type: kind.into(),
            position: 0,
            content: content.into(),
            meta: String::new(),
            updated_at: 0,
        }
    }

    #[test]
    fn plain_text_keeps_words_and_drops_media() {
        let blocks = vec![
            block("heading", "Mulai dari masalah"),
            block("image", "/tmp/a.png"),
            block("paragraph", "  Orang lupa menabung.  "),
            block("code", "let x = 1;"),
            block("slide_break", ""),
            block("callout", "TIP: catat dulu."),
        ];
        assert_eq!(plain_text(&blocks), "Mulai dari masalah\n\nOrang lupa menabung.\n\nTIP: catat dulu.");
    }

    #[test]
    fn cut_leaves_short_text_and_ends_long_text_at_a_sentence() {
        assert_eq!(cut("pendek", 50), "pendek");
        let long = format!("{}. {}", "a".repeat(60), "b".repeat(200));
        let c = cut(&long, 100);
        assert!(c.ends_with("[…]"));
        assert!(c.starts_with(&"a".repeat(60)));
        assert!(!c.contains('b'));
    }

    #[test]
    fn cut_is_safe_on_multibyte_text() {
        let s = "é".repeat(300);
        let c = cut(&s, 100);
        assert!(c.chars().count() <= 104);
    }
}
