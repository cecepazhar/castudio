//! Bridge between E-Book Studio and the fathbook engine (`<repo>/build-tools/fathforce-a5`).
//!
//! CAStudio keeps the writing: chapters are documents (`doc_type = "ebook"`) in the project. Publishing
//! writes them into `<repo>/books/NN-slug/` the way fathbook expects (`content/*.md` + `metadata.json`),
//! then `build` runs the engine (`build.py`: A5 PDF, DOCX, cover, quality check) and reports the result.
//! Import goes the other way: a book folder becomes chapters in a project.
//!
//! Everything CAStudio writes into a book folder is listed in `.castudio/manifest.json` with a hash, so a
//! chapter file that was edited by hand in the repo is never overwritten silently.
use crate::document::{self, Block, CreateDocumentInput, Document, UpdateDocumentInput};
use crate::error::StudioError;
use crate::prefs::{get_setting, save_setting};
use crate::project::get_project;
use crate::shorts::kit::ToolCheck;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// Build targets the UI may ask for (`images` needs the `marketing` block, so it is not a default).
const TARGETS: [&str; 6] = ["full", "sample", "docx", "cover", "images", "check"];
const DEFAULT_TARGETS: [&str; 4] = ["full", "docx", "cover", "check"];
const BUILD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

// ---------------------------------------------------------------- settings

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct EbookSettings {
    /// root of the ebooks repository (contains `books/` and `build-tools/fathforce-a5/`)
    pub repo: String,
    /// python 3 to run the engine with (empty = find one)
    pub python: String,
    /// Chrome / Edge / Chromium for PDF printing (empty = the engine finds one)
    pub chrome: String,
}

fn engine_dir(repo: &Path) -> PathBuf {
    repo.join("build-tools").join("fathforce-a5")
}

fn has_engine(repo: &Path) -> bool {
    engine_dir(repo).join("build.py").exists() && engine_dir(repo).join("style.css").exists()
}

pub fn get_settings() -> Result<EbookSettings, StudioError> {
    let mut s = EbookSettings {
        repo: get_setting("ebooks_repo")?.unwrap_or_default(),
        python: get_setting("ebooks_python")?.unwrap_or_default(),
        chrome: get_setting("ebooks_chrome")?.unwrap_or_default(),
    };
    if s.repo.trim().is_empty() {
        // a suggestion only (not saved): ~/Product/cecepazhar-ebooks
        if let Some(h) = directories::BaseDirs::new().map(|b| b.home_dir().join("Product").join("cecepazhar-ebooks")) {
            if has_engine(&h) {
                s.repo = h.to_string_lossy().to_string();
            }
        }
    }
    Ok(s)
}

pub fn save_settings(s: &EbookSettings) -> Result<(), StudioError> {
    let repo = s.repo.trim();
    if !repo.is_empty() && !has_engine(Path::new(repo)) {
        return Err(StudioError::Validation(format!(
            "'{repo}' is not the ebooks repository: build-tools/fathforce-a5/build.py was not found there"
        )));
    }
    save_setting("ebooks_repo", repo)?;
    save_setting("ebooks_python", s.python.trim())?;
    save_setting("ebooks_chrome", s.chrome.trim())?;
    Ok(())
}

fn repo_path() -> Result<PathBuf, StudioError> {
    let s = get_settings()?;
    let r = s.repo.trim();
    if r.is_empty() {
        return Err(StudioError::Validation("ebooks repository is not set: choose it in E-Book Studio → Terbitkan".into()));
    }
    let p = PathBuf::from(r);
    if !has_engine(&p) {
        return Err(StudioError::Validation(format!("fathbook engine not found in {r}")));
    }
    Ok(p)
}

// ---------------------------------------------------------------- tools

/// A command that does not flash a console window when CAStudio runs on Windows.
fn cmd(program: &str) -> Command {
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

fn is_python3(program: &str, pre: &[String]) -> bool {
    cmd(program)
        .args(pre)
        .arg("--version")
        .output()
        .map(|o| {
            let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
            o.status.success() && out.trim_start().starts_with("Python 3")
        })
        .unwrap_or(false)
}

/// A working Python 3. The Windows Store stub (`python` that only opens the Store) is rejected.
fn python_cmd(s: &EbookSettings) -> Result<(String, Vec<String>), StudioError> {
    let mut cands: Vec<(String, Vec<String>)> = vec![];
    if !s.python.trim().is_empty() {
        cands.push((s.python.trim().to_string(), vec![]));
    }
    cands.push(("python3".into(), vec![]));
    cands.push(("python".into(), vec![]));
    cands.push(("py".into(), vec!["-3".into()]));
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let dir = Path::new(&local).join("Programs").join("Python");
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("python.exe"))
            .filter(|p| p.exists())
            .collect();
        found.sort();
        found.reverse(); // newest version first
        cands.extend(found.into_iter().map(|p| (p.to_string_lossy().to_string(), vec![])));
    }
    cands
        .into_iter()
        .find(|(p, pre)| is_python3(p, pre))
        .ok_or_else(|| StudioError::Media("Python 3 not found (install it, or set its path in E-Book Studio → Terbitkan)".into()))
}

fn has_tool(name: &str) -> bool {
    cmd(name).arg("-v").output().is_ok()
}

/// Tools the engine needs, with how to install them when one is missing.
pub fn doctor() -> Vec<ToolCheck> {
    let mut v = vec![];
    let mut add = |name: &str, ok: bool, detail: String| v.push(ToolCheck { name: name.into(), ok, detail });
    let s = get_settings().unwrap_or_default();
    let repo = PathBuf::from(s.repo.trim());
    let repo_ok = !s.repo.trim().is_empty() && has_engine(&repo);
    add(
        "fathbook engine",
        repo_ok,
        if repo_ok { engine_dir(&repo).display().to_string() } else { "repository not set (choose cecepazhar-ebooks)".into() },
    );
    let py = python_cmd(&s);
    add("python 3", py.is_ok(), py.as_ref().map(|(p, _)| p.clone()).unwrap_or_else(|e| e.to_string()));
    for (tool, pkg) in [("pandoc", "winget install JohnMacFarlane.Pandoc"), ("pdfinfo", "winget install oschwartz10612.Poppler"), ("pdftotext", "poppler"), ("pdftoppm", "poppler"), ("pdffonts", "poppler")] {
        let ok = has_tool(tool);
        add(tool, ok, if ok { "ok".into() } else { format!("not found ({pkg})") });
    }
    // Ask the engine itself, so CAStudio and fathbook agree on which browser is used.
    let chrome = match (&py, repo_ok) {
        (Ok((p, pre)), true) => {
            let mut c = cmd(p);
            c.args(pre).args(["-X", "utf8", "-c", "from fathbook.engine import CHROME; print(CHROME or '')"]).current_dir(engine_dir(&repo));
            if !s.chrome.trim().is_empty() {
                c.env("FATHBOOK_CHROME", s.chrome.trim());
            }
            c.output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|x| !x.is_empty())
        }
        _ => None,
    };
    let chrome_missing = if repo_ok && py.is_ok() { "not found (Chrome or Edge; or set its path)" } else { "checked after the repository and python are set" };
    add("chrome / edge", chrome.is_some(), chrome.unwrap_or_else(|| chrome_missing.into()));
    v
}

