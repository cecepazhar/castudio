//! PowerPoint export for Presentation Studio: native, editable PPTX (text boxes, bullets, the brand's colours, fonts
//! and logo), written as a plain OOXML package with no template file.
//!
//! * Pitch deck: one slide per `---` segment; the first heading of a segment is the slide title, the first segment
//!   is the cover.
//! * Proposal / SPK: a cover slide, then one slide per section (`##` heading or `---`).
//! * `{{variables}}` are filled like the HTML/PDF export; `[ISI: ...]` hints stay visible in the accent colour.
use crate::document::{get_blocks, get_document, Block};
use crate::error::StudioError;
use crate::pitch::{self, DocBrand};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;

const W: i64 = 12_192_000; // 16:9 in EMU
const H: i64 = 6_858_000;

fn x(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn hex(c: &str, fallback: &str) -> String {
    let h = c.trim().trim_start_matches('#');
    let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect::<String>() } else { h.to_string() };
    if h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()) { h.to_uppercase() } else { fallback.into() }
}

fn font(f: &str) -> String {
    let f = f.trim();
    if f.is_empty() { "Calibri".into() } else { x(f) }
}

/// One paragraph of a text box.
#[derive(Debug, Clone, PartialEq)]
pub struct Para {
    pub text: String,
    pub bullet: bool,
    /// hundredths of a point
    pub size: u32,
    pub bold: bool,
    pub italic: bool,
    pub accent: bool,
    pub mono: bool,
}

