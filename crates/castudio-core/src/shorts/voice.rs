//! Voice lines, one file per beat (`vo/<beat>.wav`), so each sits on its own beat in the mix.
//! Providers: ElevenLabs (any voice id, including a cloned one), Edge (free, online), Kokoro
//! (offline, English) and `file` (the user's own recordings, `vo/<beat>.wav` or one `vo/full.wav`).
//! With ElevenLabs, the brand's `en_terms` (product name, spoken domain) are read in English.
use super::kit::{self, args, ffmpeg, log};
use super::{elevenlabs_key, episode_dir, get_brand, load, Beat, Episode, VoiceConfig};
use crate::error::StudioError;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const TRIM: &str = "silenceremove=start_periods=1:start_threshold=-45dB,areverse,silenceremove=start_periods=1:start_threshold=-45dB,areverse";

#[derive(Debug, Serialize, Clone)]
pub struct LineFit {
    pub beat: String,
    pub seconds: f32,
    pub window: f32,
    /// atempo applied to make it fit (1.0 = none)
    pub tempo: f32,
    pub fits: bool,
}

#[derive(Debug, Serialize)]
pub struct VoiceReport {
    pub provider: String,
    pub lines: Vec<LineFit>,
    pub characters_sent: usize,
    pub all_fit: bool,
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

fn line_hash(v: &VoiceConfig, terms: &[String], text: &str) -> String {
    fnv(&format!("{}|{}|{}|{}|{}|{}|{}|{:?}|{}", v.provider, v.voice, v.model, v.en_model, v.speed, v.stability, v.similarity, terms, text))
}

/// Split a line into (text, is_english) parts around the brand's English terms.
pub fn split_parts(text: &str, terms: &[String]) -> Vec<(String, bool)> {
    let mut terms: Vec<&String> = terms.iter().filter(|t| !t.trim().is_empty()).collect();
    terms.sort_by_key(|t| std::cmp::Reverse(t.len()));
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return vec![(text.trim().to_string(), false)];
    }
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let hit = terms
            .iter()
            .filter_map(|t| lower[i..].find(&t.to_lowercase()).map(|p| (p + i, t.len())))
            .min_by_key(|(p, _)| *p);
        match hit {
            Some((p, len)) if text.is_char_boundary(p) && text.is_char_boundary(p + len) => {
                let mut e = p + len;
                // keep the full stop / comma that closes the term with it
                while e < text.len() && matches!(text.as_bytes()[e], b'.' | b',' | b'!' | b'?') {
                    e += 1;
                }
                if !text[i..p].trim().is_empty() {
                    out.push((text[i..p].trim().to_string(), false));
                }
                out.push((text[p..e].trim().to_string(), true));
                i = e;
            }
            _ => {
                if !text[i..].trim().is_empty() {
                    out.push((text[i..].trim().to_string(), false));
                }
                break;
            }
        }
    }
    out
}

fn eleven(key: &str, v: &VoiceConfig, text: &str, english: bool, lang: &str, out: &Path) -> Result<(), StudioError> {
    let model = if english { &v.en_model } else { &v.model };
    let mut body = serde_json::json!({
        "text": text,
        "model_id": model,
        "voice_settings": { "stability": v.stability, "similarity_boost": v.similarity, "style": 0.0, "use_speaker_boost": true, "speed": v.speed },
    });
    if model.contains("flash") || model.contains("turbo") {
        body["language_code"] = serde_json::json!(if english { "en" } else { lang });
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(90)))
        .http_status_as_error(false)
        .build()
        .into();
    let url = format!("https://api.elevenlabs.io/v1/text-to-speech/{}?output_format=mp3_44100_128", v.voice);
    let mut res = agent
        .post(&url)
        .header("xi-api-key", key)
        .header("Accept", "audio/mpeg")
        .send_json(&body)
        .map_err(|e| StudioError::Media(format!("ElevenLabs: {e}")))?;
    let status = res.status().as_u16();
    let bytes = res
        .body_mut()
        .with_config()
        .limit(50 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| StudioError::Media(format!("ElevenLabs read: {e}")))?;
    if status != 200 {
        let msg = String::from_utf8_lossy(&bytes);
        return Err(StudioError::Media(format!("ElevenLabs HTTP {status}: {}", msg.chars().take(300).collect::<String>())));
    }
    std::fs::write(out, bytes)?;
    Ok(())
}

const EDGE_PY: &str = r#"
import asyncio, sys, edge_tts
text, voice, rate, out = sys.argv[1:5]
async def main():
    await edge_tts.Communicate(text, voice, rate=rate).save(out)
asyncio.run(main())
"#;

const KOKORO_PY: &str = r#"
import os, sys, shutil, tempfile, soundfile as sf
from kokoro_onnx import Kokoro, EspeakConfig
import espeakng_loader
text, voice, speed, out, kit = sys.argv[1:6]
data = espeakng_loader.get_data_path()
if len(data) > 100:
    short = os.path.join(tempfile.gettempdir(), "kokoro-espeak-ng-data")
    if not os.path.exists(os.path.join(short, "phontab")):
        shutil.rmtree(short, ignore_errors=True); shutil.copytree(data, short)
    data = short
