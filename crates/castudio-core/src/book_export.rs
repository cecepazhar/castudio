//! Whole-book export for E-Book Studio: every chapter of a project, in book order, as one EPUB 3, HTML or Markdown
//! file. The EPUB is valid EPUB 3 (mimetype first and stored, container.xml, OPF with dcterms:modified, nav document,
//! one XHTML file per chapter, escaped text), so readers and validators accept it.
use crate::document::{blocks_to_markdown, get_blocks};
use crate::ebook;
use crate::error::StudioError;
use std::io::Write;
use std::path::PathBuf;
use zip::write::SimpleFileOptions;

pub struct Chapter {
    pub title: String,
    pub markdown: String,
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Inline Markdown (escaped first): **bold**, *italic*, `code`.
fn inline(s: &str) -> String {
    let e = esc(s);
    let mut out = String::new();
    let mut rest = e.as_str();
    // code spans first, so their content is not styled
    while let Some(i) = rest.find('`') {
        let (a, b) = rest.split_at(i);
        out.push_str(&style(a));
        let b = &b[1..];
        match b.find('`') {
            Some(j) => {
                out.push_str("<code>");
                out.push_str(&b[..j]);
                out.push_str("</code>");
                rest = &b[j + 1..];
            }
            None => {
                out.push('`');
                rest = b;
            }
        }
    }
    out.push_str(&style(rest));
    out
}

fn style(s: &str) -> String {
    fn pair(s: &str, mark: &str, tag: &str) -> String {
        let parts: Vec<&str> = s.split(mark).collect();
        let n = parts.len();
        if n < 3 {
            return s.to_string();
        }
        // complete pairs only; an unmatched last mark stays as text
        let marks_used = (n - 1) / 2 * 2;
        let mut out = String::new();
        for (i, p) in parts.iter().enumerate() {
            out.push_str(p);
            if i + 1 < n {
                if i < marks_used {
                    out.push_str(&if i % 2 == 0 { format!("<{tag}>") } else { format!("</{tag}>") });
                } else {
                    out.push_str(mark);
                }
            }
        }
        out
    }
    pair(&pair(s, "**", "strong"), "*", "em")
}

/// Block Markdown to XHTML (well-formed: every element closed). Headings, paragraphs, lists, quotes, code fences,
/// horizontal rules, and callouts written as `> TIP:` / `> WARNING:` / `> DANGER:` / `> NOTE:`.
pub fn md_to_xhtml(md: &str) -> String {
    let mut out = String::new();
    let mut para: Vec<String> = vec![];
    let mut list: Option<&'static str> = None;
    let mut quote: Vec<String> = vec![];
    let mut code: Option<Vec<String>> = None;
    let flush_para = |out: &mut String, para: &mut Vec<String>| {
        if !para.is_empty() {
            out.push_str(&format!("<p>{}</p>\n", para.iter().map(|l| inline(l)).collect::<Vec<_>>().join(" ")));
            para.clear();
        }
    };
    let flush_list = |out: &mut String, list: &mut Option<&'static str>| {
        if let Some(t) = list.take() {
            out.push_str(&format!("</{t}>\n"));
        }
    };
    let flush_quote = |out: &mut String, quote: &mut Vec<String>| {
        if quote.is_empty() {
            return;
        }
        let text = quote.join(" ");
        let up = text.to_uppercase();
        let kind = ["TIP", "WARNING", "DANGER", "NOTE"].into_iter().find(|k| up.starts_with(&format!("{k}:")));
        match kind {
            Some(k) => {
                let body = text[k.len() + 1..].trim();
                out.push_str(&format!("<aside class=\"callout {}\"><p><strong>{}</strong> {}</p></aside>\n", k.to_lowercase(), k, inline(body)));
            }
            None => out.push_str(&format!("<blockquote><p>{}</p></blockquote>\n", inline(&text))),
        }
        quote.clear();
    };
    for raw in md.lines() {
        if let Some(c) = code.as_mut() {
            if raw.trim_start().starts_with("```") {
                out.push_str(&format!("<pre><code>{}</code></pre>\n", esc(&c.join("\n"))));
                code = None;
            } else {
                c.push(raw.to_string());
            }
            continue;
        }
        let line = raw.trim();
        if line.starts_with("```") {
            flush_para(&mut out, &mut para);
            flush_list(&mut out, &mut list);
            flush_quote(&mut out, &mut quote);
            code = Some(vec![]);
            continue;
        }
        if line.is_empty() {
            flush_para(&mut out, &mut para);
            flush_list(&mut out, &mut list);
            flush_quote(&mut out, &mut quote);
            continue;
        }
        if let Some(q) = line.strip_prefix('>') {
            flush_para(&mut out, &mut para);
            flush_list(&mut out, &mut list);
            quote.push(q.trim().to_string());
            continue;
        }
        flush_quote(&mut out, &mut quote);
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
            flush_para(&mut out, &mut para);
            flush_list(&mut out, &mut list);
            // the chapter title is h1; headings inside a chapter start at h2
            let lvl = (hashes + 1).min(6);
            out.push_str(&format!("<h{lvl}>{}</h{lvl}>\n", inline(line[hashes..].trim())));
            continue;
        }
        if line == "---" || line == "***" {
            flush_para(&mut out, &mut para);
            flush_list(&mut out, &mut list);
            out.push_str("<hr/>\n");
            continue;
        }
        let bullet = line.strip_prefix("- ").or_else(|| line.strip_prefix("* "));
        let numbered = line.split_once(". ").filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).map(|(_, t)| t);
        if let Some((tag, text)) = bullet.map(|t| ("ul", t)).or(numbered.map(|t| ("ol", t))) {
            flush_para(&mut out, &mut para);
            if list != Some(tag) {
                flush_list(&mut out, &mut list);
                out.push_str(&format!("<{tag}>\n"));
                list = Some(tag);
            }
            out.push_str(&format!("<li>{}</li>\n", inline(text)));
            continue;
        }
        flush_list(&mut out, &mut list);
        para.push(line.to_string());
    }
    if let Some(c) = code {
        out.push_str(&format!("<pre><code>{}</code></pre>\n", esc(&c.join("\n"))));
    }
    flush_para(&mut out, &mut para);
    flush_list(&mut out, &mut list);
    flush_quote(&mut out, &mut quote);
    out
}

