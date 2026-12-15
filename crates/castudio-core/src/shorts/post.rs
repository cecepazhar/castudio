//! Finishing: captions, end card, sound (beds + stems + voice with ducking), loudness, encode, QA.
//! Captions and the end card are drawn here, not in the scene, so changing a word or the domain
//! never needs the picture rendered again.
use super::kit::{self, args, ffmpeg, log};
use super::voice::beat_file;
use super::{episode_dir, get_brand, load, output_path, rel, save, BrandKit, Episode, FPS, H, W};
use crate::error::StudioError;
use serde::Serialize;
use std::path::{Path, PathBuf};

fn ass_time(t: f32) -> String {
    let t = t.max(0.0);
    let cs = (t * 100.0).round() as u64;
    format!("{}:{:02}:{:02}.{:02}", cs / 360000, (cs / 6000) % 60, (cs / 100) % 60, cs % 100)
}

/// "#1f8f84" -> ASS "&H00848F1F&" (BGR)
fn ass_color(hex: &str) -> String {
    let h = hex.trim_start_matches('#');
    if h.len() != 6 {
        return "&H00FFFFFF&".into();
    }
    format!("&H00{}{}{}&", &h[4..6], &h[2..4], &h[0..2]).to_uppercase()
}

fn caption_ass(text: &str, accent: &str) -> String {
    text.replace('{', "(")
        .replace('}', ")")
        .replace("<br>", "\\N")
        .replace("<br/>", "\\N")
        .replace("\n", "\\N")
        .replace("<b>", &format!("{{\\c{}}}", ass_color(accent)))
        .replace("</b>", "{\\c&H00FFFFFF&}")
}

pub fn write_captions(ep: &Episode, brand: &BrandKit, file: &Path) -> Result<usize, StudioError> {
    let mut s = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {W}\nPlayResY: {H}\nWrapStyle: 0\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Cap,{font},70,&H00FFFFFF,&H00FFFFFF,&H00221C22,&H64000000,-1,0,0,0,100,100,0,0,1,6,2,2,150,210,690,1\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        font = if brand.caption_font.is_empty() { "Poppins" } else { &brand.caption_font }
    );
    let mut n = 0;
    for b in &ep.beats {
        if b.caption.trim().is_empty() || (ep.end_card.enabled && ep.end_card.append <= 0.0 && b.start >= ep.end_card.at - 0.05) {
            continue;
        }
        let end = if ep.end_card.enabled && ep.end_card.append <= 0.0 { b.end.min(ep.end_card.at) } else { b.end };
        s.push_str(&format!("Dialogue: 0,{},{},Cap,,0,0,0,,{{\\fad(220,220)}}{}\n", ass_time(b.start), ass_time(end), caption_ass(b.caption.trim(), &brand.color_primary)));
        n += 1;
    }
    std::fs::write(file, s)?;
    Ok(n)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub fn file_url(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    if s.starts_with('/') { format!("file://{s}") } else { format!("file:///{s}") }
}

