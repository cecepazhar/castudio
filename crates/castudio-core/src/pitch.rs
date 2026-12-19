//! Pitch decks, proposals and SPK (contracts) as branded documents that are cloned and modified.
//!
//! The model: the user's own branding (`DocBrand`: colours, fonts, logo, contact, signer) is kept once, and a
//! few *master* documents are made once (`starter`, then edited like any document). Every later deck or proposal
//! is a clone of a master (`clone_doc`): `{{variables}}` are filled in, and the AI may adapt the wording to a
//! brief. Rendering (`render_html`, `export_pdf`) always applies the current brand, so a rebrand reaches every
//! document.
//!
//! * `pitchdeck`: 16:9 slides; a `slide_break` block starts a new slide, the first slide is the cover.
//! * `proposal`: an A4 document with a cover page; a `slide_break` is a page break.
//! * `spk`: an A4 contract without a cover.
use crate::ai::{generate_completion, GenerateAiRequest};
use crate::document::{
    create_document, find_placeholders, get_blocks, get_document, list_documents, save_blocks, update_document, Block,
    CreateDocumentInput, Document, UpdateDocumentInput,
};
use crate::error::StudioError;
use crate::paths;
use crate::prefs::{get_setting, save_setting};
use crate::project::get_project;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const KINDS: [&str; 3] = ["pitchdeck", "proposal", "spk"];

/// Names the brand fills in by itself; everything else in `{{ }}` is asked for when a master is cloned.
pub const BUILTIN_VARS: [&str; 10] = ["brand", "tagline", "email", "phone", "website", "address", "signer", "signer_title", "tanggal", "kontak"];

static VAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{\s*([A-Za-z0-9_]+)\s*\}\}").unwrap());
static COLOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$").unwrap());
static FONT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9 _-]{1,60}$").unwrap());
static BOLD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*\*(.+?)\*\*").unwrap());
static ITALIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\*(.+?)\*").unwrap());
static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"`(.+?)`").unwrap());
static FILL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[ISI:\s*([^\]]*)\]").unwrap());
static LIST_MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(?:[-*+]|\d+[.)])\s+").unwrap());

fn check_kind(kind: &str) -> Result<(), StudioError> {
    if KINDS.contains(&kind) {
        Ok(())
    } else {
        Err(StudioError::Validation(format!("unknown document kind '{kind}' (use pitchdeck, proposal or spk)")))
    }
}

// ---------- brand ----------

/// The user's own identity for decks and proposals. One global brand, optionally overridden per project.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DocBrand {
    pub name: String,
    pub tagline: String,
    pub logo_path: String,
    pub color_primary: String,
    pub color_accent: String,
    pub color_ink: String,
    pub color_bg: String,
    pub font_heading: String,
    pub font_body: String,
    pub email: String,
    pub phone: String,
    pub website: String,
    pub address: String,
    pub signer: String,
    pub signer_title: String,
    pub footer: String,
}

impl Default for DocBrand {
    fn default() -> Self {
        Self {
            name: String::new(),
            tagline: String::new(),
            logo_path: String::new(),
            color_primary: "#5b21b6".into(),
            color_accent: "#10b981".into(),
            color_ink: "#111827".into(),
            color_bg: "#ffffff".into(),
            font_heading: "Segoe UI".into(),
            font_body: "Segoe UI".into(),
            email: String::new(),
            phone: String::new(),
            website: String::new(),
            address: String::new(),
            signer: String::new(),
            signer_title: String::new(),
            footer: String::new(),
        }
    }
}

impl DocBrand {
    /// Colours and fonts end up inside CSS, so only plain values are accepted.
    pub fn validate(&self) -> Result<(), StudioError> {
        for (label, c) in [("primary", &self.color_primary), ("accent", &self.color_accent), ("ink", &self.color_ink), ("background", &self.color_bg)] {
            if !COLOR.is_match(c.trim()) {
                return Err(StudioError::Validation(format!("the {label} colour '{c}' is not a hex colour like #5b21b6")));
            }
        }
        for (label, f) in [("heading", &self.font_heading), ("body", &self.font_body)] {
            if !FONT.is_match(f.trim()) {
                return Err(StudioError::Validation(format!("the {label} font '{f}' may only have letters, digits, spaces, - and _")));
            }
        }
        Ok(())
    }

    fn contact(&self) -> String {
        [&self.email, &self.phone, &self.website].iter().filter(|s| !s.trim().is_empty()).map(|s| s.trim().to_string()).collect::<Vec<_>>().join(" · ")
    }
}

fn brand_key(project_id: Option<&str>) -> String {
    match project_id.filter(|p| !p.is_empty()) {
        Some(p) => format!("docbrand:{p}"),
        None => "docbrand".into(),
    }
}

/// The brand of a project, else the global one, else defaults named after the project.
pub fn get_brand(project_id: Option<&str>) -> Result<DocBrand, StudioError> {
    for key in [brand_key(project_id), brand_key(None)] {
        if let Some(s) = get_setting(&key)?
            && let Ok(b) = serde_json::from_str::<DocBrand>(&s)
        {
            return Ok(b);
        }
    }
    let mut b = DocBrand::default();
    if let Some(p) = project_id.and_then(|p| get_project(p).ok()) {
        b.name = p.title;
    }
    Ok(b)
}

pub fn save_brand(project_id: Option<&str>, brand: &DocBrand) -> Result<(), StudioError> {
    brand.validate()?;
    save_setting(&brand_key(project_id), &serde_json::to_string(brand)?)
}

// ---------- documents: list, masters, clone ----------

fn meta_of(doc: &Document) -> Value {
    serde_json::from_str(&doc.meta).ok().filter(Value::is_object).unwrap_or_else(|| json!({}))
}

fn is_template(doc: &Document) -> bool {
    meta_of(doc).get("template").and_then(Value::as_bool).unwrap_or(false)
}

#[derive(Debug, Clone, Serialize)]
pub struct DocInfo {
    pub id: String,
    pub title: String,
    pub doc_type: String,
    pub template: bool,
    pub cloned_from: Option<String>,
    pub cloned_from_title: Option<String>,
    /// slides of a deck, sections of a proposal
    pub units: usize,
    pub word_count: i64,
    pub updated_at: i64,
}