const CSS: &str = "body{font-family:Georgia,serif;line-height:1.6;margin:0 5%;color:#1f2937}h1,h2,h3{font-family:Helvetica,Arial,sans-serif;color:#111827}h1{font-size:1.6em;margin-top:2em}blockquote{border-left:4px solid #8b5cf6;margin:1em 0;padding-left:1em;color:#4b5563}pre{background:#f3f4f6;padding:.8em;white-space:pre-wrap}aside.callout{border:1px solid #d1d5db;border-left:5px solid #8b5cf6;padding:.3em .9em;margin:1em 0;border-radius:4px}aside.warning{border-left-color:#f59e0b}aside.danger{border-left-color:#ef4444}aside.tip{border-left-color:#10b981}.title{text-align:center;margin-top:30%}.title h1{font-size:2.2em}";

/// Chapters of a project in book order, as Markdown. A chapter's own leading `# Title` line is dropped (the title
/// is printed from the chapter name).
pub fn chapters_of(project_id: &str) -> Result<Vec<Chapter>, StudioError> {
    let mut v = vec![];
    for d in ebook::chapters(project_id)? {
        let md = blocks_to_markdown(&get_blocks(&d.id)?);
        let md = match md.trim_start().strip_prefix("# ") {
            Some(rest) if rest.lines().next().map(|l| l.trim() == d.title.trim()).unwrap_or(false) => rest.split_once('\n').map(|x| x.1.to_string()).unwrap_or_default(),
            _ => md,
        };
        v.push(Chapter { title: d.title, markdown: md });
    }
    if v.is_empty() {
        return Err(StudioError::Validation("this project has no chapters yet".into()));
    }
    Ok(v)
}

