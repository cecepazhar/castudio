//! Audio Studio: audio books from e-book chapters, sound effects and music. Every result is a library item
//! (`<data>/audio/<kind>/<id>/item.json` + files) with both MP3 and WAV, and can be sent to CAForge.
//!
//! * Audio Book (`audio.book`, lane render): chapters → narration text → `calakon_suara` (the CALakon voice engine:
//!   edge, kokoro, clone, elevenlabs, with a per-line cache so unchanged lines are not spoken twice) → per-chapter
//!   WAV/MP3 at audiobook loudness (about -20 LUFS, peaks under -3 dBTP, room tone at both ends) → one whole book
//!   with chapter markers. Chapters still holding `[ISI: ...]` are refused unless asked.
//! * Sound FX (`audio.sfx`): ElevenLabs sound generation (key from the Shorts settings; credits shown first), or
//!   offline procedural recipes (click, pop, whoosh, ding, chime, ...) made with ffmpeg.
//! * Music (`audio.music`): ElevenLabs music, or a seamless loop of any length built from a track (e.g. a CAForge
//!   music asset). ElevenLabs music has its own licence terms: the item records the source and the Asset Library's
//!   licence note.
use crate::api::{finish_or_wait, wants_wait, Tool};
use crate::error::StudioError;
use crate::queue::{self, JobCtx, NewJob};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const KINDS: [&str; 3] = ["audiobook", "sfx", "music"];
/// audiobook loudness: integrated LUFS and true peak (ACX-style: -18..-23 dB RMS, peaks at most -3 dB)
const BOOK_LUFS: f32 = -20.0;
const BOOK_TP: f32 = -3.0;
/// SFX / music delivered for videos: the same -14 LUFS the Shorts mix uses
const MEDIA_LUFS: f32 = -14.0;

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn ffmpeg() -> String {
    crate::convert::ffmpeg()
}

fn cmd(program: &str) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

fn run_ff(args: &[String]) -> Result<(), StudioError> {
    let o = cmd(&ffmpeg()).args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).output().map_err(|e| StudioError::Media(format!("cannot run ffmpeg: {e}")))?;
    if !o.status.success() {
        let e = String::from_utf8_lossy(&o.stderr);
        return Err(StudioError::Media(format!("ffmpeg: {}", e.lines().rev().take(3).collect::<Vec<_>>().join(" | "))));
    }
    Ok(())
}

fn s(x: impl ToString) -> String {
    x.to_string()
}

fn duration_of(p: &Path) -> f64 {
    crate::convert::probe_with(&ffmpeg(), p).map(|i| i.duration as f64).unwrap_or(0.0)
}

// ───────────────────────────── library ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Item {
    pub id: String,
    /// audiobook | sfx | music
    pub kind: String,
    pub title: String,
    /// ai:elevenlabs, ai:elevenlabs-music, castudio:procedural, calakon:edge, calakon:clone, forge:<id>, file
    pub source: String,
    pub prompt: String,
    pub duration: f64,
    pub mp3: String,
    pub wav: String,
    pub project_id: Option<String>,
    /// audio book: one entry per chapter {title, doc_id, mp3, wav, start, duration}
    pub chapters: Vec<Value>,
    pub licence: String,
    pub created_at: i64,
    /// CAForge id once sent there
    pub forge_id: String,
}

pub fn root() -> PathBuf {
    let d = crate::paths::data_dir().join("audio");
    std::fs::create_dir_all(&d).ok();
    d
}

fn item_dir(kind: &str, id: &str) -> Result<PathBuf, StudioError> {
    if !KINDS.contains(&kind) || id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(StudioError::Validation(format!("invalid audio item {kind}/{id}")));
    }
    Ok(root().join(kind).join(id))
}

fn new_item(kind: &str, title: &str) -> Result<(Item, PathBuf), StudioError> {
    let id = uuid::Uuid::now_v7().simple().to_string()[..16].to_string();
    let dir = item_dir(kind, &id)?;
    std::fs::create_dir_all(&dir)?;
    Ok((Item { id, kind: kind.into(), title: title.trim().to_string(), created_at: now(), ..Default::default() }, dir))
}

fn save_item(it: &Item) -> Result<(), StudioError> {
    let dir = item_dir(&it.kind, &it.id)?;
    std::fs::write(dir.join("item.json"), serde_json::to_string_pretty(it)?)?;
    Ok(())
}

pub fn get(id: &str) -> Result<Item, StudioError> {
    for k in KINDS {
        let p = root().join(k).join(id).join("item.json");
        if p.is_file() {
            return Ok(serde_json::from_str(&std::fs::read_to_string(p)?)?);
        }
    }
    Err(StudioError::NotFound(format!("audio item {id}")))
}

pub fn list(kind: Option<&str>) -> Result<Vec<Item>, StudioError> {
    let mut v = vec![];
    for k in KINDS.iter().filter(|k| kind.is_none_or(|x| x == **k)) {
        for e in std::fs::read_dir(root().join(k)).into_iter().flatten().flatten() {
            if let Ok(t) = std::fs::read_to_string(e.path().join("item.json"))
                && let Ok(it) = serde_json::from_str::<Item>(&t)
            {
                v.push(it);
            }
        }
    }
    v.sort_by_key(|i| std::cmp::Reverse(i.created_at));
    Ok(v)
}