// ---------------------------------------------------------------- chapters

fn order_of(d: &Document) -> Option<i64> {
    serde_json::from_str::<Value>(&d.meta).ok()?.get("order")?.as_i64()
}

fn set_order(d: &Document, order: i64) -> Result<(), StudioError> {
    let mut meta: Value = serde_json::from_str(&d.meta).unwrap_or_else(|_| json!({}));
    if !meta.is_object() {
        meta = json!({});
    }
    meta["order"] = json!(order);
    document::update_document(
        &d.id,
        UpdateDocumentInput { title: None, doc_type: None, status: None, meta: Some(meta.to_string()) },
    )?;
    Ok(())
}

/// The project's ebook chapters in book order: by their saved position, new ones after, in creation order.
/// (`list_documents` sorts by last edit, which would move a chapter every time it is saved.)
pub fn chapters(project_id: &str) -> Result<Vec<Document>, StudioError> {
    let mut v: Vec<Document> = document::list_documents(project_id)?.into_iter().filter(|d| d.doc_type == "ebook").collect();
    v.sort_by_key(|d| (order_of(d).unwrap_or(i64::MAX), d.created_at));
    Ok(v)
}

/// Move a chapter up (`delta` -1) or down (+1) and save the positions of all chapters.
pub fn move_chapter(project_id: &str, doc_id: &str, delta: i32) -> Result<Vec<Document>, StudioError> {
    let mut v = chapters(project_id)?;
    let i = v.iter().position(|d| d.id == doc_id).ok_or_else(|| StudioError::NotFound(format!("chapter {doc_id}")))?;
    let j = i as i64 + delta as i64;
    if j >= 0 && (j as usize) < v.len() {
        v.swap(i, j as usize);
    }
    for (n, d) in v.iter().enumerate() {
        if order_of(d) != Some(n as i64) {
            set_order(d, n as i64)?;
        }
    }
    chapters(project_id)
}

// ---------------------------------------------------------------- book metadata

/// What the cover and title page say. Saved per project; the rest of `metadata.json` stays the repo's.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BookMeta {
    pub title: String,
    /// a phrase inside the title drawn in the accent colour
    pub title_highlight: String,
    pub subtitle: String,
    pub kicker: String,
    pub series: String,
    pub author: String,
    pub author_role: String,
    pub edition: String,
    pub edition_short: String,
    pub year: i64,
    pub city: String,
    pub contact: String,
    /// id | en
    pub lang: String,
    pub tags: Vec<String>,
    /// a cover picture for CAStudio's own EPUB/HTML export (e.g. from the Asset Library); fathbook draws its own cover
    pub cover_image: String,
}

impl Default for BookMeta {
    fn default() -> Self {
        use chrono::Datelike;
        Self {
            title: String::new(),
            title_highlight: String::new(),
            subtitle: String::new(),
            kicker: String::new(),
            series: String::new(),
            author: String::new(),
            author_role: String::new(),
            edition: "Edisi Pertama".into(),
            edition_short: "v1.0".into(),
            year: chrono::Local::now().year() as i64,
            city: String::new(),
            contact: String::new(),
            lang: "id".into(),
            tags: vec![],
            cover_image: String::new(),
        }
    }
}

fn meta_key(project_id: &str) -> String {
    format!("ebook_meta:{project_id}")
}
fn book_key(project_id: &str) -> String {
    format!("ebook_book:{project_id}")
}

/// Saved metadata, else a draft from the project (title, description, language) and the repo's own
/// author / series / contact defaults.
pub fn get_meta(project_id: &str) -> Result<BookMeta, StudioError> {
    if let Some(s) = get_setting(&meta_key(project_id))? {
        if let Ok(m) = serde_json::from_str::<BookMeta>(&s) {
            return Ok(m);
        }
    }
    let mut m = BookMeta::default();
    if let Ok(p) = get_project(project_id) {
        m.title = p.title;
        m.subtitle = p.description;
        if p.output_language.to_lowercase().starts_with("en") {
            m.lang = "en".into();
            m.edition = "First Edition".into();
        }
    }
    if let Ok(repo) = repo_path() {
        if let Ok(t) = std::fs::read_to_string(engine_dir(&repo).join("template").join("metadata.json")) {
            if let Ok(t) = serde_json::from_str::<Value>(&t) {
                let get = |k: &str| t.get(k).and_then(|v| v.as_str()).unwrap_or_default().to_string();
                m.author = get("author");
                m.author_role = get("author_role");
                m.series = get("series");
                m.city = get("city");
                m.contact = get("contact");
            }
        }
    }
    Ok(m)
}

pub fn save_meta(project_id: &str, m: &BookMeta) -> Result<(), StudioError> {
    save_setting(&meta_key(project_id), &serde_json::to_string(m)?)
}

// ---------------------------------------------------------------- markdown (CAStudio blocks -> fathbook)

static ATX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,6})[ \t]+(.*)$").unwrap());
static PART_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(?:bagian|part)\s+\d+\s*[:.\-–—]\s*(.+?)\s*$").unwrap());
static CH_PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\s*(?:bab|chapter)\s+\d+\s*[:.\-–—]?\s*").unwrap());
static KEYWORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)^\s*(NOTE|TIPS?|WARNING|DANGER|LETTER|CATATAN|PERINGATAN|BAHAYA)\s*:\s*(.*)$").unwrap());
static CALLOUT_MD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^> ?\[!(NOTE|TIP|WARNING|DANGER|LETTER)\][ \t]*(.*)$").unwrap());

const SPECIAL: [&str; 17] = [
    "prakata", "kata pengantar", "pengantar", "preface", "foreword", "penutup", "epilog", "epilogue", "conclusion",
    "glosarium", "glossary", "tentang penulis", "about the author", "lampiran", "appendix", "daftar pustaka", "references",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// "Bagian N: Name" divider page
    Part,
    /// unnumbered section: Prakata, Penutup, Glosarium...
    Special,
    Chapter,
}

