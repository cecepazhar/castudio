//! E-Book Studio as tools (`ebook_*`) for the UI, MCP, REST and CLI. Publishing and building a book run as queue
//! jobs (`ebook.publish`, `ebook.build`), so they show in the dashboard and can be cancelled or retried.
use crate::api::{finish_or_wait, Tool};
use crate::ebook;
use crate::error::StudioError;
use crate::queue::{self, JobCtx, NewJob};
use serde_json::{json, Value};

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

fn t(name: &str, description: &str, schema: Value) -> Tool {
    Tool { name: name.into(), description: description.into(), schema, studio: "ebook" }
}

pub fn tools() -> Vec<Tool> {
    let pid = json!({ "type": "string", "description": "project id (the book's project)" });
    vec![
        t("ebook_doctor", "Check the tools a book build needs (python, pandoc, poppler, Chrome/Edge) and the fathbook repo setting.", obj(json!({}), &[])),
        t("ebook_settings", "Read the E-Book settings (fathbook repo, python, browser), or save them by passing `settings`.", obj(json!({ "settings": { "type": "object" } }), &[])),
        t("ebook_chapters", "List a project's chapters (documents of type ebook) in book order.", obj(json!({ "project_id": pid }), &["project_id"])),
        t("ebook_move_chapter", "Move a chapter up (delta -1) or down (delta 1) in the book order.", obj(json!({ "project_id": pid, "doc_id": { "type": "string" }, "delta": { "type": "integer" } }), &["project_id", "doc_id", "delta"])),
        t("ebook_chapter_get", "Read one chapter as Markdown, with its title and id.", obj(json!({ "doc_id": { "type": "string" } }), &["doc_id"])),
        t("ebook_chapter_save", "Create (no doc_id) or replace (doc_id) a chapter from Markdown. Ask the user before replacing text they wrote.", obj(json!({ "project_id": pid, "doc_id": { "type": "string" }, "title": { "type": "string" }, "markdown": { "type": "string" } }), &["project_id", "markdown"])),
        t("ebook_meta", "Read the book's cover and title-page fields (title, subtitle, author, series, edition, year, city, ...), or save them by passing `meta`.", obj(json!({ "project_id": pid, "meta": { "type": "object" } }), &["project_id"])),
        t("ebook_publish", "Write the chapters into the fathbook repo (books/NN-slug: content/*.md + metadata.json). A chapter edited by hand in the repo is not overwritten unless force is true. Runs as a queue job.", obj(json!({ "project_id": pid, "force": { "type": "boolean" }, "wait": crate::api::wait_prop() }), &["project_id"])),
        t("ebook_build", "Build the published book with the fathbook engine: targets full (A5 PDF), sample, docx, cover, images, check (default full, docx, cover, check). Several minutes; runs as a queue job.", obj(json!({ "project_id": pid, "targets": { "type": "array", "items": { "type": "string" } }, "wait": crate::api::wait_prop() }), &["project_id"])),
        t("ebook_status", "The project's book folder in the repo and the files built so far (PDF, DOCX, cover).", obj(json!({ "project_id": pid }), &["project_id"])),
        t("ebook_books", "Books in the fathbook repo.", obj(json!({}), &[])),
        t("ebook_import", "Import a book folder from the repo as chapters of a project.", obj(json!({ "project_id": pid, "slug": { "type": "string" } }), &["project_id", "slug"])),
        t("ebook_export", "Export the whole book (all chapters in order, with the cover picture when one is set) as epub, html or md into CAStudio's export folder.", obj(json!({ "project_id": pid, "format": { "type": "string", "enum": ["epub", "html", "md"] } }), &["project_id", "format"])),
        t("ebook_outline", "Draft a book outline with CAStudio's AI (Project Bible included): Markdown with one heading per chapter and 3-4 bullet notes each. Creates nothing; pass it to ebook_plan.", obj(json!({ "project_id": pid, "topic": { "type": "string" }, "chapters": { "type": "integer", "description": "default 8" } }), &["project_id", "topic"])),
        t("ebook_plan", "Turn an outline (headings like '## Bab 1: ...' or a numbered list, with bullet notes) into chapters holding their notes. Chapters whose title already exists are skipped.", obj(json!({ "project_id": pid, "outline": { "type": "string" } }), &["project_id", "outline"])),
        t("ebook_write_chapter", "Write one chapter with CAStudio's AI from the book's table of contents and the chapter's notes (queue job 'ebook.write'). The draft is saved under ebook-drafts; it replaces the chapter when the chapter only holds notes (<= 150 words) or when apply is true (the old text is saved first). Facts the Bible does not give come out as [ISI: ...].", obj(json!({ "doc_id": { "type": "string" }, "words": { "type": "integer", "description": "about how many words (default 1500)" }, "brief": { "type": "string", "description": "extra instruction for this chapter" }, "apply": { "type": "boolean" }, "wait": crate::api::wait_prop() }), &["doc_id"])),
        t("ebook_apply_draft", "Use a draft ebook_write_chapter saved (its `draft` path) as the chapter's text; the current text is saved first.", obj(json!({ "doc_id": { "type": "string" }, "draft": { "type": "string" } }), &["doc_id", "draft"])),
        t("ebook_write_all", "Queue ebook_write_chapter for every chapter that still only holds notes (<= 150 words), in book order.", obj(json!({ "project_id": pid, "words": { "type": "integer" } }), &["project_id"])),
        t("ebook_cover", "Set the cover picture for CAStudio's EPUB/HTML export from the CAForge Asset Library (asset: id or forge:<id>) or a file path; it is copied into CAStudio's data folder. Empty path clears it.", obj(json!({ "project_id": pid, "asset": { "type": "string" }, "path": { "type": "string" } }), &["project_id"])),
    ]
}

