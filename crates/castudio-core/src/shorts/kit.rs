//! Finds the media tools (ffmpeg, the stick-figure engine and its kit, node, the style skills)
//! and runs them with their output appended to the episode log.
use crate::error::StudioError;
use crate::prefs::get_setting;
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn home() -> PathBuf {
    directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
}

fn setting(key: &str) -> Option<String> {
    get_setting(key).ok().flatten().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Skill folders are looked up in Claude Code's and Hermes' skill dirs.
pub fn skill_dir(name: &str) -> Option<PathBuf> {
    let h = home();
    [h.join(".claude/skills").join(name), h.join(".hermes/skills").join(name)]
        .into_iter()
        .find(|p| p.join("SKILL.md").exists())
}

pub fn sf_engine() -> Option<PathBuf> {
    if let Some(s) = setting("shorts_sf_engine") {
        let p = PathBuf::from(s);
        if p.join("sf").exists() {
            return Some(p);
        }
    }
    skill_dir("stick-figure").map(|d| d.join("engine")).filter(|p| p.join("sf").exists())
}

/// The stick-figure kit: a python venv (edge-tts, kokoro), node_modules (playwright, ffmpeg-static), models.
pub fn sf_kit() -> Option<PathBuf> {
    let eng = sf_engine()?;
    let txt = std::fs::read_to_string(eng.join("kitpath.txt")).ok()?;
    let p = PathBuf::from(txt.trim());
    p.exists().then_some(p)
}

/// Python with edge-tts/kokoro: the stick-figure kit's, else the CALakon kit's.
pub fn python() -> Option<PathBuf> {
    sf_kit()
        .and_then(|kit| [kit.join(".venv/bin/python"), kit.join(".venv/Scripts/python.exe")].into_iter().find(|p| p.exists()))
        .or_else(super::calakon::kit_python)
}

/// node_modules with playwright and ffmpeg-static: the stick-figure kit's, else the CALakon kit's.
pub fn node_path() -> Option<PathBuf> {
    sf_kit().map(|k| k.join("node_modules")).filter(|p| p.exists()).or_else(super::calakon::kit_node_modules)
}

fn has_encoder(ff: &str, enc: &str) -> bool {
    Command::new(ff)
        .args(["-hide_banner", "-encoders"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(enc))
        .unwrap_or(false)
}

/// ffmpeg to use: the configured one, else one with libx264 (system, then the kit's ffmpeg-static), else system.
pub fn ffmpeg() -> String {
    if let Some(s) = setting("shorts_ffmpeg") {
        return s;
    }
    if let Some(b) = crate::convert::bundled_ffmpeg()
        && has_encoder(&b, "libx264")
    {
        return b;
    }
    if has_encoder("ffmpeg", "libx264") {
        return "ffmpeg".into();
    }
    if let Some(nm) = node_path() {
        let p = nm.join("ffmpeg-static").join(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" });
        if p.exists() {
            return p.to_string_lossy().into();
        }
    }
    "ffmpeg".into()
}

/// Video encoder arguments for the chosen ffmpeg.
pub fn video_codec(ff: &str) -> Vec<String> {
    let v: &[&str] = if has_encoder(ff, "libx264") {
        &["-c:v", "libx264", "-preset", "medium", "-crf", "18", "-pix_fmt", "yuv420p"]
    } else if has_encoder(ff, "libopenh264") {
        &["-c:v", "libopenh264", "-b:v", "14M", "-pix_fmt", "yuv420p"]
    } else {
        &["-c:v", "mpeg4", "-q:v", "2", "-pix_fmt", "yuv420p"]
    };
    v.iter().map(|s| s.to_string()).collect()
}

#[derive(Debug, Serialize)]
pub struct ToolCheck {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

/// What this machine can do (shown in the UI and returned by the `shorts_doctor` tool).
pub fn doctor() -> Vec<ToolCheck> {
    let mut v = vec![];
    let mut add = |name: &str, ok: bool, detail: String| v.push(ToolCheck { name: name.into(), ok, detail });
    let ff = ffmpeg();
    let ff_ok = Command::new(&ff).arg("-version").output().is_ok();
    add("ffmpeg", ff_ok, ff.clone());
    add("h264 encoder", ff_ok && (has_encoder(&ff, "libx264") || has_encoder(&ff, "libopenh264")), video_codec(&ff).get(1).cloned().unwrap_or_default());
    add("node", Command::new("node").arg("-v").output().is_ok(), "node".into());
    add("stick-figure engine", sf_engine().is_some(), sf_engine().map(|p| p.display().to_string()).unwrap_or("not found (install the stick-figure skill)".into()));
    add("voice and render kit (edge-tts, kokoro, playwright)", python().is_some() && node_path().is_some(), python().map(|p| p.display().to_string()).unwrap_or("not found (install CALakon or the stick-figure kit)".into()));
    for s in ["papercraft", "pixelcore"] {
        add(&format!("{s} skill"), skill_dir(s).is_some(), skill_dir(s).map(|p| p.display().to_string()).unwrap_or("not found (needed by the agent that builds the scene)".into()));
    }
    for (name, ok, detail) in super::calakon::doctor() {
        add(&name, ok, detail);
    }
    let key = crate::shorts::elevenlabs_key().is_ok();
    add("ElevenLabs key", key, if key { "set".into() } else { "not set (optional)".into() });
    v
}

/// Append a line to the episode log.
pub fn log(dir: &Path, msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("log.txt")) {
        let _ = writeln!(f, "[{}] {msg}", chrono::Local::now().format("%H:%M:%S"));
    }
}

pub fn log_tail(dir: &Path, lines: usize) -> String {
    let s = std::fs::read_to_string(dir.join("log.txt")).unwrap_or_default();
    let v: Vec<&str> = s.lines().collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

/// Run a command in `cwd`, appending its output to the episode log. Errors carry the last output lines.
pub fn run(dir: &Path, cwd: &Path, program: &str, args: &[String], envs: &[(String, String)]) -> Result<String, StudioError> {
    let short = Path::new(program).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or(program.into());
    log(dir, &format!("$ {short} {}", args.iter().map(|a| if a.len() > 80 { "…" } else { a.as_str() }).collect::<Vec<_>>().join(" ")));
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(cwd).stdin(Stdio::null());
    // a playwright taken from the CALakon kit finds its browsers there
    if std::env::var_os("PLAYWRIGHT_BROWSERS_PATH").is_none()
        && sf_kit().is_none()
        && let Some(b) = super::calakon::kit_browsers()
    {
        cmd.env("PLAYWRIGHT_BROWSERS_PATH", b);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().map_err(|e| StudioError::Media(format!("cannot run {short}: {e}")))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if !text.trim().is_empty() {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("log.txt")) {
            let _ = f.write_all(text.as_bytes());
            if !text.ends_with('\n') {
                let _ = f.write_all(b"\n");
            }
        }
    }
    if !out.status.success() {
        let tail: Vec<&str> = text.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        return Err(StudioError::Media(format!("{short} failed: {}", tail.join(" | "))));
    }
    Ok(text)
}

/// Media duration in seconds (read from ffmpeg's banner; the kit ships no ffprobe).
pub fn duration(path: &Path) -> Result<f32, StudioError> {
    let out = Command::new(ffmpeg())
        .args(["-hide_banner", "-i"])
        .arg(path)
        .output()
        .map_err(|e| StudioError::Media(format!("ffmpeg: {e}")))?;
    let s = String::from_utf8_lossy(&out.stderr);
    let d = s
        .split("Duration: ")
        .nth(1)
        .and_then(|r| r.split(',').next())
        .ok_or_else(|| StudioError::Media(format!("cannot read the duration of {}", path.display())))?;
    let p: Vec<f32> = d.trim().split(':').filter_map(|x| x.parse().ok()).collect();
    if p.len() != 3 {
        return Err(StudioError::Media(format!("odd duration '{d}'")));
    }
    Ok(p[0] * 3600.0 + p[1] * 60.0 + p[2])
}

pub fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// True when the file has an audio stream.
pub fn has_audio(path: &Path) -> bool {
    Command::new(ffmpeg())
        .args(["-hide_banner", "-i"])
        .arg(path)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stderr).contains("Audio:"))
        .unwrap_or(false)
}
