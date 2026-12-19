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
        t("ebook_export", "Export the whole book (all chapters in order) as epub, html or md into CAStudio's export folder.", obj(json!({ "project_id": pid, "format": { "type": "string", "enum": ["epub", "html", "md"] } }), &["project_id", "format"])),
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
    let pid = s(a, "project_id")?;
    match kind {
        "ebook.publish" => {
            ctx.progress(0.1, "menulis bab ke repo");
            let meta = ebook::get_meta(pid)?;
            to(ebook::publish(pid, meta, a.get("force").and_then(|v| v.as_bool()).unwrap_or(false))?)
        }
        "ebook.build" => {
            ctx.progress(0.05, "menjalankan engine fathbook");
            let targets: Option<Vec<String>> = a.get("targets").and_then(|v| serde_json::from_value(v.clone()).ok());
            let r = ebook::build(pid, targets)?;
            if !r.finished {
                return Err(StudioError::Export(format!("the book build did not finish (exit {}): see {}", r.exit_code, r.log_path)));
            }
            to(r)
        }
        k => Err(StudioError::NotFound(format!("job kind {k}"))),
    }
}