pub fn write_markdown(title: &str, author: &str, ch: &[Chapter]) -> String {
    let mut s = format!("# {title}\n\n");
    if !author.is_empty() {
        s.push_str(&format!("*{author}*\n\n"));
    }
    for c in ch {
        s.push_str(&format!("\n# {}\n\n{}\n", c.title, c.markdown.trim()));
    }
    s
}

pub fn write_html(title: &str, author: &str, lang: &str, ch: &[Chapter]) -> String {
    let toc: String = ch.iter().enumerate().map(|(i, c)| format!("<li><a href=\"#ch{}\">{}</a></li>", i + 1, esc(&c.title))).collect();
    let body: String = ch.iter().enumerate().map(|(i, c)| format!("<section id=\"ch{}\"><h1>{}</h1>\n{}</section>\n", i + 1, esc(&c.title), md_to_xhtml(&c.markdown))).collect();
    format!(
        "<!DOCTYPE html>\n<html lang=\"{lang}\"><head><meta charset=\"utf-8\"/><title>{t}</title><style>{CSS} section{{page-break-before:always}}</style></head><body><div class=\"title\"><h1>{t}</h1><p>{a}</p></div><nav><h2>Daftar Isi</h2><ol>{toc}</ol></nav>{body}</body></html>",
        t = esc(title),
        a = esc(author)
    )
}

pub fn write_epub(path: &std::path::Path, title: &str, author: &str, lang: &str, ch: &[Chapter]) -> Result<(), StudioError> {
    write_epub_with_cover(path, title, author, lang, ch, None)
}

fn image_type(p: &std::path::Path) -> Option<(&'static str, &'static str)> {
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("jpg") | Some("jpeg") => Some(("jpg", "image/jpeg")),
        Some("png") => Some(("png", "image/png")),
        Some("webp") => Some(("webp", "image/webp")),
        Some("gif") => Some(("gif", "image/gif")),
        _ => None,
    }
}

