//! E-Book Studio: from an outline to written chapters with CAStudio's AI (the Project Bible goes with every call).
//!
//! * `plan`: an outline (Markdown headings or a numbered list, with bullet notes) becomes chapters, each holding its
//!   notes; chapters that already exist (same title) are left alone.
//! * `write`: one chapter is written from the book outline, its notes and where it sits in the book. The draft is
//!   always saved to `<data>/ebook-drafts/`; it replaces the chapter when the chapter only holds notes (short) or when
//!   `apply` is true, and the text it replaces is saved next to the draft first. Runs as a queue job (`ebook.write`).
//! * No invented facts: figures, names and quotes the Bible does not give become `[ISI: ...]` for the author.
use crate::ai::{generate_completion, GenerateAiRequest};
use crate::document::{self, blocks_to_markdown, get_blocks, CreateDocumentInput, Document};
use crate::ebook;
use crate::error::StudioError;
use crate::queue::JobCtx;
use regex::Regex;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::LazyLock;

/// A chapter holding at most this many words is only notes, so a draft may replace it without asking.
pub const NOTES_ONLY_WORDS: usize = 150;

static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,3})\s+(.+?)\s*#*$").unwrap());
static NUMBERED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\*\*)?(\d{1,2})[.)]\s+(.+?)(?:\*\*)?$").unwrap());
static BULLET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[-*+]\s+(.+)$").unwrap());

/// Chapters in an outline: (title, notes). Takes the heading level that repeats most (or a top-level numbered list);
/// a book title heading that appears once above them is skipped.
pub fn parse_outline(md: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = md.lines().collect();
    let mut level_counts = [0usize; 4];
    for l in &lines {
        if let Some(c) = HEADING.captures(l.trim()) {
            level_counts[c[1].len()] += 1;
        }
    }
    let level = (1..=3).filter(|&l| level_counts[l] >= 2).min_by_key(|&l| std::cmp::Reverse(level_counts[l] * 10 - l));
    let mut out: Vec<(String, String)> = vec![];
    let clean = |t: &str| t.trim().trim_matches('*').trim().to_string();
    for l in &lines {
        let t = l.trim();
        let is_ch = match level {
            Some(lv) => HEADING.captures(t).filter(|c| c[1].len() == lv).map(|c| clean(&c[2])),
            None => (!l.starts_with(' ') && !l.starts_with('\t')).then(|| NUMBERED.captures(t).map(|c| clean(&c[2]))).flatten(),
        };
        if let Some(title) = is_ch.filter(|t| !t.is_empty()) {
            out.push((title, String::new()));
            continue;
        }
        if let Some(last) = out.last_mut() {
            let note = BULLET.captures(t).map(|c| c[1].trim().to_string()).or_else(|| (!t.is_empty() && HEADING.captures(t).is_none()).then(|| t.to_string()));
            if let Some(n) = note {
                if !last.1.is_empty() {
                    last.1.push('\n');
                }
                last.1.push_str(&format!("- {n}"));
            }
        }
    }
    out
}

fn words(s: &str) -> usize {
    s.split_whitespace().filter(|w| w.chars().any(|c| c.is_alphanumeric())).count()
}

/// Create chapters from an outline. Returns the chapters created (existing titles are skipped).
pub fn plan(project_id: &str, outline: &str) -> Result<Vec<Document>, StudioError> {
    let chapters = parse_outline(outline);
    if chapters.is_empty() {
        return Err(StudioError::Validation("no chapters found in the outline (use headings like '## Bab 1: ...' or a numbered list)".into()));
    }
    let existing: Vec<String> = ebook::chapters(project_id)?.into_iter().map(|d| d.title.trim().to_lowercase()).collect();
    let mut made = vec![];
    for (title, notes) in chapters {
        if existing.contains(&title.trim().to_lowercase()) {
            continue;
        }
        let d = document::create_document(CreateDocumentInput { project_id: project_id.into(), parent_id: None, title, doc_type: "ebook".into(), initial_content: None })?;
        if !notes.is_empty() {
            document::save_blocks(&d.id, ebook::markdown_to_blocks(&notes))?;
        }
        made.push(d);
    }
    Ok(made)
}

fn drafts_dir() -> PathBuf {
    let d = crate::paths::data_dir().join("ebook-drafts");
    std::fs::create_dir_all(&d).ok();
    d
}