pub fn kind_of(title: &str) -> Kind {
    if PART_RE.is_match(title) {
        return Kind::Part;
    }
    let head = title.split(['—', '–', ':']).next().unwrap_or("").trim().to_lowercase();
    if SPECIAL.contains(&head.as_str()) {
        Kind::Special
    } else {
        Kind::Chapter
    }
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

/// Chapter headings are `##`; a heading inside the text moves one level down (and never above `###`).
fn demote_headings(text: &str) -> String {
    let mut out = String::new();
    let mut fenced = false;
    for line in text.replace("\r\n", "\n").lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
        }
        if !fenced {
            if let Some(c) = ATX.captures(line) {
                let level = (c[1].len().max(2) + 1).min(6);
                out.push_str(&format!("{} {}\n", "#".repeat(level), &c[2]));
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim_end().to_string()
}

fn quote_lines(text: &str) -> String {
    text.replace("\r\n", "\n").lines().map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")
}

fn path_uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/").replace(' ', "%20");
    if s.starts_with('/') { format!("file://{s}") } else { format!("file:///{s}") }
}

/// One chapter's blocks as fathbook markdown. `skip` are titles the first heading may repeat.
fn blocks_to_book_md(blocks: &[Block], skip: &[String], warnings: &mut Vec<String>, label: &str) -> String {
    let mut out = String::new();
    let mut first = true;
    for b in blocks {
        let c = b.content.replace("\r\n", "\n");
        let c = c.trim();
        if c.is_empty() && b.block_type != "slide_break" {
            continue;
        }
        let was_first = std::mem::replace(&mut first, false);
        match b.block_type.as_str() {
            "heading" => {
                if was_first && skip.iter().any(|s| norm(s) == norm(c)) {
                    continue;
                }
                let level: usize = b.meta.trim().parse().unwrap_or(2);
                let level = (level.clamp(1, 6).max(2) + 1).min(6);
                out.push_str(&format!("{} {}\n\n", "#".repeat(level), c));
            }
            "quote" => out.push_str(&format!("{}\n\n", quote_lines(c))),
            "callout" => {
                // the kind chosen in the editor (meta {"kind": "TIP"}) wins over a "TIP:" prefix in the text
                let chosen = serde_json::from_str::<Value>(&b.meta).ok().and_then(|m| m.get("kind").and_then(|k| k.as_str()).map(|k| k.to_uppercase()));
                let (kind, body) = match (chosen.as_deref(), KEYWORD.captures(c)) {
                    (Some(k @ ("TIP" | "WARNING" | "DANGER" | "NOTE" | "LETTER")), m) => (k, m.map(|m| m[2].trim().to_string()).unwrap_or_else(|| c.to_string())),
                    (_, m) => match m {
                        Some(k) => {
                        let kind = match k[1].to_uppercase().as_str() {
                            "TIP" | "TIPS" => "TIP",
                            "WARNING" | "PERINGATAN" => "WARNING",
                            "DANGER" | "BAHAYA" => "DANGER",
                            "LETTER" => "LETTER",
                            _ => "NOTE",
                        };
                        (kind, k[2].trim().to_string())
                    }
                    None => ("NOTE", c.to_string()),
                    },
                };
                out.push_str(&format!("> [!{kind}]\n{}\n\n", quote_lines(&body)));
            }
            "code" => {
                let lang = serde_json::from_str::<Value>(&b.meta).ok().and_then(|m| m.get("lang").and_then(|l| l.as_str().map(String::from))).unwrap_or_default();
                let fence = if c.contains("```") { "````" } else { "```" };
                out.push_str(&format!("{fence}{lang}\n{c}\n{fence}\n\n"));
            }
            "image" => {
                if c.starts_with("http://") || c.starts_with("https://") {
                    out.push_str(&format!("![]({c})\n\n"));
                } else if Path::new(c).is_absolute() && Path::new(c).exists() {
                    out.push_str(&format!("![]({})\n\n", path_uri(Path::new(c))));
                } else {
                    warnings.push(format!("{label}: gambar dilewati (bukan URL atau file lokal yang ada)"));
                }
            }
            // not part of a book
            "slide_break" | "button" => {}
            _ => out.push_str(&format!("{}\n\n", demote_headings(c))),
        }
    }
    out.trim_end().to_string()
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(40).collect();
    out.trim_matches('-').to_string()
}

/// A chapter file ready to be written.
#[derive(Debug, Clone, Serialize)]
pub struct Piece {
    pub file: String,
    pub title: String,
    pub md: String,
}

/// Turn the chapters (in book order, with their blocks) into the files fathbook reads.
/// Chapters are numbered here (`## Bab N: …`), so renaming or moving one never leaves a gap.
pub fn render_pieces(docs: &[(Document, Vec<Block>)], lang: &str) -> (Vec<Piece>, Vec<String>) {
    let (ch_word, part_word) = if lang == "en" { ("Chapter", "Part") } else { ("Bab", "Bagian") };
    let mut pieces = vec![];
    let mut warnings = vec![];
    let (mut ch_n, mut part_n) = (0, 0);
    for (i, (d, blocks)) in docs.iter().enumerate() {
        let title = d.title.trim();
        let (heading, shown_title) = match kind_of(title) {
            Kind::Part => {
                part_n += 1;
                let name = PART_RE.captures(title).map(|c| c[1].to_string()).unwrap_or_else(|| title.to_string());
                (format!("# {part_word} {part_n}: {name}"), name)
            }
            Kind::Special => (format!("# {title}"), title.to_string()),
            Kind::Chapter => {
                ch_n += 1;
                let mut name = CH_PREFIX.replace(title, "").trim().to_string();
                if name.is_empty() {
                    warnings.push(format!("{ch_word} {ch_n} tidak punya judul (judul dokumen: \"{title}\")"));
                    name = if lang == "en" { "Untitled".into() } else { "Tanpa Judul".into() };
                }
                (format!("## {ch_word} {ch_n}: {name}"), name)
            }
        };
        let label = format!("\"{title}\"");
        let body = blocks_to_book_md(blocks, &[title.to_string(), shown_title.clone()], &mut warnings, &label);
        if body.is_empty() && kind_of(title) != Kind::Part {
            warnings.push(format!("{label} masih kosong"));
        }
        let md = if body.is_empty() { format!("{heading}\n") } else { format!("{heading}\n\n{body}\n") };
        let name = slug(&shown_title);
        pieces.push(Piece { file: format!("{:02}-{}.md", i + 1, if name.is_empty() { "bagian".into() } else { name }), title: title.to_string(), md });
    }
    (pieces, warnings)
}

// ---------------------------------------------------------------- publish

fn fnv(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Manifest {
    project_id: String,
    files: BTreeMap<String, String>,
}

fn manifest_path(book: &Path) -> PathBuf {
    book.join(".castudio").join("manifest.json")
}

fn read_manifest(book: &Path) -> Option<Manifest> {
    serde_json::from_str(&std::fs::read_to_string(manifest_path(book)).ok()?).ok()
}

fn next_number(books: &Path) -> u32 {
    std::fs::read_dir(books)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.split('-').next().and_then(|d| d.parse::<u32>().ok())))
        .max()
        .map(|n| n + 1)
        .unwrap_or(1)
}