pub fn library_stats() -> Value {
    let all = list(None).unwrap_or_default();
    let count = |k: &str| all.iter().filter(|i| i.kind == k).count();
    let minutes: f64 = all.iter().map(|i| i.duration).sum::<f64>() / 60.0;
    json!({ "items": all.len(), "audiobook": count("audiobook"), "sfx": count("sfx"), "music": count("music"), "minutes": (minutes * 10.0).round() / 10.0 })
}

/// Normalise `src` to `lufs` (two passes are overkill here: loudnorm single pass is close enough for delivery) and
/// write both `<stem>.wav` (PCM 16-bit) and `<stem>.mp3` (CBR) into `dir`.
fn deliver(src: &Path, dir: &Path, stem: &str, lufs: f32, tp: f32, mono: bool, pad: Option<(f32, f32)>) -> Result<(PathBuf, PathBuf), StudioError> {
    let wav = dir.join(format!("{stem}.wav"));
    let mp3 = dir.join(format!("{stem}.mp3"));
    let mut af = format!("loudnorm=I={lufs}:TP={tp}:LRA=11");
    if let Some((head, tail)) = pad {
        af = format!("adelay={}:all=1,{af},apad=pad_dur={tail}", (head * 1000.0) as u32);
    }
    let ch = if mono { "1" } else { "2" };
    run_ff(&[s("-i"), s(src.to_string_lossy()), s("-af"), af, s("-ar"), s("44100"), s("-ac"), s(ch), s("-c:a"), s("pcm_s16le"), s(wav.to_string_lossy())])?;
    run_ff(&[s("-i"), s(wav.to_string_lossy()), s("-c:a"), s("libmp3lame"), s("-b:a"), s(if mono { "192k" } else { "256k" }), s("-ar"), s("44100"), s(mp3.to_string_lossy())])?;
    Ok((wav, mp3))
}

// ───────────────────────────── audio book ─────────────────────────────

/// Markdown → what a narrator reads: headings become sentences, list items sentences, markup and links removed,
/// code blocks and images skipped. Returns (text, pause after in seconds) per paragraph.
pub fn narration(md: &str) -> Vec<(String, f32)> {
    let mut out: Vec<(String, f32)> = vec![];
    let mut para: Vec<String> = vec![];
    let mut fenced = false;
    let clean = |t: &str| -> String {
        let mut t = t.replace("**", "").replace("__", "").replace('`', "");
        // [text](url) -> text
        while let (Some(a), Some(m)) = (t.find('['), t.find("](")) {
            if m < a {
                break;
            }
            let Some(e) = t[m..].find(')').map(|e| m + e) else { break };
            t = format!("{}{}{}", &t[..a], &t[a + 1..m], &t[e + 1..]);
        }
        t = t.replace(['*', '_', '#'], "");
        let t = t.trim();
        if t.is_empty() {
            return String::new();
        }
        if t.ends_with(['.', '!', '?', ':', ';', '"', '”']) { t.to_string() } else { format!("{t}.") }
    };
    let flush = |para: &mut Vec<String>, out: &mut Vec<(String, f32)>| {
        let t = para.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
        let c = clean(&t);
        if !c.is_empty() {
            out.push((c, 0.5));
        }
        para.clear();
    };
    for raw in md.lines() {
        let l = raw.trim();
        if l.starts_with("```") {
            fenced = !fenced;
            flush(&mut para, &mut out);
            continue;
        }
        if fenced || l.starts_with("![") || l == "---" || l == "***" {
            continue;
        }
        if l.is_empty() {
            flush(&mut para, &mut out);
            continue;
        }
        if l.starts_with('#') {
            flush(&mut para, &mut out);
            let c = clean(l.trim_start_matches('#'));
            if !c.is_empty() {
                out.push((c, 0.9));
            }
            continue;
        }
        let item = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).or_else(|| l.split_once(". ").filter(|(n, _)| n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty()).map(|(_, r)| r));
        if let Some(it) = item {
            flush(&mut para, &mut out);
            let c = clean(it);
            if !c.is_empty() {
                out.push((c, 0.35));
            }
            continue;
        }
        let l = l.trim_start_matches('>').trim();
        let l = ["TIP:", "WARNING:", "DANGER:", "NOTE:", "INFO:"].iter().fold(l.to_string(), |acc, p| acc.strip_prefix(p).map(|r| r.trim().to_string()).unwrap_or(acc));
        para.push(l);
    }
    flush(&mut para, &mut out);
    out
}