impl Para {
    fn new(text: &str, size: u32) -> Self {
        Para { text: text.into(), bullet: false, size, bold: false, italic: false, accent: false, mono: false }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Slide {
    pub title: String,
    pub body: Vec<Para>,
    pub cover: bool,
}

fn strip_list(line: &str) -> String {
    let t = line.trim_start();
    for m in ["- ", "* ", "+ "] {
        if let Some(r) = t.strip_prefix(m) {
            return r.to_string();
        }
    }
    if let Some((n, r)) = t.split_once(['.', ')'])
        && !n.is_empty()
        && n.chars().all(|c| c.is_ascii_digit())
    {
        return r.trim_start().to_string();
    }
    t.to_string()
}

fn paras_of(b: &Block, text: &str) -> Vec<Para> {
    match b.block_type.as_str() {
        "list" => text.lines().filter(|l| !l.trim().is_empty()).map(|l| Para { bullet: true, ..Para::new(&strip_list(l), 2000) }).collect(),
        "quote" => vec![Para { italic: true, ..Para::new(&format!("“{}”", text.trim()), 2200) }],
        "stat" => vec![Para { bold: true, accent: true, ..Para::new(text.trim(), 4400) }],
        "heading" => vec![Para { bold: true, ..Para::new(text.trim(), 2400) }],
        "callout" | "note" => vec![Para { italic: true, ..Para::new(text.trim(), 1800) }],
        "code" => text.lines().map(|l| Para { mono: true, ..Para::new(l, 1400) }).collect(),
        "image" | "slide_break" => vec![],
        _ => text.split("\n\n").filter(|p| !p.trim().is_empty()).map(|p| Para::new(&p.replace('\n', " "), 2000)).collect(),
    }
}

/// Slides for a document (pure: blocks + variables in, slides out).
pub fn slides_of(kind: &str, title: &str, blocks: &[Block], vars: &BTreeMap<String, String>) -> Vec<Slide> {
    let text = |b: &Block| pitch::apply_vars(&b.content, vars);
    let mut slides: Vec<Slide> = vec![];
    if kind == "pitchdeck" {
        let mut cur = Slide::default();
        let push = |cur: &mut Slide, slides: &mut Vec<Slide>| {
            if !cur.title.is_empty() || !cur.body.is_empty() {
                cur.cover = slides.is_empty();
                slides.push(std::mem::take(cur));
            }
        };
        for b in blocks {
            if b.block_type == "slide_break" {
                push(&mut cur, &mut slides);
                continue;
            }
            if b.block_type == "heading" && cur.title.is_empty() {
                cur.title = text(b).trim().to_string();
                continue;
            }
            cur.body.extend(paras_of(b, &text(b)));
        }
        push(&mut cur, &mut slides);
    } else {
        let mut cover = Slide { title: pitch::apply_vars(title, vars), cover: true, ..Default::default() };
        if let Some(k) = vars.get("klien").filter(|k| !k.trim().is_empty()) {
            cover.body.push(Para::new(&format!("Disiapkan untuk {k}"), 2200));
        }
        let who = [vars.get("brand").cloned().unwrap_or_default(), vars.get("tanggal").cloned().unwrap_or_default()].into_iter().filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join(" · ");
        if !who.is_empty() {
            cover.body.push(Para::new(&who, 1800));
        }
        slides.push(cover);
        let mut cur = Slide::default();
        for b in blocks {
            let is_section = b.block_type == "heading" && b.meta.trim() != "1" && b.meta.trim().parse::<u32>().unwrap_or(2) <= 2;
            if b.block_type == "slide_break" || is_section {
                if !cur.title.is_empty() || !cur.body.is_empty() {
                    slides.push(std::mem::take(&mut cur));
                }
                if is_section {
                    cur.title = text(b).trim().to_string();
                }
                continue;
            }
            if b.block_type == "heading" && b.meta.trim() == "1" {
                continue; // the document title, already on the cover
            }
            cur.body.extend(paras_of(b, &text(b)));
        }
        if !cur.title.is_empty() || !cur.body.is_empty() {
            slides.push(cur);
        }
    }
    slides
}

/// Text runs: `**bold**` toggles bold; `[ISI: ...]` and unfilled `{{var}}` are drawn in the accent colour.
fn runs(p: &Para, brand: &DocBrand) -> String {
    let ink = hex(&brand.color_ink, "111827");
    let accent = hex(&brand.color_accent, "10B981");
    let face = if p.mono { "Consolas".to_string() } else { font(&brand.font_body) };
    let mut out = String::new();
    let mut bold = p.bold;
    for (i, part) in p.text.split("**").enumerate() {
        if i > 0 {
            bold = !bold;
        }
        // split again around hints
        let mut rest = part;
        while !rest.is_empty() {
            let hint = [rest.find("[ISI:"), rest.find("{{")].into_iter().flatten().min();
            let (plain, hinted, after) = match hint {
                Some(0) => {
                    let end = if rest.starts_with("[ISI:") { rest.find(']').map(|e| e + 1) } else { rest.find("}}").map(|e| e + 2) }.unwrap_or(rest.len());
                    ("", &rest[..end], &rest[end..])
                }
                Some(h) => (&rest[..h], "", &rest[h..]),
                None => (rest, "", ""),
            };
            for (t, is_hint) in [(plain, false), (hinted, true)] {
                if t.is_empty() {
                    continue;
                }
                let color = if is_hint || p.accent { &accent } else { &ink };
                out.push_str(&format!(
                    "<a:r><a:rPr lang=\"id-ID\" sz=\"{}\" b=\"{}\" i=\"{}\" dirty=\"0\"><a:solidFill><a:srgbClr val=\"{color}\"/></a:solidFill><a:latin typeface=\"{face}\"/><a:cs typeface=\"{face}\"/></a:rPr><a:t>{}</a:t></a:r>",
                    p.size,
                    u8::from(bold),
                    u8::from(p.italic),
                    x(t)
                ));
            }
            rest = after;
        }
    }
    out
}

fn para_xml(p: &Para, brand: &DocBrand) -> String {
    let ppr = if p.bullet {
        format!("<a:pPr marL=\"342900\" indent=\"-342900\"><a:buClr><a:srgbClr val=\"{}\"/></a:buClr><a:buFont typeface=\"Arial\"/><a:buChar char=\"•\"/></a:pPr>", hex(&brand.color_primary, "5B21B6"))
    } else {
        "<a:pPr marL=\"0\" indent=\"0\"><a:buNone/></a:pPr>".to_string()
    };
    let r = runs(p, brand);
    format!("<a:p>{ppr}{r}<a:endParaRPr lang=\"id-ID\" sz=\"{}\" dirty=\"0\"/></a:p>", p.size)
}

fn text_box(id: u32, name: &str, off: (i64, i64), ext: (i64, i64), paras: &str, anchor: &str) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr>\
         <p:spPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr>\
         <p:txBody><a:bodyPr wrap=\"square\" lIns=\"91440\" tIns=\"45720\" rIns=\"91440\" bIns=\"45720\" anchor=\"{anchor}\"><a:normAutofit/></a:bodyPr><a:lstStyle/>{paras}</p:txBody></p:sp>",
        off.0, off.1, ext.0, ext.1
    )
}