/// Slides: the blocks between `slide_break`s (empty runs dropped).
fn segments(blocks: &[Block]) -> Vec<Vec<&Block>> {
    let mut out: Vec<Vec<&Block>> = vec![vec![]];
    for b in blocks {
        if b.block_type == "slide_break" {
            out.push(vec![]);
        } else {
            out.last_mut().unwrap().push(b);
        }
    }
    out.retain(|s| !s.is_empty());
    out
}

fn units_of(kind: &str, blocks: &[Block]) -> usize {
    if kind == "pitchdeck" {
        segments(blocks).len()
    } else {
        blocks.iter().filter(|b| b.block_type == "heading" && b.meta.trim() != "1").count()
    }
}

/// Masters first, then the rest, newest first.
pub fn list(project_id: &str, kind: &str) -> Result<Vec<DocInfo>, StudioError> {
    check_kind(kind)?;
    let mut out = vec![];
    for d in list_documents(project_id)?.into_iter().filter(|d| d.doc_type == kind) {
        let meta = meta_of(&d);
        let blocks = get_blocks(&d.id).unwrap_or_default();
        out.push(DocInfo {
            template: is_template(&d),
            cloned_from: meta.get("cloned_from").and_then(Value::as_str).map(String::from),
            cloned_from_title: meta.get("cloned_from_title").and_then(Value::as_str).map(String::from),
            units: units_of(kind, &blocks),
            id: d.id,
            title: d.title,
            doc_type: d.doc_type,
            word_count: d.word_count,
            updated_at: d.updated_at,
        });
    }
    out.sort_by(|a, b| b.template.cmp(&a.template).then(b.updated_at.cmp(&a.updated_at)));
    Ok(out)
}

fn set_meta(doc: &Document, edit: impl FnOnce(&mut serde_json::Map<String, Value>)) -> Result<Document, StudioError> {
    let mut meta = meta_of(doc);
    edit(meta.as_object_mut().unwrap());
    update_document(&doc.id, UpdateDocumentInput { title: None, doc_type: None, status: None, meta: Some(meta.to_string()) })
}

pub fn set_template(doc_id: &str, template: bool) -> Result<Document, StudioError> {
    let doc = get_document(doc_id)?;
    check_kind(&doc.doc_type)?;
    set_meta(&doc, |m| {
        m.insert("template".into(), json!(template));
    })
}

fn new_block(kind: &str, content: &str, meta: &str) -> Block {
    Block { id: String::new(), document_id: String::new(), parent_id: None, block_type: kind.into(), position: 0, content: content.into(), meta: meta.into(), updated_at: 0 }
}

/// A tiny outline language for the starter masters: `# `/`## `/`### ` headings, `- ` list lines (grouped),
/// `> ` quote, `!stat `, `!note `, `---` a slide/page break; any other line is a paragraph.
fn parse_outline(src: &str) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    let mut list: Vec<String> = vec![];
    let flush = |list: &mut Vec<String>, out: &mut Vec<Block>| {
        if !list.is_empty() {
            out.push(new_block("list", &list.join("\n"), "{}"));
            list.clear();
        }
    };
    for line in src.lines() {
        let t = line.trim();
        if let Some(item) = t.strip_prefix("- ") {
            list.push(format!("- {item}"));
            continue;
        }
        flush(&mut list, &mut out);
        if t.is_empty() {
            continue;
        }
        if t == "---" {
            out.push(new_block("slide_break", "", "{}"));
        } else if let Some(h) = t.strip_prefix("### ") {
            out.push(new_block("heading", h, "3"));
        } else if let Some(h) = t.strip_prefix("## ") {
            out.push(new_block("heading", h, "2"));
        } else if let Some(h) = t.strip_prefix("# ") {
            out.push(new_block("heading", h, "1"));
        } else if let Some(q) = t.strip_prefix("> ") {
            out.push(new_block("quote", q, "{}"));
        } else if let Some(s) = t.strip_prefix("!stat ") {
            out.push(new_block("stat", s, "{}"));
        } else if let Some(s) = t.strip_prefix("!note ") {
            out.push(new_block("callout", s, "{}"));
        } else {
            out.push(new_block("paragraph", t, "{}"));
        }
    }
    flush(&mut list, &mut out);
    out
}

const DECK_STARTER: &str = "\
# {{produk}}
{{tagline}}
Pitch deck · {{klien}} · {{tanggal}}
---
## Masalah
[ISI: siapa yang mengalami masalah ini dan seberapa sakit]
- [ISI: dampak nyata 1]
- [ISI: dampak nyata 2]
---
## Solusi
[ISI: satu kalimat: apa yang {{produk}} lakukan dan untuk siapa]
- [ISI: manfaat utama 1]
- [ISI: manfaat utama 2]
---
## Produk
[ISI: bagaimana produk bekerja, atau tempel tangkapan layar]
---
## Pasar
!stat [ISI: ukuran pasar]
[ISI: sumber angka dan siapa target awal]
---
## Model bisnis
[ISI: dari mana uang datang dan harganya]
---
## Keunggulan
- [ISI: yang sulit ditiru pesaing]
---
## Traksi
!stat [ISI: capaian terkuat]
[ISI: milestone yang sudah dicapai]
---
## Tim
{{signer}} · {{signer_title}}
[ISI: anggota tim dan pengalaman relevan]
---
## Langkah berikutnya
[ISI: apa yang diminta dari {{klien}}]
{{kontak}}
";

const PROPOSAL_STARTER: &str = "\
## Ringkasan eksekutif
[ISI: satu paragraf: kebutuhan {{klien}}, solusi, hasil yang dijanjikan]
## Pemahaman kebutuhan
[ISI: situasi dan tujuan {{klien}} dengan bahasa mereka sendiri]
## Solusi yang ditawarkan
[ISI: pendekatan dan alasan memilihnya]
## Ruang lingkup pekerjaan
- [ISI: pekerjaan 1]
- [ISI: pekerjaan 2]
## Linimasa
[ISI: tahap, durasi, dan keluaran tiap tahap]
## Investasi
!stat [ISI: total biaya]
[ISI: rincian dan termin pembayaran]
## Syarat dan ketentuan
[ISI: masa berlaku penawaran, revisi, kepemilikan hasil]
## Langkah berikutnya
Untuk melanjutkan, hubungi {{signer}}, {{signer_title}}.
{{kontak}}
";