/// Lines in the chapter files still marked for checking. The engine's `check` fails while any remain.
fn verification_hits(content: &Path) -> Vec<String> {
    let mut hits = vec![];
    let mut files: Vec<PathBuf> = std::fs::read_dir(content).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md")).collect();
    files.sort();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        for (n, line) in text.lines().enumerate() {
            if line.contains("[VERIFIKASI]") || line.contains("[VERIFY]") || line.contains("TODO") {
                let name = f.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                hits.push(format!("{name}:{}: {}", n + 1, line.trim().chars().take(100).collect::<String>()));
            }
        }
    }
    hits
}

#[derive(Debug, Serialize)]
pub struct PublishResult {
    pub slug: String,
    pub book_dir: String,
    pub created: bool,
    pub chapters: usize,
    pub files: Vec<String>,
    pub removed: Vec<String>,
    pub warnings: Vec<String>,
    pub verifikasi: Vec<String>,
}

fn managed_meta(base: &mut Map<String, Value>, m: &BookMeta, slug: &str, files: &[String], warnings: &mut Vec<String>) {
    let highlight = if !m.title_highlight.is_empty() && m.title.contains(&m.title_highlight) {
        m.title_highlight.clone()
    } else {
        if !m.title_highlight.is_empty() {
            warnings.push("frasa sorot tidak ada di judul, diabaikan".into());
        }
        String::new()
    };
    let file_slug: String = slug_of(&m.title).chars().take(30).collect();
    base.insert("slug".into(), json!(slug));
    base.insert("file_slug".into(), json!(file_slug.trim_matches('-')));
    base.insert("title".into(), json!(m.title));
    base.insert("title_highlight".into(), json!(highlight));
    base.insert("subtitle".into(), json!(m.subtitle));
    base.insert("kicker".into(), json!(m.kicker));
    base.insert("series".into(), json!(m.series));
    base.insert("author".into(), json!(m.author));
    base.insert("author_role".into(), json!(m.author_role));
    base.insert("edition".into(), json!(m.edition));
    base.insert("edition_short".into(), json!(m.edition_short));
    base.insert("year".into(), json!(m.year));
    base.insert("city".into(), json!(m.city));
    base.insert("contact".into(), json!(m.contact));
    base.insert("lang".into(), json!(m.lang));
    base.insert("chapters_full".into(), json!(files));
}

fn slug_of(s: &str) -> String {
    let v = slug(s);
    if v.is_empty() { "buku".into() } else { v }
}

/// Write the project's chapters into the ebooks repo as a fathbook book. Safe to repeat: the same
/// folder is updated. A file that was changed by hand since the last publish is kept unless `force`.
pub fn publish(project_id: &str, meta: BookMeta, force: bool) -> Result<PublishResult, StudioError> {
    let repo = repo_path()?;
    if meta.title.trim().is_empty() {
        return Err(StudioError::Validation("judul buku masih kosong".into()));
    }
    if meta.author.trim().is_empty() {
        return Err(StudioError::Validation("nama penulis masih kosong".into()));
    }
    let docs = chapters(project_id)?;
    if docs.is_empty() {
        return Err(StudioError::Validation("belum ada bab: buat bab dulu di E-Book Studio".into()));
    }
    let mut with_blocks = vec![];
    for d in docs {
        let b = document::get_blocks(&d.id)?;
        with_blocks.push((d, b));
    }
    let (pieces, warnings) = render_pieces(&with_blocks, &meta.lang);
    let remembered = get_setting(&book_key(project_id))?.filter(|s| !s.is_empty() && repo.join("books").join(s).is_dir());
    let result = write_book(&repo, project_id, remembered, &pieces, warnings, &meta, force)?;
    save_setting(&book_key(project_id), &result.slug)?;
    save_meta(project_id, &meta)?;
    Ok(result)
}

/// The file half of `publish`: choose the folder, guard hand edits, write chapters, manifest and `metadata.json`.
fn write_book(
    repo: &Path,
    project_id: &str,
    remembered: Option<String>,
    pieces: &[Piece],
    mut warnings: Vec<String>,
    meta: &BookMeta,
    force: bool,
) -> Result<PublishResult, StudioError> {
    // which folder: the one this project used before, else the next number
    let books = repo.join("books");
    std::fs::create_dir_all(&books)?;
    let created = remembered.is_none();
    let slug_name = match remembered {
        Some(s) => s,
        None => {
            let mut n = next_number(&books);
            loop {
                let candidate = format!("{n:02}-{}", slug_of(&meta.title));
                if !books.join(&candidate).exists() {
                    break candidate;
                }
                n += 1;
            }
        }
    };
    let book = books.join(&slug_name);
    let content = book.join("content");

    let old = if created {
        Manifest::default()
    } else {
        match read_manifest(&book) {
            Some(m) if m.project_id == project_id => m,
            _ => {
                return Err(StudioError::Validation(format!(
                    "folder books/{slug_name} sudah ada tetapi bukan dibuat oleh proyek ini: tidak ditimpa"
                )))
            }
        }
    };
    if !force {
        let edited: Vec<&String> = old
            .files
            .iter()
            .filter(|(f, h)| std::fs::read(content.join(f)).map(|b| fnv(&b) != **h).unwrap_or(false))
            .map(|(f, _)| f)
            .collect();
        if !edited.is_empty() {
            return Err(StudioError::Validation(format!(
                "file ini diedit manual di repositori sejak terakhir terbit: {}. Terbitkan dengan 'Timpa' bila perubahan itu boleh hilang",
                edited.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
            )));
        }
    }

    std::fs::create_dir_all(&content)?;
    std::fs::create_dir_all(book.join(".castudio"))?;
    let mut removed = vec![];
    let keep: Vec<&str> = pieces.iter().map(|p| p.file.as_str()).collect();
    for f in old.files.keys() {
        if !keep.contains(&f.as_str()) && std::fs::remove_file(content.join(f)).is_ok() {
            removed.push(f.clone());
        }
    }
    let mut manifest = Manifest { project_id: project_id.to_string(), files: BTreeMap::new() };
    for p in pieces {
        let text = p.md.replace("\r\n", "\n");
        std::fs::write(content.join(&p.file), &text)?;
        manifest.files.insert(p.file.clone(), fnv(text.as_bytes()));
    }

    // metadata.json: a new book starts from the engine template; an existing one keeps everything else
    let meta_path = book.join("metadata.json");
    let mut obj: Map<String, Value> = match std::fs::read_to_string(&meta_path).ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
        Some(Value::Object(o)) => o,
        _ => {
            let t = std::fs::read_to_string(engine_dir(repo).join("template").join("metadata.json"))?;
            let mut o = match serde_json::from_str::<Value>(&t)? {
                Value::Object(o) => o,
                _ => return Err(StudioError::Validation("template/metadata.json is not an object".into())),
            };
            // the template's examples must not end up on the cover or in the PDF
            o.remove("sample");
            o.remove("marketing");
            o.insert("bonus".into(), json!([]));
            o.insert("post_build".into(), json!([]));
            o.insert("copyright_notes".into(), json!([]));
            o.insert("cover".into(), json!({ "tags": meta.tags }));
            o
        }
    };
    let files: Vec<String> = pieces.iter().map(|p| p.file.clone()).collect();
    managed_meta(&mut obj, meta, &slug_name, &files, &mut warnings);
    std::fs::write(&meta_path, serde_json::to_string_pretty(&Value::Object(obj))? + "\n")?;
    std::fs::write(manifest_path(&book), serde_json::to_string_pretty(&manifest)?)?;

    let verifikasi = verification_hits(&content);
    Ok(PublishResult {
        slug: slug_name,
        book_dir: book.to_string_lossy().to_string(),
        created,
        chapters: pieces.len(),
        files,
        removed,
        warnings,
        verifikasi,
    })
}