fn rect(id: u32, off: (i64, i64), ext: (i64, i64), color: &str) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Accent {id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
         <p:spPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val=\"{color}\"/></a:solidFill><a:ln><a:noFill/></a:ln></p:spPr>\
         <p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"id-ID\"/></a:p></p:txBody></p:sp>",
        off.0, off.1, ext.0, ext.1
    )
}

fn picture(id: u32, rid: &str, off: (i64, i64), ext: (i64, i64)) -> String {
    format!(
        "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Logo\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr>\
         <p:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
         <p:spPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
        off.0, off.1, ext.0, ext.1
    )
}

const NS: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";

fn slide_xml(s: &Slide, n: usize, total: usize, brand: &DocBrand, logo: bool) -> String {
    let bg = hex(&brand.color_bg, "FFFFFF");
    let primary = hex(&brand.color_primary, "5B21B6");
    let mut shapes = String::new();
    let title_para = |size: u32| Para { bold: true, ..Para::new(&s.title, size) };
    let mut tp = String::new();
    let heading_font = font(&brand.font_heading);
    if !s.title.is_empty() {
        // title runs use the heading font
        tp = para_xml(&title_para(if s.cover { 4800 } else { 3200 }), brand).replace(&format!("typeface=\"{}\"", font(&brand.font_body)), &format!("typeface=\"{heading_font}\""));
        if !s.cover {
            tp = tp.replace(&format!("val=\"{}\"", hex(&brand.color_ink, "111827")), &format!("val=\"{primary}\""));
        }
    }
    let body: String = s.body.iter().map(|p| para_xml(p, brand)).collect();
    if s.cover {
        shapes.push_str(&rect(4, (0, 0), (228_600, H), &primary));
        shapes.push_str(&text_box(2, "Title", (762_000, 1_828_800), (W - 1_524_000, 1_600_200), &if tp.is_empty() { "<a:p><a:endParaRPr lang=\"id-ID\"/></a:p>".into() } else { tp }, "b"));
        if !body.is_empty() {
            shapes.push_str(&text_box(3, "Subtitle", (762_000, 3_505_200), (W - 1_524_000, 2_286_000), &body, "t"));
        }
    } else {
        shapes.push_str(&rect(4, (609_600, 1_295_400), (1_219_200, 54_864), &primary));
        shapes.push_str(&text_box(2, "Title", (609_600, 381_000), (W - 2_438_400, 914_400), &if tp.is_empty() { "<a:p><a:endParaRPr lang=\"id-ID\"/></a:p>".into() } else { tp }, "b"));
        shapes.push_str(&text_box(3, "Content", (609_600, 1_524_000), (W - 1_219_200, H - 2_286_000), &if body.is_empty() { "<a:p><a:endParaRPr lang=\"id-ID\"/></a:p>".into() } else { body }, "t"));
        let foot = if brand.footer.trim().is_empty() { brand.name.clone() } else { brand.footer.clone() };
        let foot_para = Para { ..Para::new(&format!("{}{}{n} / {total}", foot.trim(), if foot.trim().is_empty() { "" } else { "   ·   " }), 1100) };
        shapes.push_str(&text_box(5, "Footer", (609_600, H - 594_360), (W - 1_219_200, 365_760), &para_xml(&foot_para, brand), "ctr"));
    }
    if logo {
        shapes.push_str(&picture(6, "rId2", (W - 1_524_000, 228_600), (1_143_000, 571_500)));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sld {NS}><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{bg}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>\
         <p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
    )
}