const SPK_STARTER: &str = "\
# Surat Perjanjian Kerja
!note Draf awal. Tinjau bersama ahli hukum sebelum ditandatangani.
Pada {{tanggal}}, yang bertanda tangan di bawah ini:
- Pihak Pertama (Penyedia): {{signer}}, {{signer_title}} {{brand}}, {{address}}
- Pihak Kedua (Klien): {{klien}}, diwakili oleh [ISI: nama dan jabatan perwakilan]
## Pasal 1. Ruang lingkup
[ISI: pekerjaan yang diserahkan, sama dengan proposal]
## Pasal 2. Nilai kontrak dan pembayaran
[ISI: nilai kontrak dan termin pembayaran]
## Pasal 3. Jangka waktu
[ISI: tanggal mulai dan selesai, tahap penyerahan]
## Pasal 4. Hak cipta
[ISI: kapan hasil pekerjaan menjadi milik Pihak Kedua]
## Pasal 5. Garansi
[ISI: masa garansi dan cakupan perbaikan]
## Pasal 6. Kerahasiaan
Kedua pihak menjaga kerahasiaan informasi yang diterima selama pekerjaan dan setelahnya, [ISI: lama kewajiban].
## Pasal 7. Pengakhiran
[ISI: syarat pengakhiran dan pembayaran pekerjaan yang sudah selesai]
## Pasal 8. Penyelesaian perselisihan
[ISI: musyawarah, lalu forum dan domisili hukum]
## Penutup
Perjanjian ini dibuat rangkap dua dan ditandatangani kedua pihak.
Pihak Pertama: {{signer}}
Pihak Kedua: {{klien}}
";

/// A starter master (marked as a template) with brand-aware placeholders to edit.
pub fn starter(project_id: &str, kind: &str, title: &str) -> Result<Document, StudioError> {
    check_kind(kind)?;
    if title.trim().is_empty() {
        return Err(StudioError::Validation("the title is empty".into()));
    }
    let src = match kind {
        "pitchdeck" => DECK_STARTER,
        "proposal" => PROPOSAL_STARTER,
        _ => SPK_STARTER,
    };
    let doc = create_document(CreateDocumentInput { project_id: project_id.into(), parent_id: None, title: title.trim().into(), doc_type: kind.into(), initial_content: None })?;
    save_blocks(&doc.id, parse_outline(src))?;
    set_meta(&doc, |m| {
        m.insert("template".into(), json!(true));
    })
}

/// `{{name}}` with a non-empty value in `vars` is replaced; the rest is left as it is.
pub fn apply_vars(text: &str, vars: &BTreeMap<String, String>) -> String {
    VAR.replace_all(text, |c: &regex::Captures| match vars.get(&c[1]).map(|v| v.trim()).filter(|v| !v.is_empty()) {
        Some(v) => v.to_string(),
        None => c[0].to_string(),
    })
    .into_owned()
}