pub fn endcard_html(brand: &BrandKit) -> String {
    let font_dir = kit::sf_engine().map(|e| e.join("core/fonts"));
    let face = font_dir
        .map(|d| format!("@font-face{{font-family:Lora;font-weight:400 700;src:url('{}')}}@font-face{{font-family:Poppins;font-weight:700;src:url('{}')}}", file_url(&d.join("Lora-Variable.ttf")), file_url(&d.join("Poppins-Bold.ttf"))))
        .unwrap_or_default();
    let logo = if brand.logo_path.is_empty() || !Path::new(&brand.logo_path).exists() {
        String::new()
    } else {
        format!("<img class=\"logo\" src=\"{}\">", file_url(Path::new(&brand.logo_path)))
    };
    let opt = |cls: &str, v: &str| if v.trim().is_empty() { String::new() } else { format!("<div class=\"{cls}\">{}</div>", esc(v)) };
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><style>{face}
html,body{{margin:0;width:{W}px;height:{H}px;background:transparent}}
.dim{{position:absolute;inset:0;background:rgba(10,12,18,.38)}}
.card{{position:absolute;left:150px;top:300px;width:700px;box-sizing:border-box;padding:46px 40px 40px;border-radius:18px;
background:{card};color:{ink};text-align:center;font-family:Lora,Georgia,serif;box-shadow:0 30px 60px rgba(0,0,0,.35),0 4px 0 rgba(0,0,0,.08)}}
.logo{{width:168px;height:168px;object-fit:contain;display:block;margin:0 auto 18px}}
.name{{font-weight:700;font-size:84px;line-height:1;letter-spacing:-1px}}
.tag{{font-style:italic;font-size:38px;line-height:1.3;margin:20px 0 22px;opacity:.85}}
.rule{{width:190px;height:3px;background:{ink};opacity:.15;margin:0 auto 26px}}
.badge{{display:inline-block;background:{primary};color:#fff;font-weight:700;font-size:34px;padding:8px 30px;border-radius:40px}}
.plat{{font-size:32px;margin:16px 0 0;opacity:.8}}
.cta{{font-size:32px;margin-top:26px;opacity:.8}}
.domain{{font-weight:700;font-size:52px;color:{primary};margin-top:2px;word-break:break-all}}
.url{{font-family:monospace;font-size:27px;margin-top:12px;opacity:.7}}
.by{{font-size:30px;margin-top:16px;opacity:.85}}
</style></head><body><div class="dim"></div><div class="card">{logo}
<div class="name">{name}</div>{tag}<div class="rule"></div>{badge}{plat}{cta}{domain}{url}{by}</div></body></html>"#,
        card = brand.color_card,
        ink = brand.color_ink,
        primary = brand.color_primary,
        name = esc(&brand.name),
        tag = opt("tag", &brand.tagline),
        badge = if brand.badge.trim().is_empty() { String::new() } else { format!("<span class=\"badge\">{}</span>", esc(&brand.badge)) },
        plat = opt("plat", &brand.platforms),
        cta = opt("cta", &brand.cta),
        domain = opt("domain", &brand.domain),
        url = opt("url", &brand.secondary_url),
        by = if brand.studio.trim().is_empty() { String::new() } else { format!("<div class=\"by\">by <b>{}</b></div>", esc(&brand.studio)) },
    )
}

pub const SHOT_JS: &str = r#"
const fs = require('fs');
const { chromium } = require('playwright');
const [url, out] = process.argv.slice(2);
async function launch() {
  const args = ['--allow-file-access-from-files'];
  const tries = [];
  if (process.env.CHROME) tries.push({ executablePath: process.env.CHROME });
  tries.push({}, { channel: 'chrome' });
  for (const p of ['/usr/bin/google-chrome', '/usr/bin/chromium-browser', '/usr/bin/chromium', '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
                   'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe', 'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe'])
    if (fs.existsSync(p)) tries.push({ executablePath: p });
  let last;
  for (const o of tries) { try { return await chromium.launch({ ...o, args }); } catch (e) { last = e; } }
  throw new Error('no usable Chromium (set CHROME=/path/to/chrome): ' + (last && last.message.split('\n')[0]));
}
(async () => {
  const b = await launch();
  const p = await b.newPage({ viewport: { width: 1080, height: 1920 } });
  await p.goto(url); await p.evaluate(() => document.fonts.ready); await p.waitForTimeout(250);
  await p.screenshot({ path: out, omitBackground: true });
  await b.close();
})().catch(e => { console.error(e.message); process.exit(1); });
"#;

/// Render the end card to a transparent 1080x1920 PNG with headless Chromium (playwright from the kit).
pub fn render_endcard(dir: &Path, brand: &BrandKit) -> Result<PathBuf, StudioError> {
    if brand.name.trim().is_empty() {
        return Err(StudioError::Validation("the brand kit has no name; fill it in (or turn the end card off)".into()));
    }
    let tools = dir.join(".tools");
    std::fs::create_dir_all(&tools)?;
    let html = dir.join("qa/endcard.html");
    std::fs::write(&html, endcard_html(brand))?;
    std::fs::write(tools.join("shot.js"), SHOT_JS)?;
    let png = dir.join("qa/endcard.png");
    let np = kit::node_path().ok_or_else(|| StudioError::Media("playwright not found (install the stick-figure kit)".into()))?;
    kit::run(dir, dir, "node", &[tools.join("shot.js").to_string_lossy().into(), file_url(&html), png.to_string_lossy().into()], &[("NODE_PATH".into(), np.to_string_lossy().into())])?;
    Ok(png)
}

fn ramp(a: f32, b: f32) -> String {
    format!("clip((t-{a:.3})/{:.3},0,1)", (b - a).max(0.01))
}

fn fall(a: f32, b: f32) -> String {
    format!("(1-clip((t-{a:.3})/{:.3},0,1))", (b - a).max(0.01))
}

#[derive(Debug, Serialize, Clone)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct QaReport {
    pub ok: bool,
    pub output: String,
    pub duration: f32,
    pub loudness_lufs: Option<f32>,
    pub true_peak_db: Option<f32>,
    pub contact_sheet: String,
    pub checks: Vec<Check>,
}