/// Split long paragraphs at sentence ends so each line stays short for the voice engine (≤ `max` characters).
pub fn lines_for(paras: &[(String, f32)], max: usize) -> Vec<(String, f32)> {
    let mut out = vec![];
    for (p, pause) in paras {
        if p.chars().count() <= max {
            out.push((p.clone(), *pause));
            continue;
        }
        let mut cur = String::new();
        let mut sentences = vec![];
        let chars: Vec<char> = p.chars().collect();
        let mut start = 0;
        for i in 0..chars.len() {
            if matches!(chars[i], '.' | '!' | '?') && (i + 1 == chars.len() || chars[i + 1] == ' ') {
                sentences.push(chars[start..=i].iter().collect::<String>().trim().to_string());
                start = i + 1;
            }
        }
        if start < chars.len() {
            sentences.push(chars[start..].iter().collect::<String>().trim().to_string());
        }
        for snt in sentences.into_iter().filter(|x| !x.is_empty()) {
            if !cur.is_empty() && cur.chars().count() + snt.chars().count() + 1 > max {
                out.push((std::mem::take(&mut cur), 0.25));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(&snt);
        }
        if !cur.is_empty() {
            out.push((cur, *pause));
        }
    }
    out
}

/// The CALakon voice engine package (`calakon-suara/calakon_suara`).
fn suara_dir() -> Option<PathBuf> {
    crate::shorts::calakon::skill_roots().into_iter().map(|r| r.join("calakon-suara")).find(|d| d.join("calakon_suara").join("__main__.py").is_file())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BookVoice {
    /// edge | kokoro | clone | elevenlabs
    pub provider: String,
    pub voice: String,
    /// edge: rate like "+0%"; others: speed 0.8..1.2
    pub speed: f32,
    pub model: String,
}

impl Default for BookVoice {
    fn default() -> Self {
        BookVoice { provider: "edge".into(), voice: "id-ID-ArdiNeural".into(), speed: 1.0, model: String::new() }
    }
}

/// Speak one chapter with calakon_suara into `out_dir/full.wav`. Returns the engine's JSON result.
fn speak_chapter(lines: &[(String, f32)], lang: &str, v: &BookVoice, out_dir: &Path, ctx: &JobCtx) -> Result<Value, StudioError> {
    let suara = suara_dir().ok_or_else(|| StudioError::Media("the CALakon voice engine (calakon-suara) is not installed: install CALakon".into()))?;
    let py = crate::shorts::calakon::kit_python().or_else(crate::shorts::kit::python).ok_or_else(|| StudioError::Media("no CALakon kit python found".into()))?;
    std::fs::create_dir_all(out_dir)?;
    let mut opts = json!({ "voice": v.voice });
    match v.provider.as_str() {
        "edge" => opts["rate"] = json!(format!("{:+}%", ((v.speed - 1.0) * 100.0).round() as i32)),
        _ => opts["speed"] = json!(v.speed),
    }
    if !v.model.is_empty() {
        opts["model"] = json!(v.model);
    }
    let req_lines: Vec<Value> = lines.iter().enumerate().map(|(i, (t, p))| json!({ "n": i + 1, "text": t, "pause": p })).collect();
    let words: Vec<Value> = lines.iter().enumerate().flat_map(|(i, (t, _))| t.split_whitespace().map(move |w| json!({ "w": w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase(), "line": i + 1 })).collect::<Vec<_>>()).filter(|w| w["w"] != "").collect();
    let req = json!({
        "provider": v.provider, "lang": lang, "opts": opts, "lines": req_lines, "words": words,
        "out": out_dir, "ffmpeg": ffmpeg(), "kit": crate::shorts::calakon::kit_dir(), "cache": root().join(".voice-cache"),
    });
    let req_path = out_dir.join("request.json");
    std::fs::write(&req_path, serde_json::to_string(&req)?)?;
    let mut c = cmd(&py.to_string_lossy());
    c.arg("-m").arg("calakon_suara").arg(&req_path).current_dir(&suara).env("PYTHONPATH", &suara).env("PYTHONIOENCODING", "utf-8").stdout(Stdio::piped()).stderr(Stdio::piped());
    if v.provider == "elevenlabs"
        && let Ok(k) = crate::shorts::elevenlabs_key()
    {
        c.env("ELEVENLABS_API_KEY", k); // through the environment only, never argv or logs
    }
    let child = c.spawn().map_err(|e| StudioError::Media(format!("cannot start the voice engine: {e}")))?;
    let child = std::sync::Arc::new(parking_lot::Mutex::new(Some(child)));
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watcher = {
        let (child, done, flag) = (child.clone(), done.clone(), ctx.cancel_flag());
        std::thread::spawn(move || {
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                if flag.load(std::sync::atomic::Ordering::SeqCst) {
                    if let Some(c) = child.lock().as_mut() {
                        let _ = c.kill();
                    }
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
        })
    };
    let out = child.lock().take().expect("child").wait_with_output();
    done.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = watcher.join();
    let out = out?;
    if ctx.is_cancelled() {
        return Err(StudioError::Media("cancelled".into()));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let last = stdout.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or("");
    let res: Value = serde_json::from_str(last).unwrap_or_else(|_| json!({ "ok": false, "error": String::from_utf8_lossy(&out.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | ") }));
    if res["ok"] != true || !out_dir.join("full.wav").is_file() {
        return Err(StudioError::Media(format!("voice engine: {}", res["error"].as_str().unwrap_or("failed"))));
    }
    Ok(res)
}

fn book_job(ctx: &JobCtx, a: &Value) -> Result<Value, StudioError> {
    let pid = a.get("project_id").and_then(|v| v.as_str()).ok_or_else(|| StudioError::Validation("missing project_id".into()))?;
    let voice: BookVoice = serde_json::from_value(a.get("voice").cloned().unwrap_or(json!({}))).unwrap_or_default();
    let allow_ph = a.get("allow_placeholders").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut chapters = crate::ebook::chapters(pid)?;
    if let Some(ids) = a.get("doc_ids").and_then(|v| v.as_array()).filter(|l| !l.is_empty()) {
        let want: Vec<&str> = ids.iter().filter_map(|v| v.as_str()).collect();
        chapters.retain(|d| want.contains(&d.id.as_str()));
    }
    if chapters.is_empty() {
        return Err(StudioError::Validation("no chapters to narrate".into()));
    }
    let meta = crate::ebook::get_meta(pid).ok();
    let project = crate::project::get_project(pid)?;
    let book_title = meta.as_ref().map(|m| m.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or(project.title.clone());
    let lang = meta.as_ref().map(|m| m.lang.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| "id".into());
    let mut texts = vec![];
    let mut unfinished = vec![];
    for d in &chapters {
        let md = crate::document::blocks_to_markdown(&crate::document::get_blocks(&d.id)?);
        if md.contains("[ISI:") {
            unfinished.push(d.title.clone());
        }
        let mut paras = vec![(format!("{}.", d.title.trim().trim_end_matches('.')), 1.0)];
        paras.extend(narration(&md));
        texts.push(lines_for(&paras, 280));
    }
    if !unfinished.is_empty() && !allow_ph {
        return Err(StudioError::Validation(format!("these chapters still have [ISI: ...] to fill before narrating: {}", unfinished.join("; "))));
    }
    let title = a.get("title").and_then(|v| v.as_str()).filter(|t| !t.trim().is_empty()).map(String::from).unwrap_or_else(|| format!("{book_title} (audio book)"));
    let (mut it, dir) = new_item("audiobook", &title)?;
    it.project_id = Some(pid.into());
    it.source = format!("calakon:{}", voice.provider);
    it.licence = match voice.provider.as_str() {
        "elevenlabs" => "Suara ElevenLabs (paket berbayar: output milik pengguna, boleh komersial).".into(),
        "clone" => "Klon suara Audio8 (Apache-2.0) dari rekaman acuan pemilik: hanya suara pemilik atau dengan izin pemilik suara.".into(),
        "edge" => "Microsoft Edge TTS (layanan online gratis): cek syarat layanan sebelum dijual sebagai produk.".into(),
        _ => "Kokoro (offline, Apache-2.0).".into(),
    };
    save_item(&it)?;
    let n = chapters.len();
    let mut t = 0.0;
    let mut wavs = vec![];
    for (i, (d, lines)) in chapters.iter().zip(&texts).enumerate() {
        if ctx.is_cancelled() {
            return Err(StudioError::Media("cancelled".into()));
        }
        ctx.progress(i as f64 / n as f64 * 0.9, &format!("bab {}/{n}: {}", i + 1, d.title));
        let raw = dir.join(format!("raw/{:02}", i + 1));
        speak_chapter(lines, &lang, &voice, &raw, ctx)?;
        let stem = format!("{:02}-{}", i + 1, crate::export::sanitize_filename(&d.title).chars().take(40).collect::<String>());
        let (wav, mp3) = deliver(&raw.join("full.wav"), &dir, &stem, BOOK_LUFS, BOOK_TP, true, Some((0.6, 1.5)))?;
        let dur = duration_of(&wav);
        it.chapters.push(json!({ "title": d.title, "doc_id": d.id, "wav": wav, "mp3": mp3, "start": t, "duration": dur }));
        t += dur;
        wavs.push(wav);
        save_item(&it)?;
    }
    ctx.progress(0.93, "menggabungkan buku");
    // the whole book with chapter markers (ID3 CHAP frames in the MP3)
    let list = dir.join("concat.txt");
    std::fs::write(&list, wavs.iter().map(|w| format!("file '{}'\n", w.to_string_lossy().replace('\\', "/").replace('\'', "'\\''"))).collect::<String>())?;
    let meta_txt = {
        let mut m = format!(";FFMETADATA1\ntitle={}\nartist={}\n", title.replace(['=', ';', '#', '\n'], " "), meta.as_ref().map(|m| m.author.clone()).unwrap_or_default().replace(['=', ';', '#', '\n'], " "));
        for c in &it.chapters {
            let st = (c["start"].as_f64().unwrap_or(0.0) * 1000.0) as i64;
            let en = st + (c["duration"].as_f64().unwrap_or(0.0) * 1000.0) as i64;
            m.push_str(&format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={st}\nEND={en}\ntitle={}\n", c["title"].as_str().unwrap_or("").replace(['=', ';', '#', '\n'], " ")));
        }
        m
    };
    let meta_path = dir.join("chapters.txt");
    std::fs::write(&meta_path, meta_txt)?;
    let book_wav = dir.join("book.wav");
    let book_mp3 = dir.join("book.mp3");
    run_ff(&[s("-f"), s("concat"), s("-safe"), s("0"), s("-i"), s(list.to_string_lossy()), s("-c:a"), s("pcm_s16le"), s(book_wav.to_string_lossy())])?;
    run_ff(&[s("-i"), s(book_wav.to_string_lossy()), s("-i"), s(meta_path.to_string_lossy()), s("-map_metadata"), s("1"), s("-map_chapters"), s("1"), s("-c:a"), s("libmp3lame"), s("-b:a"), s("192k"), s("-id3v2_version"), s("3"), s(book_mp3.to_string_lossy())])?;
    it.wav = book_wav.to_string_lossy().into();
    it.mp3 = book_mp3.to_string_lossy().into();
    it.duration = duration_of(&book_wav);
    save_item(&it)?;
    let _ = std::fs::remove_dir_all(dir.join("raw"));
    Ok(serde_json::to_value(&it)?)
}

// ───────────────────────────── sound effects ─────────────────────────────

/// Offline recipes: (key, label, default seconds, ffmpeg lavfi graph with {d} for the length).
pub const RECIPES: &[(&str, &str, f32, &str)] = &[
    ("click", "Klik UI", 0.08, "sine=f=2200:d={d},afade=t=out:st=0:d={d}"),
    ("pop", "Pop", 0.15, "sine=f=520:d={d},vibrato=f=40:d=0.6,afade=t=out:st=0:d={d}"),
    ("ding", "Ding", 1.2, "sine=f=1318:d={d},afade=t=out:st=0.02:d={d}"),
    ("chime", "Chime sukses", 1.4, "sine=f=1046:d={d}[a];sine=f=1568:d={d}[b];[a][b]amix=inputs=2,afade=t=out:st=0.05:d={d}"),
    ("error", "Buzz gagal", 0.45, "sine=f=140:d={d}[a];sine=f=147:d={d}[b];[a][b]amix=inputs=2,tremolo=f=18:d=0.9,afade=t=out:st=0.3:d=0.15"),
    ("whoosh", "Whoosh", 0.9, "anoisesrc=d={d}:c=pink:a=0.8,bandpass=f=900:width_type=o:w=1.5,afade=t=in:d=0.35,afade=t=out:st=0.35:d=0.55"),
    ("swoosh", "Swoosh transisi", 0.6, "anoisesrc=d={d}:c=white:a=0.6,highpass=f=1500,afade=t=in:d=0.2,afade=t=out:st=0.2:d=0.4"),
    ("riser", "Riser", 2.5, "anoisesrc=d={d}:c=pink:a=0.5,highpass=f=300,afade=t=in:d={d}"),
    ("notify", "Notifikasi", 0.7, "sine=f=880:d=0.18,apad=pad_dur=0.05[a];sine=f=1318:d=0.3[b];[a][b]concat=n=2:v=0:a=1,afade=t=out:st=0.3:d=0.23,apad=whole_dur={d}"),
    ("typing", "Ketik keyboard", 2.0, "anoisesrc=d={d}:c=white:a=0.4,highpass=f=2000,tremolo=f=11:d=1,afade=t=out:st=1.7:d=0.3"),
];

fn eleven_post(url: &str, body: &Value, out: &Path) -> Result<(), StudioError> {
    let key = crate::shorts::elevenlabs_key()?;
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(300))).http_status_as_error(false).build().into();
    let mut res = agent.post(url).header("xi-api-key", &key).header("Accept", "audio/mpeg").send_json(body).map_err(|e| StudioError::Media(format!("ElevenLabs: {e}")))?;
    let status = res.status().as_u16();
    let bytes = res.body_mut().with_config().limit(100 * 1024 * 1024).read_to_vec().map_err(|e| StudioError::Media(format!("ElevenLabs read: {e}")))?;
    if status != 200 {
        return Err(StudioError::Media(format!("ElevenLabs HTTP {status}: {}", String::from_utf8_lossy(&bytes).chars().take(300).collect::<String>())));
    }
    std::fs::write(out, bytes)?;
    Ok(())
}

fn sfx_job(ctx: &JobCtx, a: &Value) -> Result<Value, StudioError> {
    let engine = a.get("engine").and_then(|v| v.as_str()).unwrap_or("procedural");
    let title = a.get("title").and_then(|v| v.as_str()).unwrap_or("");
    ctx.progress(0.1, engine);
    let (mut it, dir) = match engine {
        "elevenlabs" => {
            let prompt = a.get("prompt").and_then(|v| v.as_str()).filter(|p| !p.trim().is_empty()).ok_or_else(|| StudioError::Validation("describe the sound in `prompt`".into()))?;
            let (mut it, dir) = new_item("sfx", if title.is_empty() { prompt } else { title })?;
            let mut body = json!({ "text": prompt, "prompt_influence": a.get("prompt_influence").and_then(|v| v.as_f64()).unwrap_or(0.4), "model_id": a.get("model").and_then(|v| v.as_str()).unwrap_or("eleven_text_to_sound_v2") });
            if let Some(d) = a.get("duration").and_then(|v| v.as_f64()) {
                body["duration_seconds"] = json!(d.clamp(0.5, 30.0));
            }
            if a.get("loop").and_then(|v| v.as_bool()).unwrap_or(false) {
                body["loop"] = json!(true);
            }
            let raw = dir.join("raw.mp3");
            eleven_post("https://api.elevenlabs.io/v1/sound-generation?output_format=mp3_44100_192", &body, &raw)?;
            it.source = "ai:elevenlabs".into();
            it.prompt = prompt.into();
            it.licence = crate::assets::licence_note("ai:elevenlabs").into();
            (it, dir)
        }
        "procedural" => {
            let key = a.get("recipe").and_then(|v| v.as_str()).unwrap_or("ding");
            let (k, label, def, graph) = RECIPES.iter().find(|r| r.0 == key).ok_or_else(|| StudioError::Validation(format!("unknown recipe '{key}' ({})", RECIPES.iter().map(|r| r.0).collect::<Vec<_>>().join(", "))))?;
            let d = a.get("duration").and_then(|v| v.as_f64()).map(|d| d as f32).unwrap_or(*def).clamp(0.05, 30.0);
            let (mut it, dir) = new_item("sfx", if title.is_empty() { label } else { title })?;
            let raw = dir.join("raw.wav");
            run_ff(&[s("-f"), s("lavfi"), s("-i"), graph.replace("{d}", &format!("{d:.3}")), s("-t"), format!("{d:.3}"), s("-ar"), s("44100"), s(raw.to_string_lossy())])?;
            it.source = "castudio:procedural".into();
            it.prompt = format!("recipe {k}, {d:.2} s");
            it.licence = crate::assets::licence_note("castudio:procedural").replace("Dibuat kode saat aplikasi berjalan; tidak ada file.", "Dibuat CAStudio dari resep ffmpeg: milik pemilik, bebas dipakai.");
            (it, dir)
        }
        e => return Err(StudioError::Validation(format!("engine '{e}' (elevenlabs, procedural)"))),
    };
    let raw = ["raw.mp3", "raw.wav"].iter().map(|f| dir.join(f)).find(|p| p.is_file()).expect("raw");
    let (wav, mp3) = deliver(&raw, &dir, "sfx", MEDIA_LUFS, -1.0, false, None)?;
    let _ = std::fs::remove_file(&raw);
    it.wav = wav.to_string_lossy().into();
    it.mp3 = mp3.to_string_lossy().into();
    it.duration = duration_of(&wav);
    save_item(&it)?;
    Ok(serde_json::to_value(&it)?)
}

// ───────────────────────────── music ─────────────────────────────

/// A seamless loop of `seconds` built from `src`: copies crossfaded into each other, then a fade at the end.
fn build_loop(src: &Path, seconds: f64, out: &Path) -> Result<(), StudioError> {
    let len = duration_of(src);
    if len < 2.0 {
        return Err(StudioError::Validation("the track is too short to loop (under 2 s)".into()));
    }
    let xf = (len * 0.1).clamp(0.5, 4.0);
    let copies = (((seconds - len) / (len - xf)).ceil().max(0.0) as usize + 1).min(60);
    let mut args = vec![];
    for _ in 0..copies {
        args.extend([s("-i"), s(src.to_string_lossy())]);
    }
    let graph = if copies == 1 {
        format!("[0:a]atrim=0:{seconds:.3},afade=t=out:st={:.3}:d=2[o]", (seconds - 2.0).max(0.0))
    } else {
        let mut g = String::new();
        let mut prev = "0:a".to_string();
        for i in 1..copies {
            let o = format!("x{i}");
            g.push_str(&format!("[{prev}][{i}:a]acrossfade=d={xf:.3}:c1=tri:c2=tri[{o}];"));
            prev = o;
        }
        g.push_str(&format!("[{prev}]atrim=0:{seconds:.3},afade=t=out:st={:.3}:d=2[o]", (seconds - 2.0).max(0.0)));
        g
    };
    args.extend([s("-filter_complex"), graph, s("-map"), s("[o]"), s("-ar"), s("44100"), s(out.to_string_lossy())]);
    run_ff(&args)
}

fn music_job(ctx: &JobCtx, a: &Value) -> Result<Value, StudioError> {
    let engine = a.get("engine").and_then(|v| v.as_str()).unwrap_or("loop");
    let title = a.get("title").and_then(|v| v.as_str()).unwrap_or("");
    let seconds = a.get("seconds").and_then(|v| v.as_f64()).unwrap_or(30.0).clamp(5.0, 900.0);
    ctx.progress(0.1, engine);
    let (mut it, dir, raw) = match engine {
        "elevenlabs" => {
            let prompt = a.get("prompt").and_then(|v| v.as_str()).filter(|p| !p.trim().is_empty()).ok_or_else(|| StudioError::Validation("describe the music in `prompt`".into()))?;
            let (mut it, dir) = new_item("music", if title.is_empty() { prompt } else { title })?;
            let raw = dir.join("raw.mp3");
            let ms = (seconds.clamp(10.0, 300.0) * 1000.0) as u64;
            eleven_post("https://api.elevenlabs.io/v1/music?output_format=mp3_44100_192", &json!({ "prompt": prompt, "music_length_ms": ms, "model_id": "music_v1" }), &raw)?;
            it.source = "ai:elevenlabs-music".into();
            it.prompt = prompt.into();
            it.licence = crate::assets::licence_note("ai:elevenlabs-music").into();
            (it, dir, raw)
        }
        "loop" => {
            let (src, source, licence) = match (a.get("asset").and_then(|v| v.as_str()).filter(|v| !v.is_empty()), a.get("path").and_then(|v| v.as_str()).filter(|v| !v.is_empty())) {
                (Some(asset), _) => {
                    let u = crate::assets::use_asset(asset, None, "audio", "", None)?;
                    (PathBuf::from(&u.path), u.asset_ref.clone(), u.licence.clone())
                }
                (None, Some(p)) => (PathBuf::from(p), "file".to_string(), "File milik pengguna: pastikan haknya sebelum dipublikasikan.".to_string()),
                _ => return Err(StudioError::Validation("give `asset` (a CAForge music id) or `path` to loop".into())),
            };
            if !src.is_file() {
                return Err(StudioError::NotFound(src.to_string_lossy().into()));
            }
            let name = if title.is_empty() { format!("Loop {seconds:.0} dtk") } else { title.to_string() };
            let (mut it, dir) = new_item("music", &name)?;
            let raw = dir.join("raw.wav");
            build_loop(&src, seconds, &raw)?;
            it.source = source;
            it.prompt = format!("loop {seconds:.0} s of {}", src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
            it.licence = licence;
            (it, dir, raw)
        }
        e => return Err(StudioError::Validation(format!("engine '{e}' (elevenlabs, loop)"))),
    };
    let (wav, mp3) = deliver(&raw, &dir, "music", MEDIA_LUFS, -1.0, false, None)?;
    let _ = std::fs::remove_file(&raw);
    it.wav = wav.to_string_lossy().into();
    it.mp3 = mp3.to_string_lossy().into();
    it.duration = duration_of(&wav);
    save_item(&it)?;
    Ok(serde_json::to_value(&it)?)
}

/// Called by the queue for `audio.*`.
pub fn run_job(ctx: &JobCtx, kind: &str, a: &Value) -> Result<Value, StudioError> {
    match kind {
        "book" => book_job(ctx, a),
        "sfx" => sfx_job(ctx, a),
        "music" => music_job(ctx, a),
        k => Err(StudioError::NotFound(format!("audio job {k}"))),
    }
}

/// Send a library item to CAForge's inbox (id must follow CAForge's conventions: sfx_, amb_, mus_, sting_).
pub fn to_forge(id: &str, forge_id: &str, a: &Value) -> Result<Value, StudioError> {
    let mut it = get(id)?;
    let media_kind = match it.kind.as_str() {
        "music" => "music",
        "sfx" => "sfx",
        _ => return Err(StudioError::Validation("audio books are not catalog assets".into())),
    };
    let r = crate::assets::export_to_forge(&crate::assets::Export {
        path: it.wav.clone(),
        id: forge_id.into(),
        media: "audio".into(),
        kind: a.get("kind").and_then(|v| v.as_str()).unwrap_or(media_kind).into(),
        name_en: a.get("name_en").and_then(|v| v.as_str()).unwrap_or(&it.title).into(),
        name_id: a.get("name_id").and_then(|v| v.as_str()).unwrap_or(&it.title).into(),
        group: a.get("group").and_then(|v| v.as_str()).unwrap_or("castudio").into(),
        source: it.source.clone(),
        prompt: it.prompt.clone(),
        notes: format!("Audio Studio item {}", it.id),
        used_by: a.get("used_by").and_then(|v| v.as_str()).unwrap_or("").into(),
        duration_s: Some(it.duration),
        looped: it.kind == "music",
    })?;
    it.forge_id = forge_id.into();
    save_item(&it)?;
    Ok(r)
}

// ───────────────────────────── tools ─────────────────────────────

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

fn t(name: &str, d: &str, schema: Value) -> Tool {
    Tool { name: name.into(), description: d.into(), schema, studio: "audio" }
}

pub fn tools() -> Vec<Tool> {
    vec![
        t("audio_book", "Narrate e-book chapters as an audio book (queue job, lane render): one WAV + MP3 per chapter at audiobook loudness (about -20 LUFS, peaks under -3 dBTP, room tone) and the whole book (book.wav, book.mp3 with chapter markers). Voice through the CALakon engine: provider edge (default, id-ID-ArdiNeural), kokoro (English, offline), clone (the owner's own voice, offline) or elevenlabs. Unchanged lines are reused. Chapters still holding [ISI: ...] are refused unless allow_placeholders.", obj(json!({
            "project_id": { "type": "string" }, "doc_ids": { "type": "array", "items": { "type": "string" }, "description": "chapters to narrate (default all, in book order)" },
            "voice": { "type": "object", "description": "{provider, voice, speed, model}" }, "title": { "type": "string" }, "allow_placeholders": { "type": "boolean" }, "wait": crate::api::wait_prop()
        }), &["project_id"])),
        t("audio_sfx", "Make a sound effect (queue job): engine elevenlabs (prompt, duration 0.5-30 s, loop; about 200 credits each, key from the Shorts settings) or procedural (offline recipes, free: click, pop, ding, chime, error, whoosh, swoosh, riser, notify, typing). Saved as MP3 + WAV at -14 LUFS.", obj(json!({
            "engine": { "type": "string", "enum": ["elevenlabs", "procedural"] }, "prompt": { "type": "string" }, "recipe": { "type": "string" }, "duration": { "type": "number" },
            "loop": { "type": "boolean" }, "prompt_influence": { "type": "number" }, "title": { "type": "string" }, "wait": crate::api::wait_prop()
        }), &["engine"])),
        t("audio_music", "Make music (queue job): engine elevenlabs (prompt, 10-300 s; ElevenLabs music terms apply: individual use, streaming distribution allowed on Creator, no music library/resale) or loop (a seamless loop of `seconds` from a CAForge music `asset` or a file `path`). Saved as MP3 + WAV at -14 LUFS.", obj(json!({
            "engine": { "type": "string", "enum": ["elevenlabs", "loop"] }, "prompt": { "type": "string" }, "seconds": { "type": "number" }, "asset": { "type": "string" }, "path": { "type": "string" }, "title": { "type": "string" }, "wait": crate::api::wait_prop()
        }), &["engine"])),
        t("audio_recipes", "The offline sound effect recipes (key, label, default seconds).", obj(json!({}), &[])),
        t("audio_list", "Audio Studio library: audio books, sound effects and music (newest first), with MP3/WAV paths, source and licence note.", obj(json!({ "kind": { "type": "string", "enum": ["audiobook", "sfx", "music"] } }), &[])),
        t("audio_get", "One library item.", obj(json!({ "id": { "type": "string" } }), &["id"])),
        t("audio_to_forge", "Send a sound effect or music item to CAForge's inbox so other projects can reuse it. forge_id: English snake_case starting with sfx_, amb_, mus_ or sting_.", obj(json!({ "id": { "type": "string" }, "forge_id": { "type": "string" }, "name_en": { "type": "string" }, "name_id": { "type": "string" }, "kind": { "type": "string" }, "used_by": { "type": "string" } }), &["id", "forge_id"])),
        t("audio_voices", "Voices the CALakon engine offers for a provider and language (edge lists online voices).", obj(json!({ "provider": { "type": "string" }, "lang": { "type": "string", "enum": ["id", "en"] } }), &[])),
    ]
}

fn submit(kind: &str, title: String, args: Value, a: &Value, r: Option<String>) -> Result<Value, StudioError> {
    let mut n = NewJob::new(kind, title, args);
    if let Some(r) = r {
        n = n.with_ref(r);
    }
    if wants_wait(a) {
        return Ok(serde_json::to_value(queue::run_now(n)?)?);
    }
    let j = queue::submit(n)?;
    finish_or_wait(&j.id, a)
}

pub fn call(name: &str, a: &Value) -> Result<Value, StudioError> {
    let st = |k: &str| a.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty()).ok_or_else(|| StudioError::Validation(format!("missing string argument '{k}'")));
    match name {
        "audio_book" => {
            let pid = st("project_id")?;
            let title = crate::project::get_project(pid).map(|p| p.title).unwrap_or_default();
            submit("audio.book", format!("Audio book · {title}"), a.clone(), a, Some(pid.into()))
        }
        "audio_sfx" => submit("audio.sfx", format!("SFX · {}", a.get("prompt").or(a.get("recipe")).and_then(|v| v.as_str()).unwrap_or("")), a.clone(), a, None),
        "audio_music" => submit("audio.music", format!("Music · {}", a.get("prompt").or(a.get("asset")).or(a.get("path")).and_then(|v| v.as_str()).unwrap_or("")), a.clone(), a, None),
        "audio_recipes" => Ok(json!(RECIPES.iter().map(|(k, l, d, _)| json!({ "key": k, "label": l, "seconds": ((*d as f64) * 100.0).round() / 100.0 })).collect::<Vec<_>>())),
        "audio_list" => Ok(serde_json::to_value(list(a.get("kind").and_then(|v| v.as_str()).filter(|v| !v.is_empty()))?)?),
        "audio_get" => Ok(serde_json::to_value(get(st("id")?)?)?),
        "audio_to_forge" => to_forge(st("id")?, st("forge_id")?, a),
        "audio_voices" => {
            let suara = suara_dir().ok_or_else(|| StudioError::Media("calakon-suara is not installed".into()))?;
            let py = crate::shorts::calakon::kit_python().ok_or_else(|| StudioError::Media("no CALakon kit python".into()))?;
            let dir = root().join(".voices");
            std::fs::create_dir_all(&dir)?;
            let req = dir.join("list.json");
            std::fs::write(&req, serde_json::to_string(&json!({ "action": "list", "provider": a.get("provider").and_then(|v| v.as_str()), "lang": a.get("lang").and_then(|v| v.as_str()).unwrap_or("id"), "ffmpeg": ffmpeg(), "kit": crate::shorts::calakon::kit_dir(), "cache": root().join(".voice-cache") }))?)?;
            let o = cmd(&py.to_string_lossy()).arg("-m").arg("calakon_suara").arg(&req).current_dir(&suara).env("PYTHONPATH", &suara).env("PYTHONIOENCODING", "utf-8").output()?;
            let out = String::from_utf8_lossy(&o.stdout);
            Ok(out.lines().rev().find_map(|l| serde_json::from_str::<Value>(l).ok()).unwrap_or(json!({ "ok": false })))
        }
        _ => Err(StudioError::NotFound(format!("tool {name}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narration_reads_like_a_narrator() {
        let n = narration("## Mengapa agent\nAgent **membantu** kita.\nBaris kedua\n\n- poin satu\n- poin [dua](http://x)\n\n```\nkode\n```\n> TIP: catat\n![gbr](a.png)\n");
        let texts: Vec<&str> = n.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(texts, ["Mengapa agent.", "Agent membantu kita. Baris kedua.", "poin satu.", "poin dua.", "catat."]);
        assert_eq!(n[0].1, 0.9);
        assert_eq!(n[2].1, 0.35);
    }

    #[test]
    fn long_paragraphs_split_at_sentences() {
        let p = vec![("Satu dua tiga. Empat lima enam! Tujuh delapan sembilan? Sepuluh.".to_string(), 0.5)];
        let l = lines_for(&p, 30);
        assert!(l.iter().all(|x| x.0.chars().count() <= 30), "{l:?}");
        assert_eq!(l.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(" "), p[0].0);
        assert_eq!(l.last().unwrap().1, 0.5);
    }

    /// Real ffmpeg: every offline recipe renders, a loop reaches its length, items land in the library with MP3 + WAV.
    #[test]
    fn procedural_sfx_and_loops_with_real_ffmpeg() {
        if cmd(&ffmpeg()).arg("-version").output().map(|o| !o.status.success()).unwrap_or(true) {
            eprintln!("ffmpeg not found: skipped");
            return;
        }
        let ctx = JobCtx::detached();
        for (k, _, def, _) in RECIPES {
            let v = sfx_job(&ctx, &json!({ "engine": "procedural", "recipe": k })).unwrap_or_else(|e| panic!("{k}: {e}"));
            assert!(Path::new(v["mp3"].as_str().unwrap()).is_file() && Path::new(v["wav"].as_str().unwrap()).is_file(), "{k}");
            let d = v["duration"].as_f64().unwrap();
            assert!((d - *def as f64).abs() < 0.15, "{k}: {d} vs {def}");
        }
        let src = root().join("tone-test.wav");
        run_ff(&[s("-f"), s("lavfi"), s("-i"), s("sine=f=330:d=6"), s(src.to_string_lossy())]).unwrap();
        let v = music_job(&ctx, &json!({ "engine": "loop", "path": src.to_string_lossy(), "seconds": 20 })).unwrap();
        assert!((v["duration"].as_f64().unwrap() - 20.0).abs() < 0.3, "{v}");
        assert_eq!(v["kind"], "music");
        assert!(list(Some("sfx")).unwrap().len() >= RECIPES.len());
        assert!(sfx_job(&ctx, &json!({ "engine": "procedural", "recipe": "nope" })).is_err());
        assert!(library_stats()["items"].as_u64().unwrap() > RECIPES.len() as u64);
    }
}