// ---------------------------------------------------------------- build

#[derive(Debug, Serialize)]
pub struct OutputFile {
    pub label: String,
    pub path: String,
    pub modified: i64,
}

#[derive(Debug, Serialize)]
pub struct BuildResult {
    pub slug: String,
    /// the engine ran to the end (it may still have failed its quality check)
    pub finished: bool,
    /// exit code 0: built, and `check` passed
    pub passed: bool,
    pub exit_code: i32,
    pub timed_out: bool,
    pub log: String,
    pub log_path: String,
    pub outputs: Vec<OutputFile>,
    pub verifikasi: Vec<String>,
}

/// The book folder this project was published to, if any.
pub fn current_book(project_id: &str) -> Result<Option<String>, StudioError> {
    let Ok(repo) = repo_path() else { return Ok(None) };
    Ok(get_setting(&book_key(project_id))?.filter(|s| !s.is_empty() && repo.join("books").join(s).is_dir()))
}

pub fn outputs(book: &Path) -> Vec<OutputFile> {
    let file_slug = std::fs::read_to_string(book.join("metadata.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|m| m.get("file_slug").and_then(|v| v.as_str().map(String::from)))
        .unwrap_or_default();
    let dist = book.join("dist");
    let mut v = vec![];
    for (label, name) in [
        ("PDF edisi lengkap", format!("{file_slug}-edisi-lengkap.pdf")),
        ("PDF sample gratis", format!("{file_slug}-sample-gratis.pdf")),
        ("DOCX", format!("{file_slug}-edisi-lengkap.docx")),
        ("Cover (PNG)", "cover.png".to_string()),
    ] {
        let p = dist.join(&name);
        if let Ok(md) = std::fs::metadata(&p) {
            let modified = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            v.push(OutputFile { label: label.into(), path: p.to_string_lossy().to_string(), modified });
        }
    }
    v
}

/// Run the engine on the published book. Blocks until it finishes (a few minutes at most).
pub fn build(project_id: &str, targets: Option<Vec<String>>) -> Result<BuildResult, StudioError> {
    let s = get_settings()?;
    let repo = repo_path()?;
    let slug_name = current_book(project_id)?.ok_or_else(|| StudioError::Validation("buku belum diterbitkan ke repositori: klik Terbitkan dulu".into()))?;
    let book = repo.join("books").join(&slug_name);
    let targets: Vec<String> = match targets {
        Some(t) if !t.is_empty() => t,
        _ => DEFAULT_TARGETS.iter().map(|s| s.to_string()).collect(),
    };
    if let Some(bad) = targets.iter().find(|t| !TARGETS.contains(&t.as_str())) {
        return Err(StudioError::Validation(format!("unknown build target '{bad}' (use: {})", TARGETS.join(", "))));
    }
    let missing: Vec<String> = doctor().into_iter().filter(|c| !c.ok).map(|c| format!("{} ({})", c.name, c.detail)).collect();
    if !missing.is_empty() {
        return Err(StudioError::Media(format!("alat belum lengkap: {}", missing.join("; "))));
    }
    let (py, pre) = python_cmd(&s)?;

    std::fs::create_dir_all(book.join(".castudio"))?;
    let log_path = book.join(".castudio").join("build.log");
    let log_file = std::fs::File::create(&log_path)?;
    let mut c = cmd(&py);
    c.args(&pre)
        .args(["-X", "utf8"])
        .arg(engine_dir(&repo).join("build.py"))
        .arg(format!("books/{slug_name}"))
        .args(&targets)
        .current_dir(&repo)
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file.try_clone()?))
        .stderr(Stdio::from(log_file));
    if !s.chrome.trim().is_empty() {
        c.env("FATHBOOK_CHROME", s.chrome.trim());
    }
    let mut child = c.spawn().map_err(|e| StudioError::Media(format!("cannot start python: {e}")))?;
    let started = Instant::now();
    let (status, timed_out) = loop {
        if let Some(st) = child.try_wait()? {
            break (Some(st), false);
        }
        if started.elapsed() > BUILD_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            break (None, true);
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let log_all = std::fs::read_to_string(&log_path).unwrap_or_default();
    let lines: Vec<&str> = log_all.lines().collect();
    let log = lines[lines.len().saturating_sub(200)..].join("\n");
    let exit_code = status.and_then(|s| s.code()).unwrap_or(-1);
    Ok(BuildResult {
        slug: slug_name,
        finished: !timed_out,
        passed: exit_code == 0 && !timed_out,
        exit_code,
        timed_out,
        log,
        log_path: log_path.to_string_lossy().to_string(),
        outputs: outputs(&book),
        verifikasi: verification_hits(&book.join("content")),
    })
}

/// True when `p` is inside the ebooks repository (what the UI may open).
pub fn inside_repo(p: &Path) -> bool {
    repo_path().map(|r| p.starts_with(&r)).unwrap_or(false)
}

// ---------------------------------------------------------------- import (fathbook -> CAStudio)

#[derive(Debug, Serialize)]
pub struct BookInfo {
    pub slug: String,
    pub title: String,
    pub files: usize,
    /// made by CAStudio (has a manifest)
    pub managed: bool,
}

pub fn list_books() -> Result<Vec<BookInfo>, StudioError> {
    let repo = repo_path()?;
    let mut v = vec![];
    for e in std::fs::read_dir(repo.join("books"))?.flatten() {
        let p = e.path();
        let Ok(text) = std::fs::read_to_string(p.join("metadata.json")) else { continue };
        let Ok(m) = serde_json::from_str::<Value>(&text) else { continue };
        v.push(BookInfo {
            slug: e.file_name().to_string_lossy().to_string(),
            title: m.get("title").and_then(|t| t.as_str()).unwrap_or("?").to_string(),
            files: m.get("chapters_full").and_then(|c| c.as_array()).map(|a| a.len()).unwrap_or(0),
            managed: read_manifest(&p).is_some(),
        });
    }
    v.sort_by(|a, b| a.slug.cmp(&b.slug));
    Ok(v)
}

fn new_block(kind: &str, content: String, meta: String) -> Block {
    Block { id: String::new(), document_id: String::new(), parent_id: None, block_type: kind.into(), position: 0, content, meta, updated_at: 0 }
}

fn is_list(chunk: &str) -> bool {
    static LI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:[-*+]|\d+[.)])\s+").unwrap());
    chunk.lines().all(|l| LI.is_match(l) || l.starts_with("  ") || l.trim().is_empty())
}