/// Caption, card, mix and encode `render/film.mp4` into `out/<id>.mp4`, then check it.
pub fn finish(id: &str) -> Result<QaReport, StudioError> {
    let ep = load(id)?;
    let dir = episode_dir(id)?;
    let film = dir.join("render/film.mp4");
    if !film.exists() {
        return Err(StudioError::Validation(format!(
            "no picture yet: {} must be made first ({})",
            rel(&dir, &film),
            if ep.style.is_engine() { "run the stick-figure build" } else { "the agent renders the scene, see AGENT_BRIEF.md" }
        )));
    }
    let brand = get_brand(ep.project_id.as_deref())?;
    let ff = ffmpeg();
    let film_len = kit::duration(&film)?;
    let append = if ep.end_card.enabled { ep.end_card.append.max(0.0) } else { 0.0 };
    let total = film_len + append;
    let card_at = if append > 0.0 { film_len } else { ep.end_card.at };
    log(&dir, &format!("finish: film {film_len:.2} s, total {total:.2} s"));

    let mut a: Vec<String> = args(&["-v", "error", "-y", "-i", "render/film.mp4"]);
    let mut n = 1usize;
    // ---- picture
    let mut vchain = String::from("[0:v]");
    let mut vf = vec![format!("fps={FPS}"), format!("scale={W}:{H}:force_original_aspect_ratio=increase"), format!("crop={W}:{H}"), "setsar=1".to_string()];
    if append > 0.0 {
        vf.push(format!("tpad=stop_mode=clone:stop_duration={append:.3}"));
    }
    if ep.burn_captions && write_captions(&ep, &brand, &dir.join("qa/captions.ass"))? > 0 {
        let fonts = kit::sf_engine().map(|e| e.join("core/fonts")).filter(|p| p.exists());
        match fonts {
            Some(f) => vf.push(format!("ass=qa/captions.ass:fontsdir='{}'", f.to_string_lossy().replace('\\', "/").replace(':', "\\:"))),
            None => vf.push("ass=qa/captions.ass".into()),
        }
    }
    vchain.push_str(&vf.join(","));
    if ep.end_card.enabled {
        render_endcard(&dir, &brand)?;
        a.extend(args(&["-loop", "1", "-framerate", &FPS.to_string(), "-t", &format!("{total:.3}"), "-i", "qa/endcard.png"]));
        vchain.push_str(&format!("[base];[{n}:v]format=rgba,fade=in:st={card_at:.3}:d=0.6:alpha=1[card];[base][card]overlay=0:0:enable='gte(t,{card_at:.3})'[v]"));
        n += 1;
    } else {
        vchain.push_str("[v]");
    }

    // ---- sound
    let mut ducked: Vec<String> = vec![];
    let mut graph: Vec<String> = vec![vchain];
    if kit::has_audio(&film) {
        graph.push(format!("[0:a]aresample=48000,aformat=channel_layouts=stereo,apad=whole_dur={total:.3}[film]"));
        // a stick-figure reel already carries its voice and music: it is the main track, not a bed
        if ep.style.is_engine() {
            ducked.push("__main".into());
        } else {
            ducked.push("[film]".into());
        }
    }
    for (i, bed) in ep.beds.iter().enumerate() {
        let p = Path::new(&bed.file);
        let p = if p.is_absolute() { p.to_path_buf() } else { Path::new(&brand.sound_dir).join(p) };
        if !p.exists() {
            log(&dir, &format!("finish: bed {} not found, skipped", bed.file));
            continue;
        }
        a.extend(args(&["-stream_loop", "-1", "-i"]));
        a.push(p.to_string_lossy().into());
        let to = bed.to.min(total);
        graph.push(format!(
            "[{n}:a]aresample=48000,aformat=channel_layouts=stereo,atrim=0:{total:.3},volume='{g}*{r}*{f}':eval=frame[bed{i}]",
            g = bed.gain,
            r = ramp(bed.from, bed.from + bed.fade),
            f = fall(to - bed.fade, to)
        ));
        ducked.push(format!("[bed{i}]"));
        n += 1;
    }
    // stems the scene logged next to the film (paper flaps, sfx)
    let mut stems: Vec<PathBuf> = std::fs::read_dir(dir.join("render"))?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "wav")).collect();
    stems.sort();
    for (i, s) in stems.iter().enumerate() {
        a.extend(args(&["-i", &format!("render/{}", s.file_name().unwrap().to_string_lossy())]));
        graph.push(format!("[{n}:a]aresample=48000,aformat=channel_layouts=stereo[stem{i}]"));
        ducked.push(format!("[stem{i}]"));
        n += 1;
    }
    // voice
    let mut vo_in = vec![];
    if !ep.style.is_engine() {
        let full = dir.join("vo/full.wav");
        if ep.voice.provider == "file" && full.exists() {
            a.extend(args(&["-i", "vo/full.wav"]));
            graph.push(format!("[{n}:a]aresample=48000,aformat=channel_layouts=stereo[vo0]"));
            vo_in.push("[vo0]".to_string());
            n += 1;
        } else {
            for (i, b) in ep.beats.iter().enumerate().filter(|(_, b)| !b.vo.trim().is_empty()) {
                if !beat_file(&dir, &b.id).exists() {
                    if ep.voice.provider != "none" {
                        return Err(StudioError::Validation(format!("no voice for beat {} yet: run the voice step", b.id)));
                    }
                    continue;
                }
                let ms = (b.start * 1000.0).round() as i64;
                a.extend(args(&["-i", &format!("vo/{}.wav", b.id)]));
                graph.push(format!("[{n}:a]aresample=48000,aformat=channel_layouts=stereo,adelay={ms}|{ms}[vo{i}]"));
                vo_in.push(format!("[vo{i}]"));
                n += 1;
            }
        }
    }
    let main = ducked.iter().any(|d| d == "__main");
    let beds: Vec<&String> = ducked.iter().filter(|d| *d != "__main").collect();
    let fin = format!("atrim=0:{total:.3},loudnorm=I=-14:TP=-1.5:LRA=11,aresample=48000[a]");
    if !vo_in.is_empty() {
        graph.push(format!(
            "{}amix=inputs={}:normalize=0,highpass=f=80,acompressor=threshold=-20dB:ratio=3:attack=5:release=120:makeup=2,apad=whole_dur={total:.3},asplit[key][vomix]",
            vo_in.concat(),
            vo_in.len()
        ));
        if beds.is_empty() {
            graph.push(format!("[vomix]{fin}"));
            graph.push("[key]anullsink".into());
        } else {
            graph.push(format!("{}amix=inputs={}:normalize=0,volume=0.8[bedmix]", beds.iter().map(|s| s.as_str()).collect::<String>(), beds.len()));
            graph.push("[bedmix][key]sidechaincompress=threshold=0.025:ratio=5:attack=30:release=450[duck]".into());
            graph.push(format!("[duck][vomix]amix=inputs=2:normalize=0,{fin}"));
        }
    } else if main || !beds.is_empty() {
        let mut ins: Vec<String> = beds.iter().map(|s| s.to_string()).collect();
        if main {
            ins.insert(0, "[film]".into());
        }
        graph.push(format!("{}amix=inputs={}:normalize=0,{fin}", ins.concat(), ins.len()));
    } else {
        a.extend(args(&["-f", "lavfi", "-t", &format!("{total:.3}"), "-i", "anullsrc=r=48000:cl=stereo"]));
        graph.push(format!("[{n}:a]anull[a]"));
    }
    let out = output_path(id)?;
    std::fs::create_dir_all(out.parent().unwrap())?;
    let part = dir.join("out/.part.mp4");
    a.extend(args(&["-filter_complex", &graph.join(";\n"), "-map", "[v]", "-map", "[a]", "-t", &format!("{total:.3}")]));
    a.extend(kit::video_codec(&ff));
    a.extend(args(&["-r", &FPS.to_string(), "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", "out/.part.mp4"]));
    std::fs::write(dir.join("qa/ffmpeg-args.txt"), a.join("\n"))?;
    kit::run(&dir, &dir, &ff, &a, &[])?;
    std::fs::rename(&part, &out)?;
    let report = qa(&ep, &dir, &out, total)?;
    let mut ep = load(id)?;
    ep.approvals.final_ = false;
    save(&mut ep)?;
    Ok(report)
}