fn theme_xml(brand: &DocBrand) -> String {
    let (p, a, ink, bg) = (hex(&brand.color_primary, "5B21B6"), hex(&brand.color_accent, "10B981"), hex(&brand.color_ink, "111827"), hex(&brand.color_bg, "FFFFFF"));
    let (hf, bf) = (font(&brand.font_heading), font(&brand.font_body));
    let solid = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let ln = |w: u32| format!("<a:ln w=\"{w}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:prstDash val=\"solid\"/><a:miter lim=\"800000\"/></a:ln>");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"CAStudio\"><a:themeElements>\
         <a:clrScheme name=\"CAStudio\"><a:dk1><a:srgbClr val=\"{ink}\"/></a:dk1><a:lt1><a:srgbClr val=\"{bg}\"/></a:lt1><a:dk2><a:srgbClr val=\"1F2937\"/></a:dk2><a:lt2><a:srgbClr val=\"F3F4F6\"/></a:lt2>\
         <a:accent1><a:srgbClr val=\"{p}\"/></a:accent1><a:accent2><a:srgbClr val=\"{a}\"/></a:accent2><a:accent3><a:srgbClr val=\"F59E0B\"/></a:accent3><a:accent4><a:srgbClr val=\"3B82F6\"/></a:accent4>\
         <a:accent5><a:srgbClr val=\"EF4444\"/></a:accent5><a:accent6><a:srgbClr val=\"6B7280\"/></a:accent6><a:hlink><a:srgbClr val=\"{p}\"/></a:hlink><a:folHlink><a:srgbClr val=\"{a}\"/></a:folHlink></a:clrScheme>\
         <a:fontScheme name=\"CAStudio\"><a:majorFont><a:latin typeface=\"{hf}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"{bf}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme>\
         <a:fmtScheme name=\"CAStudio\"><a:fillStyleLst>{solid}{solid}{solid}</a:fillStyleLst><a:lnStyleLst>{}{}{}</a:lnStyleLst>\
         <a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst>\
         <a:bgFillStyleLst>{solid}{solid}{solid}</a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>",
        ln(6350),
        ln(12700),
        ln(19050)
    )
}

fn master_xml() -> String {
    let lvl = |tag: &str| format!("<{tag}><a:lvl1pPr><a:defRPr sz=\"1800\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+mn-lt\"/></a:defRPr></a:lvl1pPr></{tag}>");
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg>\
         <p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld>\
         <p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>\
         <p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst><p:txStyles>{}{}{}</p:txStyles></p:sldMaster>",
        lvl("p:titleStyle"),
        lvl("p:bodyStyle"),
        lvl("p:otherStyle")
    )
}

fn layout_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sldLayout {NS} type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\"><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"
    )
}

fn rels(items: &[(&str, &str, &str)]) -> String {
    let r: String = items.iter().map(|(id, ty, target)| format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/{ty}\" Target=\"{target}\"/>")).collect();
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{r}</Relationships>")
}

fn logo_of(brand: &DocBrand) -> Option<(Vec<u8>, &'static str)> {
    let p = Path::new(brand.logo_path.trim());
    if brand.logo_path.trim().is_empty() || !p.is_file() {
        return None;
    }
    let ext = match p.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("png") => "png",
        Some("jpg") | Some("jpeg") => "jpeg",
        _ => return None, // SVG/WEBP logos are left out of PPTX (PowerPoint needs a raster fallback)
    };
    std::fs::read(p).ok().map(|b| (b, ext))
}