/// fathbook markdown to blocks: headings, callouts (`> [!TIP]`), quotes, code and paragraphs/lists.
pub fn markdown_to_blocks(md: &str) -> Vec<Block> {
    let mut blocks = vec![];
    let lines: Vec<&str> = md.lines().collect();
    let mut i = 0;
    let mut para: Vec<&str> = vec![];
    let flush = |para: &mut Vec<&str>, blocks: &mut Vec<Block>| {
        if !para.is_empty() {
            let text = para.join("\n");
            let kind = if is_list(&text) { "list" } else { "paragraph" };
            blocks.push(new_block(kind, text, "{}".into()));
            para.clear();
        }
    };
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            flush(&mut para, &mut blocks);
            let fence = &t[..3];
            let lang = t[3..].trim().to_string();
            let mut body = vec![];
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                body.push(lines[i]);
                i += 1;
            }
            i += 1;
            let meta = if lang.is_empty() { "{}".to_string() } else { json!({ "lang": lang }).to_string() };
            blocks.push(new_block("code", body.join("\n"), meta));
            continue;
        }
        if let Some(c) = ATX.captures(line) {
            flush(&mut para, &mut blocks);
            let level = c[1].len().saturating_sub(1).clamp(1, 6);
            blocks.push(new_block("heading", c[2].trim().to_string(), level.to_string()));
            i += 1;
            continue;
        }
        if line.starts_with('>') {
            flush(&mut para, &mut blocks);
            let mut q = vec![];
            while i < lines.len() && lines[i].starts_with('>') {
                q.push(lines[i]);
                i += 1;
            }
            let strip = |l: &str| l.strip_prefix("> ").or_else(|| l.strip_prefix('>')).unwrap_or(l).to_string();
            if let Some(c) = CALLOUT_MD.captures(q[0]) {
                let kind = c[1].to_string();
                let mut parts = vec![];
                if !c[2].trim().is_empty() {
                    parts.push(c[2].trim().to_string());
                }
                parts.extend(q[1..].iter().map(|l| strip(l)));
                let body = parts.join("\n");
                let body = if kind == "NOTE" { body } else { format!("{kind}: {body}") };
                blocks.push(new_block("callout", body, "{}".into()));
            } else {
                blocks.push(new_block("quote", q.iter().map(|l| strip(l)).collect::<Vec<_>>().join("\n"), "{}".into()));
            }
            continue;
        }
        if line.trim().is_empty() {
            flush(&mut para, &mut blocks);
        } else {
            para.push(line);
        }
        i += 1;
    }
    flush(&mut para, &mut blocks);
    blocks
}

/// Split one chapter file into (heading, body) units at `# ` and `## Bab N:` lines.
fn split_units(md: &str) -> Vec<(String, String)> {
    static UNIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:#\s+(.+)|##\s+((?:Bab|Chapter)\s+\d+\s*:.*))$").unwrap());
    let mut units: Vec<(String, Vec<&str>)> = vec![];
    let mut fenced = false;
    for line in md.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced {
            if let Some(c) = UNIT.captures(line) {
                units.push((c.get(1).or(c.get(2)).map(|m| m.as_str().trim().to_string()).unwrap_or_default(), vec![]));
                continue;
            }
        }
        if let Some(u) = units.last_mut() {
            u.1.push(line);
        }
    }
    units.into_iter().map(|(h, b)| (h, b.join("\n"))).collect()
}