fn s<'a>(a: &'a Value, k: &str) -> Result<&'a str, StudioError> {
    a.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).ok_or_else(|| StudioError::Validation(format!("missing string argument '{k}'")))
}

fn to<T: serde::Serialize>(v: T) -> Result<Value, StudioError> {
    Ok(serde_json::to_value(v)?)
}

fn project_title(project_id: &str) -> String {
    crate::project::get_project(project_id).map(|p| p.title).unwrap_or_else(|_| project_id.to_string())
}

pub fn call(name: &str, a: &Value) -> Result<Value, StudioError> {
    match name {
        "ebook_doctor" => to(ebook::doctor()),
        "ebook_settings" => match a.get("settings") {
            Some(v) if v.is_object() => {
                let st: ebook::EbookSettings = serde_json::from_value(v.clone())?;
                ebook::save_settings(&st)?;
                to(ebook::get_settings()?)
            }
            _ => to(ebook::get_settings()?),
        },
        "ebook_chapters" => to(ebook::chapters(s(a, "project_id")?)?),
        "ebook_move_chapter" => to(ebook::move_chapter(s(a, "project_id")?, s(a, "doc_id")?, a.get("delta").and_then(|v| v.as_i64()).unwrap_or(0) as i32)?),
        "ebook_chapter_get" => {
            let id = s(a, "doc_id")?;
            let d = crate::document::get_document(id)?;
            let md = crate::document::blocks_to_markdown(&crate::document::get_blocks(id)?);
            Ok(json!({ "doc_id": d.id, "project_id": d.project_id, "title": d.title, "markdown": md }))
        }
        "ebook_chapter_save" => {
            let md = s(a, "markdown")?;
            let blocks = ebook::markdown_to_blocks(md);
            let doc = match a.get("doc_id").and_then(|v| v.as_str()).filter(|v| !v.is_empty()) {
                Some(id) => {
                    if let Some(title) = a.get("title").and_then(|v| v.as_str()).filter(|v| !v.is_empty()) {
                        crate::document::update_document(id, crate::document::UpdateDocumentInput { title: Some(title.into()), ..Default::default() })?;
                    }
                    crate::document::save_blocks(id, blocks)?;
                    crate::document::get_document(id)?
                }
                None => {
                    let pid = s(a, "project_id")?;
                    let n = ebook::chapters(pid)?.len();
                    let title = a.get("title").and_then(|v| v.as_str()).filter(|v| !v.is_empty()).map(String::from).unwrap_or_else(|| format!("Bab {}", n + 1));
                    let d = crate::document::create_document(crate::document::CreateDocumentInput { project_id: pid.into(), parent_id: None, title, doc_type: "ebook".into(), initial_content: None })?;
                    crate::document::save_blocks(&d.id, blocks)?;
                    d
                }
            };
            to(doc)
        }
        "ebook_meta" => {
            let pid = s(a, "project_id")?;
            if let Some(m) = a.get("meta").filter(|m| m.is_object()) {
                let meta: ebook::BookMeta = serde_json::from_value(m.clone())?;
                ebook::save_meta(pid, &meta)?;
            }
            to(ebook::get_meta(pid)?)
        }
        "ebook_publish" => {
            let pid = s(a, "project_id")?;
            let force = a.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            let n = NewJob::new("ebook.publish", format!("Terbitkan · {}", project_title(pid)), json!({ "project_id": pid, "force": force })).with_ref(pid);
            submit(n, a)
        }
        "ebook_build" => {
            let pid = s(a, "project_id")?;
            let targets = a.get("targets").cloned().unwrap_or(Value::Null);
            let n = NewJob::new("ebook.build", format!("Bangun buku · {}", project_title(pid)), json!({ "project_id": pid, "targets": targets })).with_ref(pid);
            submit(n, a)
        }
        "ebook_status" => {
            let pid = s(a, "project_id")?;
            let Some(slug) = ebook::current_book(pid)? else {
                return Ok(json!({ "slug": null, "dir": null, "outputs": [] }));
            };
            let st = ebook::get_settings()?;
            let book = std::path::PathBuf::from(&st.repo).join("books").join(&slug);
            Ok(json!({ "slug": slug, "dir": book, "outputs": ebook::outputs(&book) }))
        }
        "ebook_books" => to(ebook::list_books()?),
        "ebook_import" => to(ebook::import_book(s(a, "project_id")?, s(a, "slug")?)?),
        "ebook_outline" => {
            let n = a.get("chapters").and_then(|v| v.as_u64()).unwrap_or(8).clamp(2, 30) as usize;
            let text = crate::templates::generate_ebook_outline(Some(s(a, "project_id")?.to_string()), s(a, "topic")?, n)?;
            Ok(json!({ "outline": text, "chapters_found": crate::ebook_write::parse_outline(&text).len() }))
        }
        "ebook_plan" => to(crate::ebook_write::plan(s(a, "project_id")?, s(a, "outline")?)?),
        "ebook_write_chapter" => {
            let doc = crate::document::get_document(s(a, "doc_id")?)?;
            let n = NewJob::new("ebook.write", format!("Tulis bab · {}", doc.title), json!({ "doc_id": doc.id, "words": a.get("words").cloned().unwrap_or(json!(1500)), "brief": a.get("brief").cloned().unwrap_or(json!("")), "apply": a.get("apply").cloned().unwrap_or(json!(false)) })).with_ref(doc.project_id.clone());
            submit(n, a)
        }
        "ebook_apply_draft" => crate::ebook_write::apply_draft(s(a, "doc_id")?, s(a, "draft")?),
        "ebook_write_all" => {
            let pid = s(a, "project_id")?;
            let mut jobs = vec![];
            for d in ebook::chapters(pid)? {
                let md = crate::document::blocks_to_markdown(&crate::document::get_blocks(&d.id)?);
                if md.split_whitespace().count() > crate::ebook_write::NOTES_ONLY_WORDS {
                    continue;
                }
                let n = NewJob::new("ebook.write", format!("Tulis bab · {}", d.title), json!({ "doc_id": d.id, "words": a.get("words").cloned().unwrap_or(json!(1500)), "brief": "", "apply": false })).with_ref(pid);
                jobs.push(queue::submit(n)?);
            }
            Ok(json!({ "queued": jobs.len(), "jobs": jobs }))
        }
        "ebook_cover" => {
            let pid = s(a, "project_id")?;
            let mut meta = ebook::get_meta(pid)?;
            let dest = crate::paths::data_dir().join("ebook").join(pid);
            if let Some(asset) = a.get("asset").and_then(|v| v.as_str()).filter(|v| !v.is_empty()) {
                let u = crate::assets::use_asset(asset, None, "ebook", pid, Some(&dest))?;
                meta.cover_image = u.copied_to.clone().unwrap_or(u.path.clone());
            } else {
                let p = a.get("path").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                if p.is_empty() {
                    meta.cover_image.clear();
                } else {
                    let src = std::path::PathBuf::from(&p);
                    if !src.is_file() {
                        return Err(StudioError::NotFound(p));
                    }
                    std::fs::create_dir_all(&dest)?;
                    let to_path = dest.join(src.file_name().unwrap_or_default());
                    std::fs::copy(&src, &to_path)?;
                    meta.cover_image = to_path.to_string_lossy().into();
                }
            }
            ebook::save_meta(pid, &meta)?;
            Ok(json!({ "cover_image": meta.cover_image }))
        }
        "ebook_export" => {
            let p = crate::book_export::export_book(s(a, "project_id")?, s(a, "format")?)?;
            Ok(json!({ "path": p }))
        }
        _ => Err(StudioError::NotFound(format!("tool {name}"))),
    }
}