/// Write the slides as a .pptx package.
pub fn write(path: &Path, title: &str, slides: &[Slide], brand: &DocBrand) -> Result<(), StudioError> {
    if slides.is_empty() {
        return Err(StudioError::Validation("nothing to put on slides".into()));
    }
    let z = |e: zip::result::ZipError| StudioError::Export(e.to_string());
    let tmp = path.with_extension("pptx.part");
    let f = std::fs::File::create(&tmp)?;
    let mut zip = zip::ZipWriter::new(f);
    let o = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let logo = logo_of(brand);
    let n = slides.len();
    let mut put = |name: &str, body: &[u8]| -> Result<(), StudioError> {
        zip.start_file(name, o).map_err(z)?;
        zip.write_all(body)?;
        Ok(())
    };
    let slide_ct: String = (1..=n).map(|i| format!("<Override PartName=\"/ppt/slides/slide{i}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>")).collect();
    put("[Content_Types].xml", format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>\
         <Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/>\
         <Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/>\
         <Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/>\
         <Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>\
         <Override PartName=\"/ppt/presProps.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presProps+xml\"/>\
         <Override PartName=\"/ppt/viewProps.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.viewProps+xml\"/>\
         <Override PartName=\"/ppt/tableStyles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.tableStyles+xml\"/>\
         <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
         <Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>{slide_ct}</Types>"
    ).as_bytes())?;
    put("_rels/.rels", rels(&[
        ("rId1", "officeDocument/2006/relationships/officeDocument", "ppt/presentation.xml"),
        ("rId2", "package/2006/relationships/metadata/core-properties", "docProps/core.xml"),
        ("rId3", "officeDocument/2006/relationships/extended-properties", "docProps/app.xml"),
    ]).as_bytes())?;
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
    put("docProps/core.xml", format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
         <dc:title>{}</dc:title><dc:creator>{}</dc:creator><dcterms:created xsi:type=\"dcterms:W3CDTF\">{now}</dcterms:created><dcterms:modified xsi:type=\"dcterms:W3CDTF\">{now}</dcterms:modified></cp:coreProperties>",
        x(title), x(if brand.name.trim().is_empty() { "CAStudio" } else { brand.name.trim() })
    ).as_bytes())?;
    put("docProps/app.xml", format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>CAStudio</Application><Slides>{n}</Slides><PresentationFormat>Widescreen</PresentationFormat></Properties>"
    ).as_bytes())?;
    let sld_ids: String = (1..=n).map(|i| format!("<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 255 + i, i + 1)).collect();
    put("ppt/presentation.xml", format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:presentation {NS} saveSubsetFonts=\"1\"><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>\
         <p:sldIdLst>{sld_ids}</p:sldIdLst><p:sldSz cx=\"{W}\" cy=\"{H}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/><p:defaultTextStyle><a:lvl1pPr><a:defRPr sz=\"1800\"/></a:lvl1pPr></p:defaultTextStyle></p:presentation>"
    ).as_bytes())?;
    let mut prel: Vec<(String, String, String)> = vec![("rId1".into(), "officeDocument/2006/relationships/slideMaster".into(), "slideMasters/slideMaster1.xml".into())];
    for i in 1..=n {
        prel.push((format!("rId{}", i + 1), "officeDocument/2006/relationships/slide".into(), format!("slides/slide{i}.xml")));
    }
    let k = n + 2;
    prel.push((format!("rId{k}"), "officeDocument/2006/relationships/theme".into(), "theme/theme1.xml".into()));
    prel.push((format!("rId{}", k + 1), "officeDocument/2006/relationships/presProps".into(), "presProps.xml".into()));
    prel.push((format!("rId{}", k + 2), "officeDocument/2006/relationships/viewProps".into(), "viewProps.xml".into()));
    prel.push((format!("rId{}", k + 3), "officeDocument/2006/relationships/tableStyles".into(), "tableStyles.xml".into()));
    let prel_ref: Vec<(&str, &str, &str)> = prel.iter().map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str())).collect();
    put("ppt/_rels/presentation.xml.rels", rels(&prel_ref).as_bytes())?;
    put("ppt/presProps.xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:presentationPr {NS}/>").as_bytes())?;
    put("ppt/viewProps.xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:viewPr {NS}><p:normalViewPr><p:restoredLeft sz=\"15620\"/><p:restoredTop sz=\"94660\"/></p:normalViewPr><p:gridSpacing cx=\"76200\" cy=\"76200\"/></p:viewPr>").as_bytes())?;
    put("ppt/tableStyles.xml", b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<a:tblStyleLst xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" def=\"{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}\"/>")?;
    put("ppt/theme/theme1.xml", theme_xml(brand).as_bytes())?;
    put("ppt/slideMasters/slideMaster1.xml", master_xml().as_bytes())?;
    put("ppt/slideMasters/_rels/slideMaster1.xml.rels", rels(&[("rId1", "officeDocument/2006/relationships/slideLayout", "../slideLayouts/slideLayout1.xml"), ("rId2", "officeDocument/2006/relationships/theme", "../theme/theme1.xml")]).as_bytes())?;
    put("ppt/slideLayouts/slideLayout1.xml", layout_xml().as_bytes())?;
    put("ppt/slideLayouts/_rels/slideLayout1.xml.rels", rels(&[("rId1", "officeDocument/2006/relationships/slideMaster", "../slideMasters/slideMaster1.xml")]).as_bytes())?;
    let logo_name = logo.as_ref().map(|(_, e)| format!("logo.{e}"));
    if let (Some((bytes, _)), Some(name)) = (&logo, &logo_name) {
        put(&format!("ppt/media/{name}"), bytes)?;
    }
    for (i, s) in slides.iter().enumerate() {
        put(&format!("ppt/slides/slide{}.xml", i + 1), slide_xml(s, i + 1, n, brand, logo.is_some()).as_bytes())?;
        let mut r = vec![("rId1", "officeDocument/2006/relationships/slideLayout", "../slideLayouts/slideLayout1.xml".to_string())];
        if let Some(name) = &logo_name {
            r.push(("rId2", "officeDocument/2006/relationships/image", format!("../media/{name}")));
        }
        let r_ref: Vec<(&str, &str, &str)> = r.iter().map(|(a, b, c)| (*a, *b, c.as_str())).collect();
        put(&format!("ppt/slides/_rels/slide{}.xml.rels", i + 1), rels(&r_ref).as_bytes())?;
    }
    zip.finish().map_err(z)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Export a deck, proposal or SPK as PPTX into CAStudio's export folder.