fn parse_after(s: &str, key: &str) -> Option<f32> {
    s.rsplit(key).next()?.split_whitespace().next()?.parse().ok()
}

pub fn qa(ep: &Episode, dir: &Path, out: &Path, expected: f32) -> Result<QaReport, StudioError> {
    let ff = ffmpeg();
    let mut checks = vec![];
    let dur = kit::duration(out)?;
    checks.push(Check { name: "duration".into(), ok: (dur - expected).abs() < 0.2, detail: format!("{dur:.2} s (expected {expected:.2})") });
    let banner = std::process::Command::new(&ff).args(["-hide_banner", "-i"]).arg(out).output().map(|o| String::from_utf8_lossy(&o.stderr).to_string()).unwrap_or_default();
    checks.push(Check { name: "frame size".into(), ok: banner.contains(&format!("{W}x{H}")), detail: format!("{W}x{H} expected") });
    checks.push(Check { name: "audio".into(), ok: banner.contains("Audio:"), detail: "AAC track".into() });
    let lo = std::process::Command::new(&ff).args(["-nostats", "-hide_banner", "-i"]).arg(out).args(["-af", "ebur128=peak=true", "-f", "null", "-"]).output().map(|o| String::from_utf8_lossy(&o.stderr).to_string()).unwrap_or_default();
    let summary = lo.rsplit("Summary:").next().unwrap_or("");
    let lufs = parse_after(summary.split("Loudness range").next().unwrap_or(""), "I:");
    let peak = parse_after(summary, "Peak:");
    if let Some(l) = lufs {
        checks.push(Check { name: "loudness".into(), ok: (-16.5..=-12.5).contains(&l), detail: format!("{l:.1} LUFS (target -14)") });
    }
    if let Some(p) = peak {
        checks.push(Check { name: "true peak".into(), ok: p <= -0.9, detail: format!("{p:.1} dBFS") });
    }
    if !ep.style.is_engine() {
        for b in ep.beats.iter().filter(|b| !b.vo.trim().is_empty()) {
            let f = beat_file(dir, &b.id);
            if let Ok(d) = kit::duration(&f) {
                let w = b.end - b.start;
                checks.push(Check { name: format!("voice {}", b.id), ok: d <= w + 0.05, detail: format!("{d:.2} s in a {w:.2} s beat") });
            }
        }
    }
    let sheet = dir.join("qa/contact.jpg");
    let _ = kit::run(dir, dir, &ff, &args(&["-v", "error", "-y", "-i", &out.to_string_lossy(), "-vf", &format!("fps=6/{dur:.3},scale=270:480,tile=6x1"), "-frames:v", "1", "-update", "1", "qa/contact.jpg"]), &[]);
    let report = QaReport {
        ok: checks.iter().all(|c| c.ok),
        output: out.to_string_lossy().into(),
        duration: dur,
        loudness_lufs: lufs,
        true_peak_db: peak,
        contact_sheet: sheet.to_string_lossy().into(),
        checks,
    };
    std::fs::write(dir.join("qa/report.json"), serde_json::to_string_pretty(&report)?)?;
    log(dir, &format!("QA {}: {}", if report.ok { "PASS" } else { "FAIL" }, report.checks.iter().filter(|c| !c.ok).map(|c| format!("{} {}", c.name, c.detail)).collect::<Vec<_>>().join("; ")));
    Ok(report)
}

/// Stills at the given seconds of the finished short (or of the film when there is none yet), for review.
pub fn stills(id: &str, at: &[f32]) -> Result<Vec<String>, StudioError> {
    let dir = episode_dir(id)?;
    let out = output_path(id)?;
    let src = if out.exists() { out } else { dir.join("render/film.mp4") };
    if !src.exists() {
        return Err(StudioError::Validation("no video to take stills from yet".into()));
    }
    std::fs::create_dir_all(dir.join("qa/stills"))?;
    let mut v = vec![];
    for t in at {
        let f = dir.join(format!("qa/stills/t{:05.1}.jpg", t));
        kit::run(&dir, &dir, &ffmpeg(), &args(&["-v", "error", "-y", "-ss", &format!("{t:.2}"), "-i", &src.to_string_lossy(), "-frames:v", "1", "-q:v", "3", &f.to_string_lossy()]), &[])?;
        v.push(f.to_string_lossy().to_string());
    }
    Ok(v)
}