fn submit(n: NewJob, a: &Value) -> Result<Value, StudioError> {
    if crate::api::wants_wait(a) {
        return to(queue::run_now(n)?);
    }
    let j = queue::submit(n)?;
    finish_or_wait(&j.id, a)
}

/// Called by the queue for `ebook.*` jobs.
pub fn run_job(ctx: &JobCtx, kind: &str, a: &Value) -> Result<Value, StudioError> {
    let pid = || s(a, "project_id");
    match kind {
        "ebook.publish" => {
            let pid = pid()?;
            ctx.progress(0.1, "menulis bab ke repo");
            let meta = ebook::get_meta(pid)?;
            to(ebook::publish(pid, meta, a.get("force").and_then(|v| v.as_bool()).unwrap_or(false))?)
        }
        "ebook.build" => {
            let pid = pid()?;
            ctx.progress(0.05, "menjalankan engine fathbook");
            let targets: Option<Vec<String>> = a.get("targets").and_then(|v| serde_json::from_value(v.clone()).ok());
            let r = ebook::build(pid, targets)?;
            if !r.finished {
                return Err(StudioError::Export(format!("the book build did not finish (exit {}): see {}", r.exit_code, r.log_path)));
            }
            to(r)
        }
        "ebook.write" => crate::ebook_write::run_job(ctx, a),
        k => Err(StudioError::NotFound(format!("job kind {k}"))),
    }
}