pub fn export(doc_id: &str) -> Result<PathBuf, StudioError> {
    let doc = get_document(doc_id)?;
    if !pitch::KINDS.contains(&doc.doc_type.as_str()) {
        return Err(StudioError::Validation(format!("{} is not a deck, proposal or SPK", doc.title)));
    }
    let brand = pitch::get_brand(Some(&doc.project_id))?;
    let mut vars = pitch::builtin_vars(&brand);
    vars.extend(pitch::doc_vars(&doc).into_iter().filter(|(_, v)| !v.trim().is_empty()));
    let slides = slides_of(&doc.doc_type, &doc.title, &get_blocks(doc_id)?, &vars);
    let out = crate::paths::export_dir().join(format!("{}_{}.pptx", crate::export::sanitize_filename(&doc.title), doc.id));
    write(&out, &doc.title, &slides, &brand)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn b(kind: &str, content: &str, meta: &str) -> Block {
        Block { id: String::new(), document_id: String::new(), parent_id: None, block_type: kind.into(), position: 0, content: content.into(), meta: meta.into(), updated_at: 0 }
    }

    fn vars() -> BTreeMap<String, String> {
        [("produk", "CAStudio"), ("brand", "Fathforce"), ("tanggal", "19 Desember 2026"), ("klien", "PT Maju")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn deck_slides_follow_breaks_and_headings() {
        let blocks = vec![
            b("heading", "{{produk}}", "1"), b("paragraph", "Tagline", "{}"), b("slide_break", "", "{}"),
            b("heading", "Masalah", "2"), b("list", "- satu\n- **dua**\n3. tiga", "{}"), b("slide_break", "", "{}"),
            b("heading", "Pasar", "2"), b("stat", "[ISI: ukuran pasar]", "{}"), b("slide_break", "", "{}"),
        ];
        let s = slides_of("pitchdeck", "Deck", &blocks, &vars());
        assert_eq!(s.len(), 3);
        assert!(s[0].cover && s[0].title == "CAStudio");
        assert_eq!(s[1].title, "Masalah");
        assert_eq!(s[1].body.iter().map(|p| (p.text.as_str(), p.bullet)).collect::<Vec<_>>(), [("satu", true), ("**dua**", true), ("tiga", true)]);
        assert!(s[2].body[0].accent && s[2].body[0].size == 4400);
    }

    #[test]
    fn proposal_slides_per_section_with_cover() {
        let blocks = vec![b("heading", "Proposal", "1"), b("heading", "Latar", "2"), b("paragraph", "a\n\nb", "{}"), b("heading", "Rincian", "3"), b("heading", "Biaya", "2"), b("paragraph", "c", "{}")];
        let s = slides_of("proposal", "Proposal {{produk}}", &blocks, &vars());
        assert_eq!(s.iter().map(|x| x.title.as_str()).collect::<Vec<_>>(), ["Proposal CAStudio", "Latar", "Biaya"]);
        assert_eq!(s[0].body[0].text, "Disiapkan untuk PT Maju");
        assert_eq!(s[1].body.len(), 3, "two paragraphs + a sub-heading");
    }

    #[test]
    fn package_has_every_part_and_escapes_text() {
        let dir = std::env::temp_dir().join(format!("castudio-pptx-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let logo = dir.join("logo.png");
        std::fs::write(&logo, b"\x89PNG\r\n\x1a\nfake").unwrap();
        let brand = DocBrand { name: "Fath & Co".into(), logo_path: logo.to_string_lossy().into(), ..Default::default() };
        let slides = vec![
            Slide { title: "Judul <A>".into(), body: vec![Para::new("Halo & [ISI: angka]", 2000)], cover: true },
            Slide { title: "Dua".into(), body: vec![Para { bullet: true, ..Para::new("poin **tebal**", 2000) }], cover: false },
        ];
        let p = dir.join("t.pptx");
        write(&p, "Uji", &slides, &brand).unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&p).unwrap()).unwrap();
        for f in ["[Content_Types].xml", "_rels/.rels", "ppt/presentation.xml", "ppt/_rels/presentation.xml.rels", "ppt/slides/slide1.xml", "ppt/slides/slide2.xml", "ppt/slides/_rels/slide1.xml.rels", "ppt/slideMasters/slideMaster1.xml", "ppt/slideLayouts/slideLayout1.xml", "ppt/theme/theme1.xml", "ppt/media/logo.png", "docProps/core.xml", "docProps/app.xml"] {
            assert!(z.by_name(f).is_ok(), "{f} missing");
        }
        let mut s1 = String::new();
        z.by_name("ppt/slides/slide1.xml").unwrap().read_to_string(&mut s1).unwrap();
        assert!(s1.contains("Judul &lt;A&gt;") && s1.contains("Halo &amp; ") && s1.contains("[ISI: angka]") && s1.contains("r:embed=\"rId2\""));
        let mut s2 = String::new();
        z.by_name("ppt/slides/slide2.xml").unwrap().read_to_string(&mut s2).unwrap();
        assert!(s2.contains("<a:buChar char=\"•\"/>") && s2.contains("b=\"1\" i=\"0\" dirty=\"0\"><a:solidFill><a:srgbClr val=\"111827\"/></a:solidFill><a:latin typeface=\"Segoe UI\"/><a:cs typeface=\"Segoe UI\"/></a:rPr><a:t>tebal</a:t>"));
        let mut pres = String::new();
        z.by_name("ppt/presentation.xml").unwrap().read_to_string(&mut pres).unwrap();
        assert!(pres.contains("<p:sldId id=\"256\" r:id=\"rId2\"/><p:sldId id=\"257\" r:id=\"rId3\"/>"));
        assert!(write(&dir.join("e.pptx"), "x", &[], &brand).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