/// EPUB 3 with an optional cover picture (manifest `cover-image`, a cover page first in the spine).
pub fn write_epub_with_cover(path: &std::path::Path, title: &str, author: &str, lang: &str, ch: &[Chapter], cover: Option<&std::path::Path>) -> Result<(), StudioError> {
    let cover = cover.filter(|c| c.is_file()).and_then(|c| image_type(c).map(|t| (c, t)));
    let z = |e: zip::result::ZipError| StudioError::Export(e.to_string());
    let f = std::fs::File::create(path)?;
    let mut zip = zip::ZipWriter::new(f);
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflate = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("mimetype", stored).map_err(z)?;
    zip.write_all(b"application/epub+zip")?;
    zip.start_file("META-INF/container.xml", deflate).map_err(z)?;
    zip.write_all(br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#)?;
    let uid = uuid::Uuid::new_v4();
    let modified = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    let mut manifest: String = (1..=ch.len()).map(|i| format!("<item id=\"c{i}\" href=\"c{i}.xhtml\" media-type=\"application/xhtml+xml\"/>")).collect();
    let mut spine_head = String::new();
    if let Some((_, (ext, mime))) = cover {
        manifest.push_str(&format!("<item id=\"cover-img\" href=\"cover.{ext}\" media-type=\"{mime}\" properties=\"cover-image\"/><item id=\"cover\" href=\"cover.xhtml\" media-type=\"application/xhtml+xml\"/>"));
        spine_head.push_str("<itemref idref=\"cover\"/>");
    }
    let spine: String = (1..=ch.len()).map(|i| format!("<itemref idref=\"c{i}\"/>")).collect();
    let opf = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id" xml:lang="{lang}">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="pub-id">urn:uuid:{uid}</dc:identifier><dc:title>{t}</dc:title><dc:creator>{a}</dc:creator><dc:language>{lang}</dc:language><meta property="dcterms:modified">{modified}</meta></metadata>
<manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="css" href="style.css" media-type="text/css"/><item id="title" href="title.xhtml" media-type="application/xhtml+xml"/>{manifest}</manifest>
<spine>{spine_head}<itemref idref="title"/><itemref idref="nav"/>{spine}</spine>
</package>"#,
        t = esc(title),
        a = esc(if author.is_empty() { "CAStudio" } else { author })
    );
    zip.start_file("OEBPS/content.opf", deflate).map_err(z)?;
    zip.write_all(opf.as_bytes())?;
    zip.start_file("OEBPS/style.css", deflate).map_err(z)?;
    zip.write_all(CSS.as_bytes())?;
    let page = |t: &str, body: &str, extra_ns: &str| {
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"{extra_ns} xml:lang=\"{lang}\" lang=\"{lang}\"><head><meta charset=\"utf-8\"/><title>{}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/></head><body>{body}</body></html>", esc(t))
    };
    if let Some((src, (ext, _))) = cover {
        zip.start_file(format!("OEBPS/cover.{ext}"), stored).map_err(z)?;
        zip.write_all(&std::fs::read(src)?)?;
        zip.start_file("OEBPS/cover.xhtml", deflate).map_err(z)?;
        zip.write_all(page(title, &format!("<div style=\"text-align:center\"><img src=\"cover.{ext}\" alt=\"{}\" style=\"max-width:100%;max-height:100%\"/></div>", esc(title)), "").as_bytes())?;
    }
    zip.start_file("OEBPS/title.xhtml", deflate).map_err(z)?;
    zip.write_all(page(title, &format!("<div class=\"title\"><h1>{}</h1><p>{}</p></div>", esc(title), esc(author)), "").as_bytes())?;
    let toc: String = ch.iter().enumerate().map(|(i, c)| format!("<li><a href=\"c{}.xhtml\">{}</a></li>", i + 1, esc(&c.title))).collect();
    zip.start_file("OEBPS/nav.xhtml", deflate).map_err(z)?;
    zip.write_all(page("Daftar Isi", &format!("<nav epub:type=\"toc\" id=\"toc\"><h1>Daftar Isi</h1><ol>{toc}</ol></nav>"), " xmlns:epub=\"http://www.idpf.org/2007/ops\"").as_bytes())?;
    for (i, c) in ch.iter().enumerate() {
        zip.start_file(format!("OEBPS/c{}.xhtml", i + 1), deflate).map_err(z)?;
        zip.write_all(page(&c.title, &format!("<section><h1>{}</h1>\n{}</section>", esc(&c.title), md_to_xhtml(&c.markdown)), "").as_bytes())?;
    }
    zip.finish().map_err(z)?;
    Ok(())
}