#[derive(Debug, Clone, Serialize)]
pub struct VarInfo {
    pub name: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Inventory {
    /// `{{name}}` still to fill (not brand-provided), in order of appearance
    pub vars: Vec<VarInfo>,
    /// `[ISI: ...]` hints still in the text
    pub placeholders: Vec<String>,
}

pub fn vars_in(blocks: &[Block]) -> Vec<VarInfo> {
    let mut out: Vec<VarInfo> = vec![];
    for b in blocks {
        for c in VAR.captures_iter(&b.content) {
            let name = c[1].to_string();
            if BUILTIN_VARS.contains(&name.as_str()) {
                continue;
            }
            match out.iter_mut().find(|v| v.name == name) {
                Some(v) => v.count += 1,
                None => out.push(VarInfo { name, count: 1 }),
            }
        }
    }
    out
}

pub fn inventory(doc_id: &str) -> Result<Inventory, StudioError> {
    let blocks = get_blocks(doc_id)?;
    Ok(Inventory { vars: vars_in(&blocks), placeholders: find_placeholders(&blocks) })
}

#[derive(Debug, Clone, Serialize)]
pub struct CloneResult {
    pub doc: Document,
    /// why the AI step did not run or finished without effect (the clone itself is fine)
    pub ai_error: Option<String>,
}

/// A copy of a master or any earlier document: `vars` filled in, optionally adapted by the AI to `brief`.
pub fn clone_doc(source_id: &str, title: &str, vars: &BTreeMap<String, String>, brief: &str, as_template: bool) -> Result<CloneResult, StudioError> {
    let src = get_document(source_id)?;
    check_kind(&src.doc_type)?;
    if title.trim().is_empty() {
        return Err(StudioError::Validation("the title is empty".into()));
    }
    let blocks: Vec<Block> = get_blocks(source_id)?
        .into_iter()
        .map(|b| Block { id: String::new(), content: apply_vars(&b.content, vars), ..b })
        .collect();
    let doc = create_document(CreateDocumentInput { project_id: src.project_id.clone(), parent_id: None, title: title.trim().into(), doc_type: src.doc_type.clone(), initial_content: None })?;
    save_blocks(&doc.id, blocks)?;
    let used: BTreeMap<&String, &String> = vars.iter().filter(|(_, v)| !v.trim().is_empty()).collect();
    let doc = set_meta(&doc, |m| {
        m.insert("template".into(), json!(as_template));
        m.insert("cloned_from".into(), json!(src.id));
        m.insert("cloned_from_title".into(), json!(src.title));
        m.insert("vars".into(), json!(used));
    })?;
    let ai_error = if brief.trim().is_empty() { None } else { adapt(&doc.id, brief).err().map(|e| e.to_string()) };
    Ok(CloneResult { doc: get_document(&doc.id)?, ai_error })
}

/// Types the AI may reword; breaks, images and code stay as they are.
fn adaptable(kind: &str) -> bool {
    matches!(kind, "heading" | "paragraph" | "list" | "quote" | "callout" | "stat")
}

/// Rewrite the text of a document for a brief, keeping its structure (same blocks, same order).
pub fn adapt(doc_id: &str, brief: &str) -> Result<(), StudioError> {
    let doc = get_document(doc_id)?;
    check_kind(&doc.doc_type)?;
    let mut blocks = get_blocks(doc_id)?;
    let items: Vec<Value> = blocks.iter().enumerate().filter(|(_, b)| adaptable(&b.block_type) && !b.content.trim().is_empty()).map(|(i, b)| json!({ "i": i, "type": b.block_type, "text": b.content })).collect();
    if items.is_empty() {
        return Err(StudioError::Validation("the document has no text to adapt".into()));
    }
    let brand = get_brand(Some(&doc.project_id))?;
    let legal = if doc.doc_type == "spk" { "This is a contract draft: fill what the brief gives, never change the meaning of a clause or add legal terms. " } else { "" };
    let prompt = format!(
        "Adapt this {kind} for a new audience. Brand: {name} ({tagline}).\n\
         Brief:\n{brief}\n\n\
         Blocks (JSON): {items}\n\n\
         Rules: {legal}Reply with JSON only: {{\"items\":[{{\"i\":0,\"text\":\"...\"}}]}} with every i you were given, in the same order. \
         Keep each block's role: a heading stays a short single line, a list stays one item per line starting with \"- \". \
         Use only facts from the brief and from the texts; never invent numbers, prices, names, dates or claims. \
         Where a fact is missing, keep the [ISI: ...] hint or write one. Keep {{{{variables}}}} as they are and keep the language of the texts.",
        kind = doc.doc_type,
        name = brand.name,
        tagline = brand.tagline,
        brief = brief.trim(),
        items = Value::Array(items),
    );
    let res = generate_completion(GenerateAiRequest {
        project_id: Some(doc.project_id.clone()),
        document_id: None,
        system_instruction: Some("You adapt branded business documents for a new audience. You answer with strict JSON only.".into()),
        user_prompt: prompt,
        temperature: Some(0.5),
    })?;
    let reply = crate::shorts::script::extract_json(&res.text)?;
    let list = reply.get("items").and_then(Value::as_array).ok_or_else(|| StudioError::Ai("the AI reply has no items".into()))?;
    let mut changed = 0;
    for it in list {
        let (Some(i), Some(text)) = (it.get("i").and_then(Value::as_u64), it.get("text").and_then(Value::as_str)) else { continue };
        let Some(b) = blocks.get_mut(i as usize) else { continue };
        let text = text.trim();
        if !adaptable(&b.block_type) || text.is_empty() {
            continue;
        }
        b.content = if b.block_type == "heading" || b.block_type == "stat" { text.replace('\n', " ") } else { text.to_string() };
        changed += 1;
    }
    if changed == 0 {
        return Err(StudioError::Ai("the AI reply changed nothing".into()));
    }
    save_blocks(doc_id, blocks)?;
    Ok(())
}

// ---------- render ----------

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Escaped text with `**bold**`, `*italic*`, `` `code` `` and the `[ISI: ...]` / `{{var}}` hints highlighted.
fn inline(s: &str) -> String {
    let e = esc(s);
    let e = BOLD.replace_all(&e, "<strong>$1</strong>");
    let e = ITALIC.replace_all(&e, "<em>$1</em>");
    let e = CODE.replace_all(&e, "<code>$1</code>");
    let e = FILL.replace_all(&e, "<span class=\"ph\">[ISI: $1]</span>");
    VAR.replace_all(&e, "<span class=\"ph\">{{$1}}</span>").into_owned()
}

const MONTHS: [&str; 12] = ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"];

fn today() -> String {
    use chrono::Datelike;
    let d = chrono::Local::now();
    format!("{} {} {}", d.day(), MONTHS[d.month0() as usize], d.year())
}

pub(crate) fn builtin_vars(b: &DocBrand) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for (k, v) in [
        ("brand", b.name.clone()),
        ("tagline", b.tagline.clone()),
        ("email", b.email.clone()),
        ("phone", b.phone.clone()),
        ("website", b.website.clone()),
        ("address", b.address.clone()),
        ("signer", b.signer.clone()),
        ("signer_title", b.signer_title.clone()),
        ("kontak", b.contact()),
        ("tanggal", today()),
    ] {
        m.insert(k.to_string(), v);
    }
    m
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// A local image as a `data:` URI, so a rendered page needs no file access (preview, export and PDF alike).
fn data_uri(path: &str) -> Option<String> {
    let p = Path::new(path.trim());
    let mime = match p.extension()?.to_str()?.to_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    };
    let data = std::fs::read(p).ok().filter(|d| d.len() <= 6_000_000)?;
    Some(format!("data:{mime};base64,{}", base64(&data)))
}

fn safe_color(c: &str, fallback: &str) -> String {
    if COLOR.is_match(c.trim()) { c.trim().to_string() } else { fallback.to_string() }
}

fn safe_font(f: &str) -> String {
    if FONT.is_match(f.trim()) { f.trim().to_string() } else { "Segoe UI".into() }
}

fn list_html(content: &str) -> String {
    let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
    let ordered = lines.first().map(|l| l.trim_start().starts_with(|c: char| c.is_ascii_digit())).unwrap_or(false);
    let tag = if ordered { "ol" } else { "ul" };
    let items: String = lines.iter().map(|l| format!("<li>{}</li>", inline(&LIST_MARK.replace(l, "")))).collect();
    format!("<{tag}>{items}</{tag}>")
}

fn block_html(b: &Block, content: &str) -> String {
    match b.block_type.as_str() {
        "heading" => {
            let level = b.meta.trim().parse::<u8>().unwrap_or(2).clamp(1, 3);
            format!("<h{level}>{}</h{level}>", inline(content))
        }
        "list" => list_html(content),
        "quote" => format!("<blockquote>{}</blockquote>", inline(content).replace('\n', "<br>")),
        "callout" => format!("<div class=\"callout\">{}</div>", inline(content).replace('\n', "<br>")),
        "stat" => format!("<div class=\"stat\">{}</div>", inline(content)),
        "image" => match data_uri(content) {
            Some(u) => format!("<img class=\"pic\" src=\"{u}\" alt=\"\">"),
            None => format!("<p><span class=\"ph\">[gambar tidak ditemukan: {}]</span></p>", esc(content.trim())),
        },
        "code" => format!("<pre>{}</pre>", esc(content)),
        _ => content.split("\n\n").filter(|p| !p.trim().is_empty()).map(|p| format!("<p>{}</p>", inline(p).replace('\n', "<br>"))).collect(),
    }
}

/// Text inside a CSS string: quotes, backslashes, line breaks and `<` (which could end the style element) escaped.
fn css_str(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\\' => "\\\\".to_string(),
            '"' => "\\\"".to_string(),
            '<' => "\\3c ".to_string(),
            '\n' | '\r' => " ".to_string(),
            c => c.to_string(),
        })
        .collect()
}