/// The prompt for one chapter.
pub fn prompt(book_title: &str, lang: &str, outline: &[(String, String)], index: usize, notes: &str, target_words: usize, brief: &str) -> String {
    let toc: String = outline.iter().enumerate().map(|(i, (t, _))| format!("{}. {}{}\n", i + 1, t, if i == index { "   <- THIS CHAPTER" } else { "" })).collect();
    let language = if lang == "en" { "English" } else { "Bahasa Indonesia" };
    let (title, _) = &outline[index];
    format!(
        "Book: \"{book_title}\"\nTable of contents:\n{toc}\n\
         Write chapter {n} of {total}: \"{title}\".\n\
         Notes for this chapter (cover all of them):\n{notes}\n\
         {brief}\
         Target length: about {target_words} words. Language: {language}.\n\n\
         Rules:\n\
         - Markdown only. Do NOT repeat the chapter title as a heading; start with an opening paragraph. Use ## for sections and ### for sub-sections.\n\
         - Concrete, practical, in the author's voice from the project notes. Short paragraphs, examples, steps where useful.\n\
         - Use callouts sparingly as single lines: '> TIP: ...', '> WARNING: ...', '> NOTE: ...'.\n\
         - Never invent facts, statistics, prices, names, dates or quotes the project notes do not give: write [ISI: what the author must fill in] instead.\n\
         - Stay inside this chapter's scope; leave topics of other chapters to them. End with a short bridge to the next chapter (unless this is the last).",
        n = index + 1,
        total = outline.len(),
        notes = if notes.trim().is_empty() { "(none: follow the title and the table of contents)".to_string() } else { notes.trim().to_string() },
        brief = if brief.trim().is_empty() { String::new() } else { format!("Extra instruction from the author: {}\n", brief.trim()) },
    )
}

/// Remove a leading heading that only repeats the chapter title, and wrapping ``` fences.
fn tidy(md: &str, title: &str) -> String {
    let mut t = md.trim().to_string();
    if t.starts_with("```") {
        t = t.trim_start_matches("```markdown").trim_start_matches("```md").trim_start_matches("```").trim_end_matches("```").trim().to_string();
    }
    if let Some(first) = t.lines().next()
        && let Some(c) = HEADING.captures(first.trim())
    {
        let norm = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        if norm(&c[2]).contains(&norm(title)) || norm(title).contains(&norm(&c[2])) {
            t = t.lines().skip(1).collect::<Vec<_>>().join("\n").trim().to_string();
        }
    }
    t
}