/// Export a project's whole book. Returns the file written (in CAStudio's export folder; never overwrites).
pub fn export_book(project_id: &str, format: &str) -> Result<PathBuf, StudioError> {
    let ch = chapters_of(project_id)?;
    let meta = ebook::get_meta(project_id).ok();
    let project = crate::project::get_project(project_id)?;
    let title = meta.as_ref().map(|m| m.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or(project.title.clone());
    let author = meta.as_ref().map(|m| m.author.clone()).unwrap_or_default();
    let lang = meta.as_ref().map(|m| m.lang.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| "id".into());
    let stem = crate::export::sanitize_filename(&title);
    let dir = crate::paths::export_dir();
    let ext = match format {
        "epub" => "epub",
        "html" => "html",
        "md" | "markdown" => "md",
        f => return Err(StudioError::Validation(format!("unknown format '{f}' (epub, html, md)"))),
    };
    let mut path = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    let cover = meta.as_ref().map(|m| PathBuf::from(&m.cover_image)).filter(|p| !p.as_os_str().is_empty() && p.is_file());
    match ext {
        "epub" => write_epub_with_cover(&path, &title, &author, &lang, &ch, cover.as_deref())?,
        "html" => {
            let mut html = write_html(&title, &author, &lang, &ch);
            if let Some(c) = cover.as_deref().filter(|c| image_type(c).is_some()) {
                let name = format!("{}-cover.{}", path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), image_type(c).map(|t| t.0).unwrap_or("jpg"));
                std::fs::copy(c, dir.join(&name))?;
                html = html.replacen("<div class=\"title\">", &format!("<div class=\"title\"><img src=\"{}\" alt=\"cover\" style=\"max-width:60%\"/>", esc(&name)), 1);
            }
            std::fs::write(&path, html)?
        }
        _ => std::fs::write(&path, write_markdown(&title, &author, &ch))?,
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn markdown_becomes_wellformed_xhtml() {
        let x = md_to_xhtml("## Judul <b>\n\nPara **tebal** dan *miring* & `kode <x>`.\n\n- satu\n- dua\n\n1. a\n2. b\n\n> TIP: catat ini\n\n> kutipan\n\n```\nfn x() < 1\n```\n\n---\n");
        assert!(x.contains("<h3>Judul &lt;b&gt;</h3>"), "{x}");
        assert!(x.contains("<strong>tebal</strong>") && x.contains("<em>miring</em>") && x.contains("&amp;"));
        assert!(x.contains("<code>kode &lt;x&gt;</code>"));
        assert!(x.contains("<ul>\n<li>satu</li>\n<li>dua</li>\n</ul>") && x.contains("<ol>"));
        assert!(x.contains("<aside class=\"callout tip\"><p><strong>TIP</strong> catat ini</p></aside>"));
        assert!(x.contains("<blockquote><p>kutipan</p></blockquote>"));
        assert!(x.contains("<pre><code>fn x() &lt; 1</code></pre>") && x.contains("<hr/>"));
    }

    #[test]
    fn epub_has_the_required_parts() {
        let dir = std::env::temp_dir().join(format!("castudio-epub-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("b.epub");
        let ch = vec![Chapter { title: "Bab 1 & Awal".into(), markdown: "Halo **dunia**.".into() }, Chapter { title: "Bab 2".into(), markdown: "- a\n- b".into() }];
        let cover = dir.join("c.png");
        std::fs::write(&cover, b"\x89PNG fake").unwrap();
        write_epub_with_cover(&p, "Buku <Uji>", "Cecep", "id", &ch, Some(&cover)).unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
        assert_eq!(z.by_index(0).unwrap().name(), "mimetype");
        assert_eq!(z.by_index(0).unwrap().compression(), zip::CompressionMethod::Stored);
        for f in ["META-INF/container.xml", "OEBPS/content.opf", "OEBPS/nav.xhtml", "OEBPS/c1.xhtml", "OEBPS/c2.xhtml", "OEBPS/title.xhtml", "OEBPS/style.css", "OEBPS/cover.png", "OEBPS/cover.xhtml"] {
            assert!(z.by_name(f).is_ok(), "missing {f}");
        }
        let mut opf = String::new();
        z.by_name("OEBPS/content.opf").unwrap().read_to_string(&mut opf).unwrap();
        assert!(opf.contains("dcterms:modified") && opf.contains("properties=\"nav\"") && opf.contains("Buku &lt;Uji&gt;"));
        assert!(opf.contains("properties=\"cover-image\"") && opf.contains("<spine><itemref idref=\"cover\"/>"));
        let mut c1 = String::new();
        z.by_name("OEBPS/c1.xhtml").unwrap().read_to_string(&mut c1).unwrap();
        assert!(c1.contains("Bab 1 &amp; Awal") && c1.contains("<strong>dunia</strong>"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