fn css(kind: &str, b: &DocBrand) -> String {
    let (p, a, ink, bg) = (safe_color(&b.color_primary, "#5b21b6"), safe_color(&b.color_accent, "#10b981"), safe_color(&b.color_ink, "#111827"), safe_color(&b.color_bg, "#ffffff"));
    let (hf, bf) = (safe_font(&b.font_heading), safe_font(&b.font_body));
    let foot = css_str(if b.footer.trim().is_empty() { &b.name } else { &b.footer });
    // the cover of a proposal carries no footer or page number
    let first = if kind == "proposal" { "@page :first{@bottom-center{content:none}@bottom-right{content:none}}" } else { "" };
    let common = format!(
        ":root{{--p:{p};--a:{a};--ink:{ink};--bg:{bg}}}\
         *{{box-sizing:border-box}}\
         body{{margin:0;font-family:\"{bf}\",system-ui,\"Segoe UI\",Arial,sans-serif;color:var(--ink);background:#e5e7eb;-webkit-print-color-adjust:exact;print-color-adjust:exact}}\
         h1,h2,h3{{font-family:\"{hf}\",system-ui,\"Segoe UI\",Arial,sans-serif;color:var(--p);margin:0}}\
         .ph{{background:#fde68a;color:#92400e;border-radius:4px;padding:0 4px}}\
         blockquote{{border-left:5px solid var(--a);margin:0 0 14px;padding-left:20px;font-style:italic}}\
         .callout{{background:rgba(0,0,0,.05);border-left:5px solid var(--a);padding:12px 18px;margin:0 0 14px;border-radius:6px}}\
         .stat{{font-weight:800;color:var(--a);line-height:1.1}}\
         .pic{{max-width:100%;max-height:420px;margin:0 0 14px}}\
         pre{{background:#0f172a;color:#f8fafc;padding:12px;border-radius:6px;white-space:pre-wrap}}"
    );
    if kind == "pitchdeck" {
        format!(
            "{common}\
             .slide{{width:1280px;height:720px;position:relative;background:var(--bg);padding:72px 88px 88px;overflow:hidden;margin:24px auto;box-shadow:0 4px 24px rgba(0,0,0,.18);break-after:page;page-break-after:always}}\
             .slide::before{{content:\"\";position:absolute;left:0;top:0;bottom:0;width:14px;background:var(--p)}}\
             .slide h1{{font-size:68px;line-height:1.08;margin:0 0 20px}}\
             .slide h2{{font-size:46px;margin:0 0 28px}}\
             .slide h3{{font-size:30px;margin:0 0 14px}}\
             .slide p{{font-size:28px;line-height:1.45;margin:0 0 16px}}\
             .slide ul,.slide ol{{font-size:28px;line-height:1.5;padding-left:1.1em;margin:0 0 16px}}\
             .slide li{{margin-bottom:8px}}\
             .slide blockquote{{font-size:30px}}\
             .slide .callout{{font-size:26px}}\
             .slide .stat{{font-size:84px;margin:8px 0 16px}}\
             .cover{{background:var(--p)}}.cover::before{{background:var(--a)}}.cover,.cover h1,.cover h2,.cover p{{color:#fff}}.cover h1{{font-size:84px}}.cover .logo{{left:88px;right:auto;top:56px;height:72px}}\
             .cover .body{{margin-top:96px}}\
             .logo{{position:absolute;top:40px;right:56px;height:44px}}\
             .foot{{position:absolute;left:88px;right:56px;bottom:26px;display:flex;justify-content:space-between;font-size:16px;opacity:.65}}\
             @page{{size:1280px 720px;margin:0}}\
             @media print{{body{{background:none}}.slide{{margin:0;box-shadow:none}}}}"
        )
    } else {
        format!(
            "{common}\
             .doc{{width:210mm;margin:16px auto;background:var(--bg);padding:22mm 18mm 26mm;box-shadow:0 4px 24px rgba(0,0,0,.18);font-size:11pt;line-height:1.55}}\
             .doc h1{{font-size:24pt;margin:0 0 12px;text-align:center}}\
             .doc h2{{font-size:15pt;margin:22px 0 8px;break-after:avoid;border-bottom:2px solid var(--a);padding-bottom:3px}}\
             .doc h3{{font-size:12pt;margin:14px 0 6px;break-after:avoid}}\
             .doc p{{margin:0 0 10px}}.doc ul,.doc ol{{margin:0 0 10px;padding-left:1.3em}}\
             .doc .stat{{font-size:30pt;margin:6px 0 10px}}\
             .cover{{min-height:236mm;display:flex;flex-direction:column;justify-content:center;border-left:10px solid var(--p);padding-left:18mm;break-after:page;page-break-after:always}}\
             .cover h1{{font-size:34pt;text-align:left;line-height:1.1}}\
             .cover .for{{font-size:14pt;margin:14px 0 0}}.cover .when{{color:#6b7280;margin-top:6px}}\
             .cover .logo{{position:static;height:56px;margin-bottom:36px;align-self:flex-start}}\
             .pb{{break-after:page;page-break-after:always}}\
             @page{{size:A4;margin:22mm 18mm 26mm;@bottom-center{{content:\"{foot}\";font-size:8.5pt;color:#6b7280}}@bottom-right{{content:counter(page);font-size:8.5pt;color:#6b7280}}}}\
             {first}\
             @media print{{body{{background:none}}.doc{{width:auto;margin:0;padding:0;box-shadow:none}}.cover{{min-height:240mm}}}}"
        )
    }
}