/// Bring a book from the repo into the project as chapters (new documents; nothing is overwritten).
pub fn import_book(project_id: &str, slug_name: &str) -> Result<Vec<Document>, StudioError> {
    if slug_name.is_empty() || slug_name.contains(['/', '\\']) || slug_name.contains("..") {
        return Err(StudioError::Validation(format!("invalid book folder '{slug_name}'")));
    }
    let repo = repo_path()?;
    let book = repo.join("books").join(slug_name);
    let meta: Value = serde_json::from_str(&std::fs::read_to_string(book.join("metadata.json")).map_err(|_| StudioError::NotFound(format!("book {slug_name}")))?)?;
    let files: Vec<String> = meta.get("chapters_full").and_then(|c| serde_json::from_value(c.clone()).ok()).unwrap_or_default();
    if files.is_empty() {
        return Err(StudioError::Validation("metadata.json has no chapters_full".into()));
    }
    let mut next = chapters(project_id)?.iter().filter_map(order_of).max().map(|n| n + 1).unwrap_or(0);
    let mut out = vec![];
    for f in files {
        if f.contains("..") || f.contains(['/', '\\']) {
            continue;
        }
        let text = std::fs::read_to_string(book.join("content").join(&f))?;
        for (title, body) in split_units(&text) {
            let doc = document::create_document(CreateDocumentInput {
                project_id: project_id.to_string(),
                parent_id: None,
                title,
                doc_type: "ebook".into(),
                initial_content: None,
            })?;
            let blocks = markdown_to_blocks(&body);
            if !blocks.is_empty() {
                document::save_blocks(&doc.id, blocks.into_iter().map(|mut b| { b.document_id = doc.id.clone(); b }).collect())?;
            }
            set_order(&doc, next)?;
            next += 1;
            out.push(document::get_document(&doc.id)?);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(title: &str) -> Document {
        Document { id: title.into(), project_id: "p".into(), parent_id: None, title: title.into(), doc_type: "ebook".into(), status: "draft".into(), word_count: 0, meta: "{}".into(), created_at: 0, updated_at: 0 }
    }
    fn blk(kind: &str, content: &str, meta: &str) -> Block {
        new_block(kind, content.into(), meta.into())
    }

    #[test]
    fn classifies_titles() {
        assert_eq!(kind_of("Bagian 1: Dasar"), Kind::Part);
        assert_eq!(kind_of("Part 2 - Practice"), Kind::Part);
        assert_eq!(kind_of("Prakata — Judul Buku"), Kind::Special);
        assert_eq!(kind_of("Tentang Penulis"), Kind::Special);
        assert_eq!(kind_of("Bab 3: Rust"), Kind::Chapter);
        assert_eq!(kind_of("Pendahuluan"), Kind::Chapter);
    }

    #[test]
    fn headings_in_text_move_below_the_chapter_level_but_code_is_left_alone() {
        let t = "# Besar\ntext\n## Sedang\n```\n# komentar shell\n```\n#### Dalam";
        let d = demote_headings(t);
        assert_eq!(d, "### Besar\ntext\n### Sedang\n```\n# komentar shell\n```\n##### Dalam");
    }

    #[test]
    fn numbers_chapters_and_parts_in_order() {
        let docs = vec![
            (doc("Prakata"), vec![blk("paragraph", "Halo.", "{}")]),
            (doc("Bagian 7: Dasar"), vec![]),
            (doc("Bab 9: Awal"), vec![blk("heading", "Awal", "1"), blk("paragraph", "Isi bab.", "{}"), blk("heading", "Sub", "2")]),
            (doc("Lanjut"), vec![blk("paragraph", "Isi.", "{}")]),
            (doc("Bab 2"), vec![]),
        ];
        let (p, w) = render_pieces(&docs, "id");
        assert_eq!(p[0].md, "# Prakata\n\nHalo.\n");
        assert_eq!(p[1].md, "# Bagian 1: Dasar\n");
        // the repeated chapter title is dropped, the sub-heading becomes ###
        assert_eq!(p[2].md, "## Bab 1: Awal\n\nIsi bab.\n\n### Sub\n");
        assert_eq!(p[3].md, "## Bab 2: Lanjut\n\nIsi.\n");
        assert_eq!(p[4].md, "## Bab 3: Tanpa Judul\n");
        assert_eq!(p[2].file, "03-awal.md");
        assert!(w.iter().any(|x| x.contains("tidak punya judul")));
        let (en, _) = render_pieces(&docs[2..3], "en");
        assert!(en[0].md.starts_with("## Chapter 1: Awal"));
    }

    #[test]
    fn blocks_become_engine_markdown() {
        let mut w = vec![];
        let md = blocks_to_book_md(
            &[
                blk("callout", "TIP: pakai tmux.", "{}"),
                blk("callout", "Catatan biasa", "{}"),
                blk("quote", "satu\ndua", "{}"),
                blk("code", "echo ok", r#"{"lang":"bash"}"#),
                blk("code", "pakai ``` di dalam", "{}"),
                blk("slide_break", "", "{}"),
                blk("button", "Beli", "{}"),
                blk("image", "kosong.png", "{}"),
            ],
            &[],
            &mut w,
            "x",
        );
        assert!(md.contains("> [!TIP]\n> pakai tmux."));
        assert!(md.contains("> [!NOTE]\n> Catatan biasa"));
        assert!(md.contains("> satu\n> dua"));
        assert!(md.contains("```bash\necho ok\n```"));
        assert!(md.contains("````\npakai ``` di dalam\n````"));
        assert!(!md.contains("Beli"));
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn markdown_round_trips_through_blocks() {
        let src = "Paragraf satu\nlanjut.\n\n### Sub\n\n- a\n- b\n\n> [!WARNING] Hati-hati\n> isi\n\n> kutipan\n\n```bash\nls\n```\n";
        let blocks = markdown_to_blocks(src);
        let kinds: Vec<&str> = blocks.iter().map(|b| b.block_type.as_str()).collect();
        assert_eq!(kinds, ["paragraph", "heading", "list", "callout", "quote", "code"]);
        assert_eq!(blocks[1].meta, "2");
        assert_eq!(blocks[3].content, "WARNING: Hati-hati\nisi");
        let mut w = vec![];
        let back = blocks_to_book_md(&blocks, &[], &mut w, "x");
        assert!(back.contains("### Sub"));
        assert!(back.contains("> [!WARNING]\n> Hati-hati\n> isi"));
        assert!(back.contains("```bash\nls\n```"));
    }

    #[test]
    fn splits_a_file_into_chapters() {
        let u = split_units("# Prakata — X\n\nHalo\n\n# Bagian 1: Dasar\n\n## Bab 1: Awal\n\nIsi\n```\n# bukan judul\n```\n## Bab 2: Lanjut\n\nLagi\n");
        let heads: Vec<&str> = u.iter().map(|(h, _)| h.as_str()).collect();
        assert_eq!(heads, ["Prakata — X", "Bagian 1: Dasar", "Bab 1: Awal", "Bab 2: Lanjut"]);
        assert!(u[2].1.contains("# bukan judul"));
    }

    #[test]
    fn hash_and_slug_are_stable() {
        assert_eq!(fnv(b""), "cbf29ce484222325");
        assert_ne!(fnv(b"a"), fnv(b"b"));
        assert_eq!(slug("Down, Not Out!"), "down-not-out");
        assert_eq!(slug_of("???"), "buku");
    }

    fn temp_repo(name: &str) -> PathBuf {
        let repo = std::env::temp_dir().join(format!("castudio-{name}-{}", std::process::id()));
        let tpl = engine_dir(&repo).join("template");
        std::fs::create_dir_all(&tpl).unwrap();
        std::fs::write(
            tpl.join("metadata.json"),
            r#"{"engine":"fathforce-a5","slug":"NN","title":"Judul Buku yang Menjual","cover":{"alert":{"title":"x"},"tags":["Topik 1"]},
               "copyright_notes":["Catatan"],"chapters_full":["00-prakata.md"],"sample":{"include":["00-prakata.md"]},
               "marketing":{"problems":[["Masalah 1."]]},"forbidden_strings":["TODO","[VERIFIKASI]"],"series":"S"}"#,
        )
        .unwrap();
        std::fs::create_dir_all(repo.join("books").join("13-lama")).unwrap();
        repo
    }

    fn sample_pieces(second: &str) -> Vec<Piece> {
        vec![
            Piece { file: "01-prakata.md".into(), title: "Prakata".into(), md: "# Prakata\n\nHalo.\n".into() },
            Piece { file: "02-awal.md".into(), title: "Awal".into(), md: format!("## Bab 1: Awal\n\n{second}\n") },
        ]
    }

    fn book_meta() -> BookMeta {
        BookMeta { title: "Down, Not Out".into(), title_highlight: "Not Out".into(), author: "Penulis".into(), tags: vec!["Satu".into()], ..BookMeta::default() }
    }

    #[test]
    fn writes_a_book_from_the_template_without_its_placeholders() {
        let repo = temp_repo("write");
        let r = write_book(&repo, "p1", None, &sample_pieces("Isi."), vec![], &book_meta(), false).unwrap();
        assert_eq!(r.slug, "14-down-not-out");
        assert!(r.created);
        let m: Value = serde_json::from_str(&std::fs::read_to_string(repo.join("books/14-down-not-out/metadata.json")).unwrap()).unwrap();
        assert_eq!(m["title"], "Down, Not Out");
        assert_eq!(m["title_highlight"], "Not Out");
        assert_eq!(m["file_slug"], "down-not-out");
        assert_eq!(m["chapters_full"], json!(["01-prakata.md", "02-awal.md"]));
        assert_eq!(m["cover"], json!({ "tags": ["Satu"] }));
        assert!(m.get("sample").is_none() && m.get("marketing").is_none());
        assert_eq!(m["copyright_notes"], json!([]));
        assert_eq!(m["series"], "");
        assert_eq!(std::fs::read_to_string(repo.join("books/14-down-not-out/content/02-awal.md")).unwrap(), "## Bab 1: Awal\n\nIsi.\n");
        std::fs::remove_dir_all(&repo).ok();
    }

    #[test]
    fn a_republish_keeps_hand_edits_unless_forced_and_never_touches_foreign_folders() {
        let repo = temp_repo("guard");
        let first = write_book(&repo, "p1", None, &sample_pieces("Isi."), vec![], &book_meta(), false).unwrap();
        let book = repo.join("books").join(&first.slug);

        // untouched files are simply updated, and a chapter that is gone is removed
        let again = write_book(&repo, "p1", Some(first.slug.clone()), &sample_pieces("Isi baru.")[1..].to_vec(), vec![], &book_meta(), false).unwrap();
        assert!(!again.created);
        assert_eq!(again.removed, ["01-prakata.md"]);
        assert!(!book.join("content/01-prakata.md").exists());

        // a hand edit in the repo is protected
        std::fs::write(book.join("content/02-awal.md"), "## Bab 1: Awal\n\nDiedit tangan.\n").unwrap();
        let err = write_book(&repo, "p1", Some(first.slug.clone()), &sample_pieces("Isi lagi.")[1..].to_vec(), vec![], &book_meta(), false).unwrap_err();
        assert!(err.to_string().contains("diedit manual"), "{err}");
        assert!(std::fs::read_to_string(book.join("content/02-awal.md")).unwrap().contains("Diedit tangan"));
        write_book(&repo, "p1", Some(first.slug.clone()), &sample_pieces("Isi lagi.")[1..].to_vec(), vec![], &book_meta(), true).unwrap();
        assert!(std::fs::read_to_string(book.join("content/02-awal.md")).unwrap().contains("Isi lagi"));

        // another project's book, and a folder CAStudio did not make, are refused
        assert!(write_book(&repo, "p2", Some(first.slug.clone()), &sample_pieces("x")[1..].to_vec(), vec![], &book_meta(), true).is_err());
        assert!(write_book(&repo, "p1", Some("13-lama".into()), &sample_pieces("x"), vec![], &book_meta(), true).is_err());
        std::fs::remove_dir_all(&repo).ok();
    }

    /// Manual end-to-end helper: `CASTUDIO_E2E_REPO=<scratch repo with the engine> cargo test e2e -- --ignored`
    /// writes a realistic book there; then run the engine on it (see the build command in `build`).
    #[test]
    #[ignore]
    fn e2e_write_sample_book() {
        let repo = PathBuf::from(std::env::var("CASTUDIO_E2E_REPO").expect("set CASTUDIO_E2E_REPO"));
        let docs = vec![
            (doc("Prakata"), vec![blk("paragraph", "Buku ini lahir dari satu malam yang panjang.", "{}")]),
            (doc("Bagian 1: Fondasi"), vec![]),
            (doc("Bab 1: Mulai dari Nol"), vec![
                blk("heading", "Mulai dari Nol", "1"),
                blk("paragraph", "Paragraf pembuka dengan **tebal** dan `kode`.\n\nParagraf kedua.", "{}"),
                blk("heading", "Langkah awal", "2"),
                blk("list", "- satu\n- dua\n- tiga", "{}"),
                blk("callout", "TIP: simpan catatan setiap hari.", "{}"),
                blk("code", "cargo new buku\ncd buku", r#"{"lang":"bash"}"#),
                blk("quote", "Mulai saja dulu.", "{}"),
            ]),
            (doc("Bab 2: Konsistensi"), vec![
                blk("paragraph", "Isi bab dua.", "{}"),
                blk("callout", "WARNING: jangan menunda.", "{}"),
            ]),
            (doc("Penutup"), vec![blk("paragraph", "Terima kasih sudah membaca.", "{}")]),
        ];
        let (pieces, w) = render_pieces(&docs, "id");
        assert!(w.is_empty(), "{w:?}");
        let meta = BookMeta { title: "Uji Jembatan CAStudio".into(), title_highlight: "CAStudio".into(), subtitle: "Buku uji untuk jembatan fathbook".into(), author: "Penulis Uji".into(), author_role: "Penulis".into(), series: "Seri Uji".into(), tags: vec!["Uji".into(), "Jembatan".into()], ..BookMeta::default() };
        let r = write_book(&repo, "e2e", None, &pieces, vec![], &meta, false).unwrap();
        println!("SLUG={}", r.slug);
    }

    /// Manual: `cargo test e2e_doctor -- --ignored --nocapture` prints what this machine has (reads settings only).
    #[test]
    #[ignore]
    fn e2e_doctor() {
        for c in doctor() {
            println!("{} {:<16} {}", if c.ok { "OK " } else { "ERR" }, c.name, c.detail);
        }
    }

    #[test]
    fn next_book_number_follows_the_repo() {
        let dir = std::env::temp_dir().join(format!("castudio-books-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("12-satu")).unwrap();
        std::fs::create_dir_all(dir.join("13-dua")).unwrap();
        std::fs::create_dir_all(dir.join("NN-slug")).unwrap();
        assert_eq!(next_number(&dir), 14);
        std::fs::remove_dir_all(&dir).ok();
    }
}