/// Write one chapter. See the module notes for when it replaces the chapter.
pub fn write(doc_id: &str, target_words: usize, brief: &str, apply: bool) -> Result<Value, StudioError> {
    let doc = document::get_document(doc_id)?;
    if doc.doc_type != "ebook" {
        return Err(StudioError::Validation(format!("{} is not an e-book chapter", doc.title)));
    }
    let chapters = ebook::chapters(&doc.project_id)?;
    let index = chapters.iter().position(|d| d.id == doc.id).unwrap_or(0);
    let mut outline: Vec<(String, String)> = vec![];
    for d in &chapters {
        outline.push((d.title.clone(), String::new()));
    }
    let current = blocks_to_markdown(&get_blocks(doc_id)?);
    let meta = ebook::get_meta(&doc.project_id).ok();
    let project = crate::project::get_project(&doc.project_id)?;
    let book_title = meta.as_ref().map(|m| m.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or(project.title.clone());
    let lang = meta.as_ref().map(|m| m.lang.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| "id".into());
    let target = target_words.clamp(300, 6000);
    let res = generate_completion(GenerateAiRequest {
        project_id: Some(doc.project_id.clone()),
        document_id: Some(doc.id.clone()),
        system_instruction: Some("You are the book's co-author. You write finished chapter text in Markdown, in the author's voice, and you never invent facts.".into()),
        user_prompt: prompt(&book_title, &lang, &outline, index, &current, target, brief),
        temperature: Some(0.7),
    })?;
    let md = tidy(&res.text, &doc.title);
    if words(&md) < 50 {
        return Err(StudioError::Ai("the AI returned almost nothing for this chapter; try again".into()));
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let draft = drafts_dir().join(format!("{}-{stamp}.md", doc.id));
    std::fs::write(&draft, format!("# {}\n\n{md}\n", doc.title))?;
    let notes_only = words(&current) <= NOTES_ONLY_WORDS;
    let applied = apply || notes_only;
    let mut backup = None;
    if applied {
        if !current.trim().is_empty() {
            let b = drafts_dir().join(format!("{}-{stamp}-before.md", doc.id));
            std::fs::write(&b, format!("# {}\n\n{current}\n", doc.title))?;
            backup = Some(b);
        }
        document::save_blocks(doc_id, ebook::markdown_to_blocks(&md))?;
    }
    Ok(json!({
        "doc_id": doc.id, "title": doc.title, "chapter": index + 1, "of": chapters.len(), "words": words(&md),
        "applied": applied, "draft": draft, "backup": backup, "model": res.model,
        "note": if applied { "the chapter now holds the draft (the previous text is in `backup`)" } else { "the chapter already had text: the draft is saved, call again with apply=true to use it" },
    }))
}

/// Put a saved draft (from `write`) into the chapter; the chapter's current text is saved first. Only files in the
/// drafts folder are accepted.
pub fn apply_draft(doc_id: &str, draft: &str) -> Result<Value, StudioError> {
    let doc = document::get_document(doc_id)?;
    let path = std::path::absolute(draft)?;
    let dir = std::path::absolute(drafts_dir())?;
    if !path.starts_with(&dir) || !path.is_file() {
        return Err(StudioError::Validation("not a draft made by E-Book Studio".into()));
    }
    let text = std::fs::read_to_string(&path)?;
    let body = text.strip_prefix(&format!("# {}\n\n", doc.title)).unwrap_or(&text).to_string();
    let current = blocks_to_markdown(&get_blocks(doc_id)?);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let backup = drafts_dir().join(format!("{}-{stamp}-before.md", doc.id));
    std::fs::write(&backup, format!("# {}\n\n{current}\n", doc.title))?;
    document::save_blocks(doc_id, ebook::markdown_to_blocks(&body))?;
    Ok(json!({ "doc_id": doc.id, "applied": true, "backup": backup, "words": words(&body) }))
}

/// Called by the queue for `ebook.write`.
pub fn run_job(ctx: &JobCtx, a: &Value) -> Result<Value, StudioError> {
    let doc = a.get("doc_id").and_then(|v| v.as_str()).ok_or_else(|| StudioError::Validation("missing doc_id".into()))?;
    ctx.progress(0.1, "AI menulis bab");
    write(doc, a.get("words").and_then(|v| v.as_u64()).unwrap_or(1500) as usize, a.get("brief").and_then(|v| v.as_str()).unwrap_or(""), a.get("apply").and_then(|v| v.as_bool()).unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_in_several_shapes() {
        let a = parse_outline("# Buku AI\n\n## Bab 1: Mengapa Agent\n- masalah\n- peluang\n\n## Bab 2: Alat\n* tool use\nteks bebas\n\n## Bab 3: Penutup\n");
        assert_eq!(a.len(), 3, "{a:?}");
        assert_eq!(a[0].0, "Bab 1: Mengapa Agent");
        assert_eq!(a[0].1, "- masalah\n- peluang");
        assert_eq!(a[1].1, "- tool use\n- teks bebas");
        let b = parse_outline("1. Pendahuluan\n   - latar\n2. **Isi Utama**\n   - poin a\n3) Penutup");
        assert_eq!(b.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["Pendahuluan", "Isi Utama", "Penutup"]);
        assert_eq!(b[0].1, "- latar");
        let c = parse_outline("### Satu\n### Dua\n#### detail\n");
        assert_eq!(c.len(), 2);
        assert!(parse_outline("tidak ada struktur").is_empty());
    }

    #[test]
    fn tidy_drops_a_repeated_title_and_fences() {
        assert_eq!(tidy("```markdown\n# Bab 2: Alat\nIsi bab.\n```", "Bab 2: Alat"), "Isi bab.");
        assert_eq!(tidy("## Bagian lain\nIsi.", "Bab 2: Alat"), "## Bagian lain\nIsi.");
    }

    #[test]
    fn prompt_marks_the_chapter_and_forbids_inventing() {
        let o = vec![("Satu".to_string(), String::new()), ("Dua".to_string(), String::new())];
        let p = prompt("Buku", "id", &o, 1, "- poin", 1200, "lebih santai");
        assert!(p.contains("2. Dua   <- THIS CHAPTER") && p.contains("chapter 2 of 2") && p.contains("[ISI:") && p.contains("lebih santai") && p.contains("Bahasa Indonesia"));
    }

    #[test]
    fn plan_creates_chapters_once() {
        let pj = crate::project::create_project(crate::project::CreateProjectInput { title: "Buku uji".into(), description: None, target_audience: None, output_language: Some("id".into()), default_tone: None }).unwrap();
        let made = plan(&pj.id, "## Bab 1: A\n- x\n## Bab 2: B\n").unwrap();
        assert_eq!(made.len(), 2);
        assert_eq!(plan(&pj.id, "## Bab 1: A\n## Bab 2: B\n## Bab 3: C\n").unwrap().len(), 1, "existing titles are skipped");
        let ch = ebook::chapters(&pj.id).unwrap();
        assert_eq!(ch.len(), 3);
        let md = blocks_to_markdown(&get_blocks(&ch[0].id).unwrap());
        assert!(md.contains('x'), "{md}");
        assert!(plan(&pj.id, "tanpa bab").is_err());
    }
}