/// The page of a document as HTML. Pure: everything it needs is passed in.
pub fn render(kind: &str, title: &str, blocks: &[Block], brand: &DocBrand, doc_vars: &BTreeMap<String, String>) -> String {
    let mut vars = builtin_vars(brand);
    vars.extend(doc_vars.iter().filter(|(_, v)| !v.trim().is_empty()).map(|(k, v)| (k.clone(), v.clone())));
    let logo = data_uri(&brand.logo_path).map(|u| format!("<img class=\"logo\" src=\"{u}\" alt=\"\">")).unwrap_or_default();
    let text = |b: &Block| apply_vars(&b.content, &vars);
    let foot = if brand.footer.trim().is_empty() { esc(&brand.name) } else { esc(&brand.footer) };
    let mut body = String::new();
    if kind == "pitchdeck" {
        let slides = segments(blocks);
        let n = slides.len();
        for (i, s) in slides.iter().enumerate() {
            let inner: String = s.iter().map(|b| block_html(b, &text(b))).collect();
            if i == 0 {
                body.push_str(&format!("<section class=\"slide cover\">{logo}<div class=\"body\">{inner}</div></section>"));
            } else {
                body.push_str(&format!("<section class=\"slide\">{logo}<div class=\"body\">{inner}</div><div class=\"foot\"><span>{foot}</span><span>{} / {n}</span></div></section>", i + 1));
            }
        }
    } else {
        body.push_str("<main class=\"doc\">");
        if kind == "proposal" {
            let for_whom = vars.get("klien").map(|k| format!("<div class=\"for\">Disiapkan untuk <strong>{}</strong></div>", esc(k))).unwrap_or_default();
            body.push_str(&format!("<section class=\"cover\">{logo}<h1>{}</h1>{for_whom}<div class=\"when\">{} · {}</div></section>", inline(&apply_vars(title, &vars)), esc(&brand.name), esc(&vars["tanggal"])));
        }
        for b in blocks {
            if b.block_type == "slide_break" {
                body.push_str("<div class=\"pb\"></div>");
            } else {
                body.push_str(&block_html(b, &text(b)));
            }
        }
        body.push_str("</main>");
    }
    format!("<!DOCTYPE html><html lang=\"id\"><head><meta charset=\"UTF-8\"><title>{}</title><style>{}</style></head><body>{body}</body></html>", esc(title), css(kind, brand))
}

/// The meta `vars` a clone saved (client name and so on), used on the cover and for variables typed in later.
pub(crate) fn doc_vars(doc: &Document) -> BTreeMap<String, String> {
    meta_of(doc).get("vars").and_then(Value::as_object).map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect()).unwrap_or_default()
}

pub fn render_html(doc_id: &str) -> Result<String, StudioError> {
    let doc = get_document(doc_id)?;
    check_kind(&doc.doc_type)?;
    let brand = get_brand(Some(&doc.project_id))?;
    Ok(render(&doc.doc_type, &doc.title, &get_blocks(doc_id)?, &brand, &doc_vars(&doc)))
}

pub fn export_html(doc_id: &str) -> Result<PathBuf, StudioError> {
    let doc = get_document(doc_id)?;
    let out = paths::export_dir().join(format!("{}_{}.html", crate::export::sanitize_filename(&doc.title), doc.id));
    std::fs::write(&out, render_html(doc_id)?)?;
    Ok(out)
}

// ---------- PDF through a Chromium-based browser ----------

fn in_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|d| d.join(name)).chain(std::env::split_paths(&paths).map(|d| d.join(format!("{name}.exe")))).find(|p| p.is_file())
}

/// Chrome, Edge or Chromium: the `CASTUDIO_BROWSER` variable, the `docs_browser` setting, then the usual places.
pub fn find_browser() -> Option<PathBuf> {
    let custom = std::env::var("CASTUDIO_BROWSER").ok().or_else(|| get_setting("docs_browser").ok().flatten());
    if let Some(p) = custom.map(|s| PathBuf::from(s.trim())).filter(|p| p.is_file()) {
        return Some(p);
    }
    let mut cands: Vec<PathBuf> = vec![];
    for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Some(root) = std::env::var_os(var) {
            let root = PathBuf::from(root);
            cands.push(root.join("Microsoft/Edge/Application/msedge.exe"));
            cands.push(root.join("Google/Chrome/Application/chrome.exe"));
        }
    }
    for p in ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge", "/Applications/Chromium.app/Contents/MacOS/Chromium"] {
        cands.push(PathBuf::from(p));
    }
    if let Some(p) = cands.into_iter().find(|p| p.is_file()) {
        return Some(p);
    }
    ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "msedge", "chrome"].iter().find_map(|n| in_path(n))
}

fn file_uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/").replace(' ', "%20");
    if s.starts_with('/') { format!("file://{s}") } else { format!("file:///{s}") }
}

/// The document as a PDF (16:9 pages for a deck, A4 otherwise), printed by a headless browser.
pub fn export_pdf(doc_id: &str) -> Result<PathBuf, StudioError> {
    let html = export_html(doc_id)?;
    let pdf = html.with_extension("pdf");
    print_pdf(&html, &pdf)?;
    Ok(pdf)
}