k = Kokoro(os.path.join(kit, "models/kokoro-v1.0.onnx"), os.path.join(kit, "models/voices-v1.0.bin"),
           espeak_config=EspeakConfig(lib_path=espeakng_loader.get_library_path(), data_path=data))
samples, sr = k.create(text, voice=voice, speed=float(speed), lang="en-us")
sf.write(out, samples, sr)
"#;

fn helper(dir: &Path, name: &str, src: &str) -> Result<PathBuf, StudioError> {
    let p = dir.join(".tools");
    std::fs::create_dir_all(&p)?;
    let f = p.join(name);
    std::fs::write(&f, src)?;
    Ok(f)
}

fn py() -> Result<String, StudioError> {
    kit::python()
        .map(|p| p.to_string_lossy().to_string())
        .ok_or_else(|| StudioError::Media("no kit with python (edge-tts/kokoro) is installed: install CALakon or the stick-figure kit".into()))
}

/// One take of `text` into `out` (any audio format ffmpeg reads).
fn take(dir: &Path, v: &VoiceConfig, lang: &str, text: &str, english: bool, out: &Path, key: &Option<String>) -> Result<(), StudioError> {
    match v.provider.as_str() {
        "elevenlabs" => eleven(key.as_deref().unwrap_or_default(), v, text, english, lang, out),
        "edge" => {
            let h = helper(dir, "edge_line.py", EDGE_PY)?;
            let rate = format!("{:+}%", ((v.speed - 1.0) * 100.0).round() as i32);
            kit::run(dir, dir, &py()?, &[h.to_string_lossy().into(), text.into(), v.voice.clone(), rate, out.to_string_lossy().into()], &[]).map(|_| ())
        }
        "kokoro" => {
            let h = helper(dir, "kokoro_line.py", KOKORO_PY)?;
            let kitdir = kit::sf_kit().unwrap_or_else(super::calakon::kit_dir).to_string_lossy().to_string();
            kit::run(dir, dir, &py()?, &[h.to_string_lossy().into(), text.into(), v.voice.clone(), v.speed.to_string(), out.to_string_lossy().into(), kitdir], &[]).map(|_| ())
        }
        p => Err(StudioError::Validation(format!("voice provider '{p}' cannot speak text"))),
    }
}

/// Trim, join and normalise the parts of a line into `out` (mono 44.1 kHz wav).
fn join(dir: &Path, parts: &[PathBuf], out: &Path) -> Result<(), StudioError> {
    let mut a = vec![];
    for p in parts {
        a.push("-i".to_string());
        a.push(p.to_string_lossy().to_string());
    }
    let mut chain = String::new();
    for i in 0..parts.len() {
        chain.push_str(&format!("[{i}:a]aresample=44100,aformat=channel_layouts=mono,{TRIM},apad=pad_dur=0.12[p{i}];"));
    }
    for i in 0..parts.len() {
        chain.push_str(&format!("[p{i}]"));
    }
    chain.push_str(&format!("concat=n={}:v=0:a=1,{TRIM}[o]", parts.len()));
    a.extend(args(&["-filter_complex", &chain, "-map", "[o]", "-ar", "44100", "-y"]));
    a.push(out.to_string_lossy().to_string());
    let mut full = args(&["-v", "error", "-y"]);
    full.extend(a);
    kit::run(dir, dir, &ffmpeg(), &full, &[]).map(|_| ())
}

fn fit(dir: &Path, b: &Beat, file: &Path) -> Result<LineFit, StudioError> {
    let secs = kit::duration(file)?;
    let window = (b.end - b.start - 0.1).max(0.5);
    let mut tempo = 1.0;
    if secs > window && secs / window <= 1.15 {
        tempo = secs / window;
        let tmp = file.with_extension("tempo.wav");
        kit::run(dir, dir, &ffmpeg(), &[ "-v".into(), "error".into(), "-y".into(), "-i".into(), file.to_string_lossy().into(), "-af".into(), format!("atempo={tempo:.3}"), tmp.to_string_lossy().into()], &[])?;
        std::fs::rename(&tmp, file)?;
    }
    let seconds = if tempo > 1.0 { secs / tempo } else { secs };
    Ok(LineFit { beat: b.id.clone(), seconds, window, tempo, fits: seconds <= window + 0.05 })
}

pub fn beat_file(dir: &Path, beat: &str) -> PathBuf {
    dir.join("vo").join(format!("{beat}.wav"))
}