/// Print an HTML file to a PDF with a headless Chromium-based browser (its own temporary profile, so an open
/// browser does not swallow the command).
pub fn print_pdf(html: &Path, pdf: &Path) -> Result<(), StudioError> {
    let browser = find_browser().ok_or_else(|| StudioError::Media("no Chrome, Edge or Chromium found: install one, or set CASTUDIO_BROWSER to its path".into()))?;
    let _ = std::fs::remove_file(pdf);
    let profile = std::env::temp_dir().join(format!("castudio-pdf-{}", uuid::Uuid::new_v4()));
    let mut cmd = std::process::Command::new(&browser);
    cmd.args(["--headless", "--disable-gpu", "--no-sandbox", "--no-pdf-header-footer", "--hide-scrollbars"])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--print-to-pdf={}", pdf.display()))
        .arg(file_uri(html))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| StudioError::Media(format!("cannot start {}: {e}", browser.display())))?;
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if started.elapsed().as_secs() > 120 {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    };
    let _ = std::fs::remove_dir_all(&profile);
    match status {
        None => Err(StudioError::Media("the browser took more than 2 minutes to print the PDF".into())),
        Some(_) if pdf.metadata().map(|m| m.len() > 0).unwrap_or(false) => Ok(()),
        Some(s) => Err(StudioError::Media(format!("the browser exited ({s}) without writing the PDF"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn brand() -> DocBrand {
        DocBrand { name: "Fathforce".into(), signer: "Cecep".into(), signer_title: "Founder".into(), email: "a@b.id".into(), ..Default::default() }
    }

    #[test]
    fn variables_fill_only_what_has_a_value() {
        let v = vars(&[("klien", "PT Maju"), ("produk", "  ")]);
        assert_eq!(apply_vars("Untuk {{klien}} dan {{ produk }} {{x}}", &v), "Untuk PT Maju dan {{ produk }} {{x}}");
    }

    #[test]
    fn inventory_skips_brand_variables_and_counts() {
        let blocks = parse_outline("# {{produk}}\n{{tagline}} {{klien}}\n- {{klien}} lagi\n{{tanggal}}");
        let v = vars_in(&blocks);
        assert_eq!(v.iter().map(|x| (x.name.as_str(), x.count)).collect::<Vec<_>>(), vec![("produk", 1), ("klien", 2)]);
    }

    #[test]
    fn outline_groups_lists_and_breaks() {
        let b = parse_outline("# Judul\nteks\n- a\n- b\n---\n## Dua\n!stat 10\n!note awas");
        let kinds: Vec<&str> = b.iter().map(|x| x.block_type.as_str()).collect();
        assert_eq!(kinds, ["heading", "paragraph", "list", "slide_break", "heading", "stat", "callout"]);
        assert_eq!(b[2].content, "- a\n- b");
        assert_eq!(b[0].meta, "1");
    }

    #[test]
    fn starters_parse_and_decks_have_ten_slides() {
        assert_eq!(segments(&parse_outline(DECK_STARTER)).len(), 10);
        assert!(parse_outline(PROPOSAL_STARTER).iter().any(|b| b.block_type == "stat"));
        assert!(parse_outline(SPK_STARTER).iter().any(|b| b.content.starts_with("Pasal 8")));
    }

    #[test]
    fn deck_renders_cover_slides_brand_and_hints() {
        let blocks = parse_outline(DECK_STARTER);
        let html = render("pitchdeck", "Deck", &blocks, &brand(), &vars(&[("produk", "Aplikasi <X>"), ("klien", "PT Maju")]));
        assert_eq!(html.matches("<section class=\"slide").count(), 10);
        assert!(html.contains("slide cover"));
        assert!(html.contains("Aplikasi &lt;X&gt;"));
        assert!(html.contains("PT Maju"));
        assert!(html.contains("Cecep · Founder"));
        assert!(html.contains("<span class=\"ph\">[ISI:"));
        assert!(html.contains("10 / 10"));
    }

    #[test]
    fn proposal_has_cover_for_client_and_spk_does_not() {
        let blocks = parse_outline(PROPOSAL_STARTER);
        let p = render("proposal", "Penawaran", &blocks, &brand(), &vars(&[("klien", "PT Maju")]));
        assert!(p.contains("Disiapkan untuk <strong>PT Maju</strong>"));
        let s = render("spk", "SPK", &parse_outline(SPK_STARTER), &brand(), &BTreeMap::new());
        assert!(!s.contains("class=\"cover\""));
        assert!(s.contains("Pasal 1. Ruang lingkup"));
    }

    #[test]
    fn brand_rejects_css_injection() {
        let mut b = DocBrand::default();
        assert!(b.validate().is_ok());
        b.color_primary = "red;}body{display:none".into();
        assert!(b.validate().is_err());
        b.color_primary = "#abc".into();
        b.font_body = "x\"};alert(1)".into();
        assert!(b.validate().is_err());
        // a stored brand that was edited by hand is still rendered safely
        let bad = DocBrand { color_primary: "red;}".into(), ..Default::default() };
        assert!(!render("pitchdeck", "t", &parse_outline("# a"), &bad, &BTreeMap::new()).contains("red;}"));
    }

    /// Manual: renders the three starters with the real browser into $CASTUDIO_E2E_OUT.
    /// `CASTUDIO_E2E_OUT=<dir> cargo test -p castudio-core e2e_pitch_samples -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn e2e_pitch_samples() {
        let out = PathBuf::from(std::env::var("CASTUDIO_E2E_OUT").expect("set CASTUDIO_E2E_OUT"));
        std::fs::create_dir_all(&out).unwrap();
        let mut b = brand();
        b.tagline = "Alat kerja untuk kreator".into();
        b.address = "Bandung".into();
        let v = vars(&[("produk", "CAStudio"), ("klien", "PT Klien Maju"), ("ruang_lingkup", "x")]);
        for (kind, src) in [("pitchdeck", DECK_STARTER), ("proposal", PROPOSAL_STARTER), ("spk", SPK_STARTER)] {
            let html = render(kind, &format!("Contoh {kind}"), &parse_outline(src), &b, &v);
            let h = out.join(format!("{kind}.html"));
            std::fs::write(&h, html).unwrap();
            print_pdf(&h, &out.join(format!("{kind}.pdf"))).unwrap();
            println!("ok {kind}");
        }
    }

    #[test]
    fn base64_matches_known_vectors() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn text_is_escaped_and_inline_marks_work() {
        assert_eq!(inline("a <b> **kuat** *miring* `kode`"), "a &lt;b&gt; <strong>kuat</strong> <em>miring</em> <code>kode</code>");
    }
}

// ---------- Presentation Studio as tools (`deck_*`) ----------

/// The export of one document in a format: html, pdf or pptx.
pub fn export_as(doc_id: &str, format: &str) -> Result<PathBuf, StudioError> {
    match format {
        "html" => export_html(doc_id),
        "pdf" => export_pdf(doc_id),
        "pptx" => crate::pptx::export(doc_id),
        f => Err(StudioError::Validation(format!("unknown format '{f}' (html, pdf, pptx)"))),
    }
}

/// Built-in starters plus every master (template) the projects have, for the template gallery.
pub fn gallery() -> Result<serde_json::Value, StudioError> {
    let builtin = json!([
        { "key": "pitchdeck", "kind": "pitchdeck", "name": "Pitch deck (investor / klien)", "description": "10 slide: masalah, solusi, produk, pasar, model bisnis, traksi, tim, kompetisi, permintaan, kontak", "units": 10 },
        { "key": "proposal", "kind": "proposal", "name": "Proposal penawaran", "description": "Latar, tujuan, ruang lingkup, jadwal, investasi, syarat, penutup", "units": 7 },
        { "key": "spk", "kind": "spk", "name": "SPK (Surat Perjanjian Kerja)", "description": "Para pihak, pasal ruang lingkup, nilai dan pembayaran, jangka waktu, hak dan kewajiban, penyelesaian, tanda tangan", "units": 8 },
    ]);
    let mut mine = vec![];
    for p in crate::project::list_projects()? {
        for kind in KINDS {
            for d in list(&p.id, kind)?.into_iter().filter(|d| d.template) {
                mine.push(json!({ "id": d.id, "kind": d.doc_type, "title": d.title, "project_id": p.id, "project": p.title, "units": d.units, "updated_at": d.updated_at }));
            }
        }
    }
    Ok(json!({ "builtin": builtin, "templates": mine }))
}

/// Called by the queue for `deck.export`.
pub fn run_job(ctx: &crate::queue::JobCtx, a: &Value) -> Result<Value, StudioError> {
    let id = a.get("doc_id").and_then(|v| v.as_str()).ok_or_else(|| StudioError::Validation("missing doc_id".into()))?;
    let format = a.get("format").and_then(|v| v.as_str()).unwrap_or("pdf");
    ctx.progress(0.2, &format!("membuat {format}"));
    let p = export_as(id, format)?;
    Ok(json!({ "path": p, "format": format, "bytes": std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0) }))
}

fn tobj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

fn tool(name: &str, d: &str, schema: Value) -> crate::api::Tool {
    crate::api::Tool { name: name.into(), description: d.into(), schema, studio: "deck" }
}

pub fn tools() -> Vec<crate::api::Tool> {
    let kind = json!({ "type": "string", "enum": ["pitchdeck", "proposal", "spk"] });
    vec![
        tool("deck_gallery", "The template gallery of Presentation Studio: built-in starters (pitch deck, proposal, SPK) and every master the projects have.", tobj(json!({}), &[])),
        tool("deck_list", "Decks, proposals and SPKs of a project (masters first). kind filters one kind.", tobj(json!({ "project_id": { "type": "string" }, "kind": kind }), &["project_id"])),
        tool("deck_get", "One document as Markdown with its kind, master flag, {{variables}} still to fill and [ISI: ...] hints.", tobj(json!({ "doc_id": { "type": "string" } }), &["doc_id"])),
        tool("deck_starter", "Create a master from a built-in starter (pitchdeck, proposal or spk) in a project, ready to edit.", tobj(json!({ "project_id": { "type": "string" }, "kind": kind, "title": { "type": "string" } }), &["project_id", "kind", "title"])),
        tool("deck_clone", "Clone a master into a new document: fill {{variables}} with `vars` and optionally let the AI adapt it to `brief` (no invented numbers: they stay [ISI: ...]).", tobj(json!({ "source_id": { "type": "string" }, "title": { "type": "string" }, "vars": { "type": "object" }, "brief": { "type": "string" }, "as_template": { "type": "boolean" } }), &["source_id", "title"])),
        tool("deck_set_template", "Mark a document as a master (template) or not.", tobj(json!({ "doc_id": { "type": "string" }, "template": { "type": "boolean" } }), &["doc_id", "template"])),
        tool("deck_brand", "Read the document brand (name, colours, fonts, logo, contact, signer) for a project or the global one, or save it by passing `brand`.", tobj(json!({ "project_id": { "type": "string" }, "brand": { "type": "object" } }), &[])),
        tool("deck_export", "Export a deck, proposal or SPK as html, pdf (16:9 deck / A4 document, needs Chrome or Edge) or pptx (native, editable PowerPoint). Runs as a queue job.", tobj(json!({ "doc_id": { "type": "string" }, "format": { "type": "string", "enum": ["html", "pdf", "pptx"] }, "wait": crate::api::wait_prop() }), &["doc_id", "format"])),
    ]
}

pub fn call(name: &str, a: &Value) -> Result<Value, StudioError> {
    let s = |k: &str| a.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).ok_or_else(|| StudioError::Validation(format!("missing string argument '{k}'")));
    let to = |v: &dyn erased::Ser| -> Result<Value, StudioError> { v.to_value() };
    match name {
        "deck_gallery" => gallery(),
        "deck_list" => {
            let pid = s("project_id")?;
            let kinds: Vec<&str> = match a.get("kind").and_then(|v| v.as_str()).filter(|k| !k.is_empty()) {
                Some(k) => vec![k],
                None => KINDS.to_vec(),
            };
            let mut all = vec![];
            for k in kinds {
                all.extend(list(pid, k)?);
            }
            to(&all)
        }
        "deck_get" => {
            let id = s("doc_id")?;
            let d = get_document(id)?;
            check_kind(&d.doc_type)?;
            let blocks = get_blocks(id)?;
            Ok(json!({ "doc_id": d.id, "title": d.title, "kind": d.doc_type, "template": is_template(&d), "markdown": crate::document::blocks_to_markdown(&blocks), "inventory": inventory(id)?, "units": units_of(&d.doc_type, &blocks) }))
        }
        "deck_starter" => to(&starter(s("project_id")?, s("kind")?, s("title")?)?),
        "deck_clone" => {
            let vars: BTreeMap<String, String> = a.get("vars").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
            to(&clone_doc(s("source_id")?, s("title")?, &vars, a.get("brief").and_then(|v| v.as_str()).unwrap_or(""), a.get("as_template").and_then(|v| v.as_bool()).unwrap_or(false))?)
        }
        "deck_set_template" => to(&set_template(s("doc_id")?, a.get("template").and_then(|v| v.as_bool()).unwrap_or(true))?),
        "deck_brand" => {
            let pid = a.get("project_id").and_then(|v| v.as_str()).filter(|v| !v.is_empty());
            if let Some(b) = a.get("brand").filter(|b| b.is_object()) {
                let brand: DocBrand = serde_json::from_value(b.clone())?;
                save_brand(pid, &brand)?;
            }
            to(&get_brand(pid)?)
        }
        "deck_export" => {
            let id = s("doc_id")?;
            let format = s("format")?;
            if !["html", "pdf", "pptx"].contains(&format) {
                return Err(StudioError::Validation(format!("unknown format '{format}' (html, pdf, pptx)")));
            }
            let d = get_document(id)?;
            check_kind(&d.doc_type)?;
            let n = crate::queue::NewJob::new("deck.export", format!("{} · {}", format.to_uppercase(), d.title), json!({ "doc_id": id, "format": format })).with_ref(d.project_id.clone());
            if crate::api::wants_wait(a) {
                return to(&crate::queue::run_now(n)?);
            }
            let j = crate::queue::submit(n)?;
            crate::api::finish_or_wait(&j.id, a)
        }
        _ => Err(StudioError::NotFound(format!("tool {name}"))),
    }
}

mod erased {
    pub trait Ser {
        fn to_value(&self) -> Result<serde_json::Value, crate::error::StudioError>;
    }
    impl<T: serde::Serialize> Ser for T {
        fn to_value(&self) -> Result<serde_json::Value, crate::error::StudioError> {
            Ok(serde_json::to_value(self)?)
        }
    }
}