/// Make (or reuse) every beat's voice line and check that each fits its beat.
/// `only`: beat ids to remake even when unchanged.
pub fn generate(id: &str, only: &[String]) -> Result<VoiceReport, StudioError> {
    let ep: Episode = load(id)?;
    // a CALakon engine look is voiced by `calakon voice` (it also times the picture by the words)
    if ep.style.is_calakon() && ep.style.is_engine() {
        return super::calakon::voice(id);
    }
    if !ep.approvals.script {
        return Err(StudioError::Validation("approve the script first (approval: script)".into()));
    }
    let dir = episode_dir(id)?;
    let vo = dir.join("vo");
    std::fs::create_dir_all(&vo)?;
    let brand = get_brand(ep.project_id.as_deref())?;
    let v = &ep.voice;
    let lang = if ep.lang.is_empty() { "id" } else { ep.lang.as_str() };
    let mpath = vo.join("manifest.json");
    let mut manifest: BTreeMap<String, String> = std::fs::read_to_string(&mpath).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let terms = if v.provider == "elevenlabs" { brand.en_terms.clone() } else { vec![] };

    if v.provider == "none" {
        return Ok(VoiceReport { provider: "none".into(), lines: vec![], characters_sent: 0, all_fit: true });
    }
    if v.provider == "file" {
        let mut lines = vec![];
        for b in ep.beats.iter().filter(|b| !b.vo.trim().is_empty()) {
            let f = beat_file(&dir, &b.id);
            if f.exists() {
                lines.push(fit(&dir, b, &f)?);
            }
        }
        if lines.is_empty() && !vo.join("full.wav").exists() {
            return Err(StudioError::Validation("put your recordings in vo/<beat>.wav (one per beat) or vo/full.wav (the whole voice-over)".into()));
        }
        let all_fit = lines.iter().all(|l| l.fits);
        return Ok(VoiceReport { provider: "file".into(), lines, characters_sent: 0, all_fit });
    }

    // what will be (re)made, and what it costs
    let todo: Vec<&Beat> = ep
        .beats
        .iter()
        .filter(|b| !b.vo.trim().is_empty())
        .filter(|b| only.contains(&b.id) || manifest.get(&b.id) != Some(&line_hash(v, &terms, &b.vo)) || !beat_file(&dir, &b.id).exists())
        .collect();
    let chars: usize = todo.iter().map(|b| b.vo.chars().count()).sum();
    let key = if v.provider == "elevenlabs" {
        let max = super::get_settings(false)?.elevenlabs_max_chars as usize;
        if chars > max {
            return Err(StudioError::Validation(format!("this run would send {chars} characters to ElevenLabs, over the {max} limit in Shorts settings")));
        }
        if v.voice.trim().is_empty() {
            return Err(StudioError::Validation("set the ElevenLabs voice id".into()));
        }
        Some(elevenlabs_key()?)
    } else {
        None
    };
    log(&dir, &format!("voice: {} via {} ({} lines, {chars} chars)", v.voice, v.provider, todo.len()));

    for b in &todo {
        let parts = if terms.is_empty() { vec![(b.vo.trim().to_string(), lang == "en")] } else { split_parts(b.vo.trim(), &terms) };
        let mut files = vec![];
        for (i, (text, en)) in parts.iter().enumerate() {
            let f = vo.join(format!("{}_p{i}.{}", b.id, if v.provider == "kokoro" { "wav" } else { "mp3" }));
            take(&dir, v, lang, text, *en, &f, &key)?;
            files.push(f);
        }
        join(&dir, &files, &beat_file(&dir, &b.id))?;
        for f in files {
            let _ = std::fs::remove_file(f);
        }
        manifest.insert(b.id.clone(), line_hash(v, &terms, &b.vo));
        std::fs::write(&mpath, serde_json::to_string_pretty(&manifest)?)?;
    }

    let mut lines = vec![];
    for b in ep.beats.iter().filter(|b| !b.vo.trim().is_empty()) {
        lines.push(fit(&dir, b, &beat_file(&dir, &b.id))?);
    }
    let all_fit = lines.iter().all(|l| l.fits);
    for l in lines.iter().filter(|l| !l.fits) {
        log(&dir, &format!("voice: {} is {:.2} s, its beat leaves {:.2} s: shorten the line or widen the beat", l.beat, l.seconds, l.window));
    }
    Ok(VoiceReport { provider: v.provider.clone(), lines, characters_sent: if v.provider == "elevenlabs" { chars } else { 0 }, all_fit })
}

#[cfg(test)]
mod tests {
    use super::split_parts;
    #[test]
    fn splits_english_terms() {
        let t = vec!["CACalm".to_string(), "cacalm dot fathforce dot com".to_string()];
        let p = split_parts("Download gratis di cacalm dot fathforce dot com.", &t);
        assert_eq!(p, vec![("Download gratis di".into(), false), ("cacalm dot fathforce dot com.".into(), true)]);
        let p = split_parts("Jadi, saya buat CACalm. Selesai", &t);
        assert_eq!(p, vec![("Jadi, saya buat".into(), false), ("CACalm.".into(), true), ("Selesai".into(), false)]);
    }
}
