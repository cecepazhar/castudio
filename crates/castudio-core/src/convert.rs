//! Convert Studio: converts and compresses audio, video and images with ffmpeg, a batch at a time
//! (the Format Factory kind of job). Nothing is stored in the database: a job lives in memory while the
//! app runs, its files are written to the output folder, and an output never replaces an existing file.
//!
//! * `doctor()` says which target formats this machine's ffmpeg can write.
//! * `probe()` reads a file's duration, size and streams.
//! * `start()` queues a batch and returns a job id; `status()` is polled for progress; `cancel()` stops it.
//! * Target `"same"` compresses: it keeps the input's family (lossless raw formats go to a smaller lossless one).
use crate::error::StudioError;
use parking_lot::Mutex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

const MAX_FILES: usize = 500;

pub const AUDIO_EXTS: &[&str] = &["mp3", "wav", "flac", "m4a", "aac", "ogg", "oga", "opus", "wma", "aiff", "aif", "amr", "mka", "ac3", "caf"];
pub const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "webm", "mov", "avi", "wmv", "flv", "m4v", "mpg", "mpeg", "ts", "mts", "m2ts", "3gp", "gif"];
pub const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "jfif", "png", "webp", "avif", "bmp", "tif", "tiff", "ico"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Audio,
    Video,
    Image,
}

struct Fmt {
    key: &'static str,
    kind: Kind,
    label: &'static str,
    ext: &'static str,
}

const fn f(key: &'static str, kind: Kind, label: &'static str, ext: &'static str) -> Fmt {
    Fmt { key, kind, label, ext }
}

const FORMATS: &[Fmt] = &[
    f("mp3", Kind::Audio, "MP3", "mp3"),
    f("m4a", Kind::Audio, "M4A (AAC)", "m4a"),
    f("wav", Kind::Audio, "WAV", "wav"),
    f("flac", Kind::Audio, "FLAC", "flac"),
    f("ogg", Kind::Audio, "OGG (Vorbis)", "ogg"),
    f("opus", Kind::Audio, "OPUS", "opus"),
    f("wma", Kind::Audio, "WMA", "wma"),
    f("aiff", Kind::Audio, "AIFF", "aiff"),
    f("mp4", Kind::Video, "MP4 (H.264)", "mp4"),
    f("mp4_h265", Kind::Video, "MP4 (H.265, lebih kecil)", "mp4"),
    f("mkv", Kind::Video, "MKV", "mkv"),
    f("webm", Kind::Video, "WEBM (VP9)", "webm"),
    f("mov", Kind::Video, "MOV", "mov"),
    f("avi", Kind::Video, "AVI", "avi"),
    f("gif", Kind::Video, "GIF animasi", "gif"),
    f("jpg", Kind::Image, "JPG", "jpg"),
    f("png", Kind::Image, "PNG", "png"),
    f("webp", Kind::Image, "WEBP", "webp"),
    f("avif", Kind::Image, "AVIF", "avif"),
    f("bmp", Kind::Image, "BMP", "bmp"),
    f("tiff", Kind::Image, "TIFF", "tiff"),
    f("ico", Kind::Image, "ICO (ikon)", "ico"),
];

fn fmt(key: &str) -> Option<&'static Fmt> {
    FORMATS.iter().find(|x| x.key == key)
}

// ───────────────────────────── ffmpeg ─────────────────────────────

fn command(program: &str) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

fn runs(program: &str) -> bool {
    command(program).arg("-version").output().map(|o| o.status.success()).unwrap_or(false)
}

/// An ffmpeg shipped with CAStudio: next to the executable, or in its `ffmpeg/` resource folder (see
/// `scripts/bundle-ffmpeg.ps1`, which copies a build the owner picked into the installer).
pub fn bundled_ffmpeg() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    [dir.join(name), dir.join("ffmpeg").join(name), dir.join("resources").join("ffmpeg").join(name), dir.join("../Resources/ffmpeg").join(name)]
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().to_string())
}

/// ffmpeg to use: `CASTUDIO_FFMPEG`, the path set in the Shorts settings, the one shipped with CAStudio, `ffmpeg` on
/// the PATH, else the Shorts kit's.
pub fn ffmpeg() -> String {
    if let Some(p) = std::env::var("CASTUDIO_FFMPEG").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return p;
    }
    if let Some(p) = crate::prefs::get_setting("shorts_ffmpeg").ok().flatten().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return p;
    }
    if let Some(p) = bundled_ffmpeg() {
        return p;
    }
    if runs("ffmpeg") {
        return "ffmpeg".into();
    }
    crate::shorts::kit::ffmpeg()
}

/// The encoders and muxers one ffmpeg build has.
pub struct Caps {
    encoders: String,
    muxers: String,
}

fn has(list: &str, name: &str) -> bool {
    list.lines().any(|l| l.split_whitespace().nth(1) == Some(name))
}

impl Caps {
    pub fn load(ff: &str) -> Result<Caps, StudioError> {
        let list = |what: &str| -> Result<String, StudioError> {
            let o = command(ff).args(["-hide_banner", what]).output().map_err(|e| StudioError::Media(format!("cannot run ffmpeg ({ff}): {e}")))?;
            Ok(String::from_utf8_lossy(&o.stdout).to_string())
        };
        Ok(Caps { encoders: list("-encoders")?, muxers: list("-muxers")? })
    }

    fn enc(&self, n: &str) -> bool {
        has(&self.encoders, n)
    }

    fn mux(&self, n: &str) -> bool {
        has(&self.muxers, n)
    }

    fn h264(&self) -> Option<&'static str> {
        ["libx264", "libopenh264"].into_iter().find(|e| self.enc(e))
    }

    fn av1(&self) -> Option<&'static str> {
        ["libaom-av1", "libsvtav1"].into_iter().find(|e| self.enc(e))
    }

    /// Why this machine cannot write the format, if it cannot.
    fn missing(&self, t: &Fmt) -> Option<String> {
        let need = |names: &[&str]| names.iter().find(|n| !self.enc(n)).map(|n| format!("ffmpeg has no '{n}' encoder"));
        match t.key {
            "mp3" => need(&["libmp3lame"]),
            "m4a" => need(&["aac"]),
            "wav" => need(&["pcm_s16le"]),
            "flac" => need(&["flac"]),
            "ogg" => need(&["libvorbis"]),
            "opus" => need(&["libopus"]),
            "wma" => need(&["wmav2"]),
            "aiff" => need(&["pcm_s16be"]),
            "mp4" | "mkv" | "mov" => need(&["aac"]).or_else(|| self.h264().is_none().then(|| "ffmpeg has no H.264 encoder (libx264)".into())),
            "mp4_h265" => need(&["libx265", "aac"]),
            "webm" => need(&["libvpx-vp9", "libopus"]),
            "avi" => need(&["mpeg4", "libmp3lame"]),
            "gif" => need(&["gif"]),
            "jpg" => need(&["mjpeg"]),
            "png" => need(&["png"]),
            "webp" => need(&["libwebp"]),
            "avif" => {
                if self.av1().is_none() {
                    Some("ffmpeg has no AV1 encoder (libaom-av1 or libsvtav1)".into())
                } else if !self.mux("avif") {
                    Some("ffmpeg has no avif muxer".into())
                } else {
                    None
                }
            }
            "bmp" => need(&["bmp"]),
            "tiff" => need(&["tiff"]),
            "ico" => (!self.mux("ico")).then(|| "ffmpeg has no ico muxer".into()),
            _ => Some("unknown format".into()),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct FormatInfo {
    pub key: String,
    pub kind: Kind,
    pub label: String,
    pub ext: String,
    pub available: bool,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct Doctor {
    pub ffmpeg: String,
    pub ok: bool,
    pub version: String,
    pub out_dir: String,
    pub formats: Vec<FormatInfo>,
    pub audio_exts: Vec<String>,
    pub video_exts: Vec<String>,
    pub image_exts: Vec<String>,
    pub hint: String,
}

pub fn default_out_dir() -> PathBuf {
    let d = crate::paths::export_dir().join("convert");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

pub fn doctor() -> Doctor {
    doctor_with(&ffmpeg())
}

pub fn doctor_with(ff: &str) -> Doctor {
    let version = command(ff)
        .arg("-version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").to_string());
    let caps = version.as_ref().and_then(|_| Caps::load(ff).ok());
    let formats = FORMATS
        .iter()
        .map(|t| {
            let reason = match &caps {
                Some(c) => c.missing(t).unwrap_or_default(),
                None => "ffmpeg not available".into(),
            };
            FormatInfo { key: t.key.into(), kind: t.kind, label: t.label.into(), ext: t.ext.into(), available: reason.is_empty(), reason }
        })
        .collect();
    let ok = version.is_some();
    Doctor {
        ffmpeg: ff.into(),
        ok,
        version: version.unwrap_or_default(),
        out_dir: default_out_dir().to_string_lossy().into(),
        formats,
        audio_exts: strs(AUDIO_EXTS),
        video_exts: strs(VIDEO_EXTS),
        image_exts: strs(IMAGE_EXTS),
        hint: if ok { String::new() } else { "ffmpeg tidak ditemukan. Pasang dengan `winget install Gyan.FFmpeg` (Windows), `brew install ffmpeg` (macOS) atau `apt install ffmpeg` (Linux), atau isi lokasinya di Pengaturan Shorts (ffmpeg).".into() },
    }
}

// ───────────────────────────── probe ─────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct MediaInfo {
    pub path: String,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub duration: f32,
    pub width: u32,
    pub height: u32,
    pub has_audio: bool,
    pub has_video: bool,
    pub codec_video: String,
    pub codec_audio: String,
}

struct Banner {
    duration: f32,
    width: u32,
    height: u32,
    has_audio: bool,
    has_video: bool,
    codec_video: String,
    codec_audio: String,
}

/// Reads what ffmpeg prints about an input (`ffmpeg -i file`). A cover picture inside an audio file is not a video.
fn parse_banner(s: &str) -> Banner {
    let mut b = Banner { duration: 0.0, width: 0, height: 0, has_audio: false, has_video: false, codec_video: String::new(), codec_audio: String::new() };
    if let Some(d) = s.split("Duration: ").nth(1).and_then(|r| r.split(',').next()) {
        let p: Vec<f32> = d.trim().split(':').filter_map(|x| x.parse().ok()).collect();
        if p.len() == 3 {
            b.duration = p[0] * 3600.0 + p[1] * 60.0 + p[2];
        }
    }
    let dims = Regex::new(r", (\d{2,5})x(\d{2,5})").expect("static regex");
    for line in s.lines().filter(|l| l.contains("Stream #")) {
        if let Some(rest) = line.split("Video: ").nth(1) {
            if line.contains("attached pic") || b.has_video {
                continue;
            }
            b.has_video = true;
            b.codec_video = rest.split([' ', ',', '(']).next().unwrap_or("").to_string();
            if let Some(c) = dims.captures(rest) {
                b.width = c[1].parse().unwrap_or(0);
                b.height = c[2].parse().unwrap_or(0);
            }
        } else if let Some(rest) = line.split("Audio: ").nth(1)
            && !b.has_audio
        {
            b.has_audio = true;
            b.codec_audio = rest.split([' ', ',', '(']).next().unwrap_or("").to_string();
        }
    }
    b
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn classify(ext: &str, b: &Banner) -> Kind {
    let by_ext = if AUDIO_EXTS.contains(&ext) {
        Some(Kind::Audio)
    } else if VIDEO_EXTS.contains(&ext) {
        Some(Kind::Video)
    } else if IMAGE_EXTS.contains(&ext) {
        Some(Kind::Image)
    } else {
        None
    };
    match by_ext {
        // an .mp4 or .mkv with sound only is audio
        Some(Kind::Video) if !b.has_video && b.has_audio => Kind::Audio,
        Some(k) => k,
        None if b.has_video && b.duration > 0.0 => Kind::Video,
        None if b.has_video => Kind::Image,
        None => Kind::Audio,
    }
}

pub fn probe(path: &str) -> Result<MediaInfo, StudioError> {
    probe_with(&ffmpeg(), Path::new(path))
}

pub fn probe_with(ff: &str, path: &Path) -> Result<MediaInfo, StudioError> {
    let meta = std::fs::metadata(path).map_err(|_| StudioError::NotFound(path.display().to_string()))?;
    if !meta.is_file() {
        return Err(StudioError::Validation(format!("{} is not a file", path.display())));
    }
    let out = command(ff).args(["-hide_banner", "-i"]).arg(path).output().map_err(|e| StudioError::Media(format!("cannot run ffmpeg ({ff}): {e}")))?;
    let text = String::from_utf8_lossy(&out.stderr).to_string();
    if !text.contains("Input #0") {
        let last = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("unreadable file");
        return Err(StudioError::Media(format!("{}: {last}", path.display())));
    }
    let b = parse_banner(&text);
    let kind = classify(&ext_of(path), &b);
    Ok(MediaInfo {
        path: path.to_string_lossy().into(),
        name: path.file_name().map(|s| s.to_string_lossy().into()).unwrap_or_default(),
        kind,
        size: meta.len(),
        duration: b.duration,
        width: b.width,
        height: b.height,
        has_audio: b.has_audio,
        has_video: b.has_video,
        codec_video: b.codec_video,
        codec_audio: b.codec_audio,
    })
}

// ───────────────────────────── options and arguments ─────────────────────────────

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// "high", "balanced" (default) or "small".
    pub quality: String,
    /// Video: tallest height in pixels. Image: longest side. Never enlarges.
    pub max_size: Option<u32>,
    pub fps: Option<u32>,
    /// kbps, lossy audio only.
    pub audio_bitrate: Option<u32>,
    pub sample_rate: Option<u32>,
    pub mono: bool,
    pub no_audio: bool,
    pub strip_metadata: bool,
    /// Trim, in seconds.
    pub start: Option<f64>,
    pub end: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub files: Vec<String>,
    /// A format key from `doctor().formats`, or "same" to compress in the input's own family.
    pub target: String,
    #[serde(default)]
    pub options: Options,
    pub out_dir: Option<String>,
}

fn qidx(q: &str) -> usize {
    match q {
        "high" => 0,
        "small" => 2,
        _ => 1,
    }
}

fn s(x: impl ToString) -> String {
    x.to_string()
}

fn compatible(src: Kind, dst: Kind) -> bool {
    matches!((src, dst), (Kind::Audio, Kind::Audio) | (Kind::Video, _) | (Kind::Image, Kind::Image))
}

/// What "same" means for an input: its own format when that is a compressed one, else a smaller lossless/lossy one.
fn resolve_same(kind: Kind, ext: &str) -> &'static str {
    match kind {
        Kind::Audio => match ext {
            "mp3" => "mp3",
            "m4a" | "aac" => "m4a",
            "ogg" | "oga" => "ogg",
            "opus" => "opus",
            "wma" => "wma",
            "flac" => "flac",
            _ => "mp3", // wav, aiff and the rest are raw or rare: mp3 is what shrinks them
        },
        Kind::Video => "mp4",
        Kind::Image => match ext {
            "jpg" | "jpeg" | "jfif" => "jpg",
            "webp" => "webp",
            "avif" => "avif",
            "png" => "png",
            _ => "png", // bmp, tiff, ico: PNG is the lossless one that is smaller
        },
    }
}

fn trim_secs(o: &Options) -> (Option<f64>, Option<f64>) {
    let start = o.start.filter(|s| s.is_finite() && *s > 0.0);
    let from = start.unwrap_or(0.0);
    let len = o.end.filter(|e| e.is_finite() && *e > from).map(|e| e - from);
    (start, len)
}

/// ffmpeg arguments for one file. Pure, so it is unit-tested without ffmpeg.
fn build_args(caps: &Caps, input: &Path, output: &Path, src: &MediaInfo, t: &Fmt, o: &Options) -> Result<Vec<String>, StudioError> {
    if !compatible(src.kind, t.kind) {
        let (a, b) = (format!("{:?}", src.kind).to_lowercase(), format!("{:?}", t.kind).to_lowercase());
        return Err(StudioError::Validation(format!("a {a} file cannot become {} ({b})", t.label)));
    }
    if let Some(why) = caps.missing(t) {
        return Err(StudioError::Media(format!("{} is not available: {why}", t.label)));
    }
    let q = qidx(&o.quality);
    let mut a: Vec<String> = ["-hide_banner", "-nostdin", "-n", "-loglevel", "error", "-nostats", "-progress", "pipe:1"].iter().map(|x| x.to_string()).collect();
    let (start, len) = trim_secs(o);
    if let Some(st) = start {
        a.extend([s("-ss"), format!("{st:.3}")]);
    }
    a.extend([s("-i"), input.to_string_lossy().into()]);
    let still = t.kind == Kind::Image;
    if let Some(l) = len.filter(|_| !still) {
        a.extend([s("-t"), format!("{l:.3}")]);
    }
    let sample_rate = o.sample_rate.filter(|r| (8000..=192_000).contains(r));
    let audio_tail = |a: &mut Vec<String>| {
        if o.mono {
            a.extend([s("-ac"), s(1)]);
        }
        if let Some(r) = sample_rate {
            a.extend([s("-ar"), s(r)]);
        }
    };
    match t.kind {
        Kind::Audio => {
            if !src.has_audio {
                return Err(StudioError::Validation(format!("{} has no audio", src.name)));
            }
            a.extend([s("-vn"), s("-map"), s("0:a:0")]);
            let lossy = |table: [u32; 3]| o.audio_bitrate.map(|b| b.clamp(32, 512)).unwrap_or(table[q]);
            let (codec, extra): (&str, Vec<String>) = match t.key {
                "mp3" => ("libmp3lame", vec![s("-b:a"), format!("{}k", lossy([320, 192, 96]))]),
                "m4a" => ("aac", vec![s("-b:a"), format!("{}k", lossy([256, 160, 96])), s("-movflags"), s("+faststart")]),
                "ogg" => ("libvorbis", vec![s("-b:a"), format!("{}k", lossy([256, 160, 80]))]),
                "opus" => ("libopus", vec![s("-b:a"), format!("{}k", lossy([192, 128, 64]))]),
                "wma" => ("wmav2", vec![s("-b:a"), format!("{}k", lossy([256, 160, 96]))]),
                "flac" => ("flac", vec![s("-compression_level"), s(8)]),
                "aiff" => ("pcm_s16be", vec![]),
                _ => ("pcm_s16le", vec![]),
            };
            a.extend([s("-c:a"), s(codec)]);
            a.extend(extra);
            audio_tail(&mut a);
        }
        Kind::Video if t.key == "gif" => {
            let h = o.max_size.filter(|h| *h >= 16).unwrap_or(360);
            let fps = o.fps.filter(|f| (1..=60).contains(f)).unwrap_or(12);
            a.extend([
                s("-map"),
                s("0:v:0"),
                s("-an"),
                s("-vf"),
                format!("fps={fps},scale=-2:min({h}\\,ih):flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse"),
                s("-loop"),
                s(0),
            ]);
        }
        Kind::Video => {
            if !src.has_video {
                return Err(StudioError::Validation(format!("{} has no video", src.name)));
            }
            a.extend([s("-map"), s("0:v:0")]);
            let keep_audio = !o.no_audio && src.has_audio;
            if keep_audio {
                a.extend([s("-map"), s("0:a:0")]);
            }
            let mut vf: Vec<String> = vec![];
            if let Some(h) = o.max_size.filter(|h| *h >= 16) {
                vf.push(format!("scale=-2:min({h}\\,ih)"));
            }
            if let Some(f) = o.fps.filter(|f| (1..=120).contains(f)) {
                vf.push(format!("fps={f}"));
            }
            vf.push(s("scale=trunc(iw/2)*2:trunc(ih/2)*2")); // yuv420p wants even sides
            a.extend([s("-vf"), vf.join(",")]);
            match t.key {
                "mp4_h265" => a.extend(
                    ["-c:v", "libx265", "-preset", "medium", "-crf", ["24", "28", "33"][q], "-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-x265-params", "log-level=error"].map(s),
                ),
                "webm" => a.extend(["-c:v", "libvpx-vp9", "-b:v", "0", "-crf", ["30", "36", "42"][q], "-row-mt", "1", "-cpu-used", "4", "-pix_fmt", "yuv420p"].map(s)),
                "avi" => a.extend(["-c:v", "mpeg4", "-q:v", ["2", "5", "10"][q], "-pix_fmt", "yuv420p"].map(s)),
                _ => match caps.h264() {
                    Some("libx264") => a.extend(["-c:v", "libx264", "-preset", "medium", "-crf", ["18", "23", "29"][q], "-pix_fmt", "yuv420p"].map(s)),
                    _ => a.extend(["-c:v", "libopenh264", "-b:v", ["10M", "4M", "1500k"][q], "-pix_fmt", "yuv420p"].map(s)),
                },
            }
            if keep_audio {
                let (codec, table): (&str, [u32; 3]) = match t.key {
                    "webm" => ("libopus", [160, 112, 64]),
                    "avi" => ("libmp3lame", [256, 160, 96]),
                    _ => ("aac", [192, 128, 96]),
                };
                a.extend([s("-c:a"), s(codec), s("-b:a"), format!("{}k", o.audio_bitrate.map(|b| b.clamp(32, 512)).unwrap_or(table[q]))]);
                audio_tail(&mut a);
            }
            if matches!(t.key, "mp4" | "mp4_h265" | "mov") {
                a.extend([s("-movflags"), s("+faststart")]);
            }
        }
        Kind::Image => {
            if !src.has_video {
                return Err(StudioError::Validation(format!("{} has no picture", src.name)));
            }
            a.extend([s("-map"), s("0:v:0"), s("-frames:v"), s(1)]);
            let mut side = o.max_size.filter(|v| *v >= 16);
            if t.key == "ico" {
                side = Some(side.map_or(256, |v| v.min(256)));
            }
            if let Some(v) = side {
                a.extend([s("-vf"), format!("scale=w=min({v}\\,iw):h=min({v}\\,ih):force_original_aspect_ratio=decrease")]);
            }
            match t.key {
                "jpg" => a.extend(["-c:v", "mjpeg", "-q:v", ["2", "5", "12"][q], "-pix_fmt", "yuvj420p"].map(s)),
                "png" => a.extend(["-c:v", "png", "-compression_level", ["6", "7", "9"][q]].map(s)),
                "webp" => a.extend(["-c:v", "libwebp", "-quality", ["92", "80", "55"][q], "-compression_level", "4"].map(s)),
                "avif" => {
                    let crf = ["22", "32", "42"][q];
                    if caps.av1() == Some("libaom-av1") {
                        a.extend(["-c:v", "libaom-av1", "-crf", crf, "-b:v", "0", "-cpu-used", "6", "-still-picture", "1"].map(s));
                    } else {
                        a.extend(["-c:v", "libsvtav1", "-crf", crf].map(s));
                    }
                }
                "tiff" => a.extend(["-c:v", "tiff", "-compression_algo", "lzw"].map(s)),
                "bmp" => a.extend(["-c:v", "bmp"].map(s)),
                _ => {}
            }
        }
    }
    if o.strip_metadata {
        a.extend([s("-map_metadata"), s("-1")]);
    }
    a.push(output.to_string_lossy().into());
    Ok(a)
}

/// `dir/stem.ext`, or `dir/stem (2).ext` and so on when that exists: an output never replaces a file.
fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    p
}

// ───────────────────────────── jobs ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemState {
    pub input: String,
    pub name: String,
    pub kind: String,
    /// queued | running | done | failed | cancelled
    pub state: String,
    pub progress: f32,
    pub output: Option<String>,
    pub in_bytes: u64,
    pub out_bytes: u64,
    pub error: Option<String>,
    pub secs: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobState {
    pub id: String,
    /// running | done | cancelled
    pub state: String,
    pub out_dir: String,
    pub started_at: i64,
    pub items: Vec<ItemState>,
}

struct Handle {
    state: Mutex<JobState>,
    /// the queue's cancel flag for this job
    cancel: Arc<AtomicBool>,
    child: Mutex<Option<Child>>,
}

/// Batches running in this process, so a cancel can kill their ffmpeg at once.
fn running() -> &'static Mutex<HashMap<String, Arc<Handle>>> {
    static J: OnceLock<Mutex<HashMap<String, Arc<Handle>>>> = OnceLock::new();
    J.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A batch's state, read from CAStudio's queue (works from any process).
pub fn status(id: &str) -> Result<JobState, StudioError> {
    let q = crate::queue::get(id)?;
    if q.kind != "convert.batch" {
        return Err(StudioError::NotFound(format!("convert job {id}")));
    }
    let mut st: JobState = q.detail.clone().and_then(|d| serde_json::from_value(d).ok()).ok_or_else(|| StudioError::NotFound(format!("convert job {id}")))?;
    st.id = id.to_string();
    st.state = match q.state.as_str() {
        "queued" | "running" => "running".into(),
        "cancelled" => "cancelled".into(),
        _ => "done".into(),
    };
    if matches!(q.state.as_str(), "failed" | "interrupted") {
        for it in st.items.iter_mut().filter(|i| i.state == "running" || i.state == "queued") {
            it.state = "failed".into();
            it.error = Some(q.message.clone());
        }
    }
    if q.state == "cancelled" {
        for it in st.items.iter_mut().filter(|i| i.state == "running" || i.state == "queued") {
            it.state = "cancelled".into();
        }
    }
    Ok(st)
}

pub fn cancel(id: &str) -> Result<(), StudioError> {
    crate::queue::cancel(id)?;
    if let Some(h) = running().lock().get(id).cloned() {
        h.cancel.store(true, Ordering::SeqCst);
        if let Some(c) = h.child.lock().as_mut() {
            let _ = c.kill();
        }
    }
    Ok(())
}

fn set_item(h: &Handle, idx: usize, f: impl FnOnce(&mut ItemState)) {
    f(&mut h.state.lock().items[idx]);
}

/// Run ffmpeg for one item, feeding its progress to the job. `total` is the seconds being written (0 when unknown).
fn run_ffmpeg(ff: &str, args: &[String], total: f32, h: &Handle, idx: usize) -> Result<(), StudioError> {
    let mut child = command(ff)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| StudioError::Media(format!("cannot run ffmpeg ({ff}): {e}")))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    *h.child.lock() = Some(child);
    if h.cancel.load(Ordering::SeqCst)
        && let Some(c) = h.child.lock().as_mut()
    {
        let _ = c.kill();
    }
    let errs = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut e) = stderr {
            let _ = e.read_to_string(&mut text);
        }
        text
    });
    if let Some(o) = stdout {
        for line in BufReader::new(o).lines().map_while(Result::ok) {
            if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<i64>().ok())
                && total > 0.0
            {
                let p = (us as f32 / 1_000_000.0 / total).clamp(0.0, 0.99);
                set_item(h, idx, |it| it.progress = p);
            }
        }
    }
    let status = h.child.lock().take().map(|mut c| c.wait());
    let text = errs.join().unwrap_or_default();
    if h.cancel.load(Ordering::SeqCst) {
        return Err(StudioError::Media("cancelled".into()));
    }
    match status {
        Some(Ok(st)) if st.success() => Ok(()),
        _ => {
            let tail: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
            Err(StudioError::Media(if tail.is_empty() { "ffmpeg failed".into() } else { tail.join(" | ") }))
        }
    }
}

/// Convert one file. Returns the output path.
/// What every file of a batch shares.
struct Ctx<'a> {
    ff: &'a str,
    caps: &'a Caps,
    h: &'a Handle,
    target: &'a str,
    o: &'a Options,
    out_dir: &'a Path,
}

fn convert_one(c: &Ctx, idx: usize, input: &Path) -> Result<PathBuf, StudioError> {
    let Ctx { ff, caps, h, target, o, out_dir } = *c;
    let src = probe_with(ff, input)?;
    let key = if target == "same" { resolve_same(src.kind, &ext_of(input)) } else { target };
    let t = fmt(key).ok_or_else(|| StudioError::Validation(format!("unknown format '{key}'")))?;
    let stem = input.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let out = unique_path(out_dir, &stem, t.ext);
    let args = build_args(caps, input, &out, &src, t, o)?;
    let (start, len) = trim_secs(o);
    let total = if t.kind == Kind::Image { 0.0 } else { len.map(|l| l as f32).unwrap_or((src.duration - start.unwrap_or(0.0) as f32).max(0.0)) };
    let res = run_ffmpeg(ff, &args, total, h, idx);
    if res.is_err() {
        let _ = std::fs::remove_file(&out);
    }
    res?;
    if !out.is_file() {
        return Err(StudioError::Media("ffmpeg finished but wrote no file".into()));
    }
    Ok(out)
}

fn work(h: Arc<Handle>, ff: String, caps: Caps, files: Vec<PathBuf>, target: String, o: Options, out_dir: PathBuf) {
    let ctx = Ctx { ff: &ff, caps: &caps, h: &h, target: &target, o: &o, out_dir: &out_dir };
    for (idx, input) in files.iter().enumerate() {
        if h.cancel.load(Ordering::SeqCst) {
            set_item(&h, idx, |it| it.state = "cancelled".into());
            continue;
        }
        set_item(&h, idx, |it| it.state = "running".into());
        let t0 = std::time::Instant::now();
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| convert_one(&ctx, idx, input)))
            .unwrap_or_else(|_| Err(StudioError::Media("the conversion panicked".into())));
        let secs = t0.elapsed().as_secs_f32();
        set_item(&h, idx, |it| {
            it.secs = secs;
            match &res {
                Ok(p) => {
                    it.state = "done".into();
                    it.progress = 1.0;
                    it.out_bytes = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                    it.output = Some(p.to_string_lossy().into());
                }
                Err(_) if h.cancel.load(Ordering::SeqCst) => it.state = "cancelled".into(),
                Err(e) => {
                    it.state = "failed".into();
                    it.error = Some(e.to_string());
                }
            }
        });
    }
    let mut st = h.state.lock();
    st.state = if h.cancel.load(Ordering::SeqCst) { "cancelled".into() } else { "done".into() };
}

/// Queue a batch in CAStudio's queue (lane `convert`). Returns the job id at once; poll `status`.
pub fn start(req: Request) -> Result<String, StudioError> {
    start_with(&ffmpeg(), req)
}

fn items_for(files: &[String]) -> Result<(Vec<PathBuf>, Vec<ItemState>), StudioError> {
    let mut paths = vec![];
    let mut items = vec![];
    for f in files {
        let p = std::path::absolute(f)?;
        let meta = std::fs::metadata(&p).map_err(|_| StudioError::NotFound(f.clone()))?;
        if !meta.is_file() {
            return Err(StudioError::Validation(format!("{f} is not a file")));
        }
        let ext = ext_of(&p);
        let kind = if AUDIO_EXTS.contains(&ext.as_str()) { "audio" } else if IMAGE_EXTS.contains(&ext.as_str()) { "image" } else { "video" };
        items.push(ItemState {
            input: p.to_string_lossy().into(),
            name: p.file_name().map(|s| s.to_string_lossy().into()).unwrap_or_default(),
            kind: kind.into(),
            state: "queued".into(),
            progress: 0.0,
            output: None,
            in_bytes: meta.len(),
            out_bytes: 0,
            error: None,
            secs: 0.0,
        });
        paths.push(p);
    }
    Ok((paths, items))
}

pub fn start_with(ff: &str, req: Request) -> Result<String, StudioError> {
    if req.files.is_empty() {
        return Err(StudioError::Validation("no files to convert".into()));
    }
    if req.files.len() > MAX_FILES {
        return Err(StudioError::Validation(format!("at most {MAX_FILES} files per batch")));
    }
    let caps = Caps::load(ff)?;
    if req.target != "same" {
        let t = fmt(&req.target).ok_or_else(|| StudioError::Validation(format!("unknown format '{}'", req.target)))?;
        if let Some(why) = caps.missing(t) {
            return Err(StudioError::Media(format!("{} is not available: {why}", t.label)));
        }
    }
    let out_dir = match req.out_dir.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => std::path::absolute(d)?,
        None => default_out_dir(),
    };
    if out_dir.exists() && !out_dir.is_dir() {
        return Err(StudioError::Validation(format!("{} is not a folder", out_dir.display())));
    }
    std::fs::create_dir_all(&out_dir)?;
    let (paths, items) = items_for(&req.files)?;
    let n = items.len();
    let state = JobState { id: String::new(), state: "running".into(), out_dir: out_dir.to_string_lossy().into(), started_at: chrono::Utc::now().timestamp_millis(), items };
    let args = serde_json::json!({
        "ff": ff,
        "files": paths.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
        "target": req.target,
        "options": req.options,
        "out_dir": out_dir,
    });
    let title = format!("{n} file → {}", if req.target == "same" { "kompres".to_string() } else { req.target.to_uppercase() });
    let job = crate::queue::submit(crate::queue::NewJob::new("convert.batch", title, args).with_detail(serde_json::to_value(&state)?))?;
    Ok(job.id)
}

/// Called by the queue for `convert.batch`: converts the files one at a time, publishing per-file progress.
pub fn run_job(ctx: &crate::queue::JobCtx, a: &serde_json::Value) -> Result<serde_json::Value, StudioError> {
    let ff = a.get("ff").and_then(|v| v.as_str()).map(String::from).unwrap_or_else(ffmpeg);
    let files: Vec<String> = serde_json::from_value(a.get("files").cloned().unwrap_or_default())?;
    let target = a.get("target").and_then(|v| v.as_str()).unwrap_or("same").to_string();
    let o: Options = serde_json::from_value(a.get("options").cloned().unwrap_or_default()).unwrap_or_default();
    let out_dir = PathBuf::from(a.get("out_dir").and_then(|v| v.as_str()).map(String::from).unwrap_or_else(|| default_out_dir().to_string_lossy().into()));
    std::fs::create_dir_all(&out_dir)?;
    let caps = Caps::load(&ff)?;
    let (paths, items) = items_for(&files)?;
    let h = Arc::new(Handle {
        state: Mutex::new(JobState { id: ctx.id.clone(), state: "running".into(), out_dir: out_dir.to_string_lossy().into(), started_at: chrono::Utc::now().timestamp_millis(), items }),
        cancel: ctx.cancel_flag(),
        child: Mutex::new(None),
    });
    running().lock().insert(ctx.id.clone(), h.clone());
    let stop = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (h, stop, ctx) = (h.clone(), stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut last = String::new();
            loop {
                let finished = stop.load(Ordering::SeqCst);
                if h.cancel.load(Ordering::SeqCst)
                    && let Some(c) = h.child.lock().as_mut()
                {
                    let _ = c.kill();
                }
                let st = h.state.lock().clone();
                let now = serde_json::to_string(&st).unwrap_or_default();
                if now != last {
                    let n = st.items.len().max(1) as f64;
                    let p: f64 = st.items.iter().map(|i| if i.state == "running" { i.progress as f64 } else if i.state == "queued" { 0.0 } else { 1.0 }).sum::<f64>() / n;
                    let done = st.items.iter().filter(|i| i.state == "done").count();
                    ctx.progress(p, &format!("{done}/{} file", st.items.len()));
                    ctx.detail(&serde_json::to_value(&st).unwrap_or_default());
                    last = now;
                }
                if finished {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        })
    };
    work(h.clone(), ff, caps, paths, target, o, out_dir.clone());
    stop.store(true, Ordering::SeqCst);
    let _ = watcher.join();
    running().lock().remove(&ctx.id);
    let st = h.state.lock().clone();
    if h.cancel.load(Ordering::SeqCst) {
        return Err(StudioError::Media("cancelled".into()));
    }
    let done = st.items.iter().filter(|i| i.state == "done").count();
    let failed = st.items.iter().filter(|i| i.state == "failed").count();
    let outputs: Vec<String> = st.items.iter().filter_map(|i| i.output.clone()).collect();
    Ok(serde_json::json!({ "done": done, "failed": failed, "out_dir": st.out_dir, "outputs": outputs }))
}

/// Open a converted file, or a job's output folder, with the system's default app. Only paths a job produced.
pub fn open_path(path: &str) -> Result<(), StudioError> {
    let recent = crate::queue::list(&crate::queue::ListFilter { kind: Some("convert.batch".into()), limit: Some(200), ..Default::default() })?;
    let composed = crate::queue::list(&crate::queue::ListFilter { kind: Some("convert.compose".into()), state: Some("done".into()), limit: Some(200), ..Default::default() })?;
    let known = recent.iter().filter_map(|q| q.detail.clone().and_then(|d| serde_json::from_value::<JobState>(d).ok())).any(|st| {
        st.out_dir == path || st.items.iter().any(|i| i.output.as_deref() == Some(path))
    }) || composed.iter().any(|q| q.result.as_ref().and_then(|r| r["output"].as_str()) == Some(path));
    if !known {
        return Err(StudioError::Validation("not a file or folder produced by Convert Studio".into()));
    }
    if !Path::new(path).exists() {
        return Err(StudioError::NotFound(path.into()));
    }
    let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    Command::new(opener).arg(path).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workers() {
        crate::queue::start_workers();
    }

    fn caps_all() -> Caps {
        let enc = ["libmp3lame", "aac", "pcm_s16le", "pcm_s16be", "flac", "libvorbis", "libopus", "wmav2", "libx264", "libx265", "libvpx-vp9", "mpeg4", "gif", "mjpeg", "png", "libwebp", "libaom-av1", "bmp", "tiff"];
        Caps {
            encoders: enc.iter().map(|e| format!(" A....D {e}  desc\n")).collect(),
            muxers: " E avif   AVIF\n E ico   ICO\n".into(),
        }
    }

    fn info(kind: Kind, audio: bool, video: bool) -> MediaInfo {
        MediaInfo { path: "in".into(), name: "in".into(), kind, size: 1, duration: 10.0, width: 1920, height: 1080, has_audio: audio, has_video: video, codec_video: String::new(), codec_audio: String::new() }
    }

    fn args_for(key: &str, src: &MediaInfo, o: &Options) -> Result<Vec<String>, StudioError> {
        build_args(&caps_all(), Path::new("in.x"), Path::new("out.y"), src, fmt(key).unwrap(), o)
    }

    fn pair(a: &[String], flag: &str) -> Option<String> {
        a.iter().position(|x| x == flag).and_then(|i| a.get(i + 1).cloned())
    }

    #[test]
    fn parses_the_ffmpeg_banner() {
        let b = parse_banner(
            "Input #0, mov,mp4, from 'a.mp4':\n  Duration: 00:01:02.50, start: 0.0, bitrate: 900 kb/s\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 1280x720 [SAR 1:1 DAR 16:9], 30 fps\n  Stream #0:1[0x2](und): Audio: aac (LC) (mp4a / 0x6134706D), 44100 Hz, stereo, fltp\n",
        );
        assert!((b.duration - 62.5).abs() < 0.01);
        assert_eq!((b.width, b.height), (1280, 720));
        assert!(b.has_video && b.has_audio);
        assert_eq!(b.codec_video, "h264");
        assert_eq!(b.codec_audio, "aac");
    }

    #[test]
    fn a_cover_picture_is_not_a_video() {
        let b = parse_banner("Input #0, mp3, from 'a.mp3':\n  Duration: 00:03:00.00, bitrate: 192 kb/s\n  Stream #0:0: Audio: mp3, 44100 Hz, stereo, fltp, 192 kb/s\n  Stream #0:1: Video: mjpeg (Baseline), yuvj420p(pc, bt470bg/unknown/unknown), 500x500, 90k tbr (attached pic)\n");
        assert!(!b.has_video && b.has_audio);
        assert_eq!(classify("mp3", &b), Kind::Audio);
        assert_eq!(classify("mp4", &b), Kind::Audio, "an mp4 with sound only is audio");
        assert_eq!(classify("gif", &Banner { has_video: true, ..parse_banner("") }), Kind::Video, "a gif is an animation");
    }

    #[test]
    fn audio_targets_use_quality_and_overrides() {
        let src = info(Kind::Audio, true, false);
        let a = args_for("mp3", &src, &Options { quality: "small".into(), ..Default::default() }).unwrap();
        assert_eq!(pair(&a, "-b:a").as_deref(), Some("96k"));
        assert!(a.contains(&"-vn".to_string()));
        let a = args_for("mp3", &src, &Options { audio_bitrate: Some(128), mono: true, sample_rate: Some(22050), ..Default::default() }).unwrap();
        assert_eq!(pair(&a, "-b:a").as_deref(), Some("128k"));
        assert_eq!(pair(&a, "-ac").as_deref(), Some("1"));
        assert_eq!(pair(&a, "-ar").as_deref(), Some("22050"));
        let a = args_for("wav", &src, &Options::default()).unwrap();
        assert!(!a.contains(&"-b:a".to_string()), "wav has no bitrate");
        assert!(args_for("mp3", &info(Kind::Video, false, true), &Options::default()).is_err(), "a silent video has no audio to extract");
    }

    #[test]
    fn video_targets_scale_trim_and_keep_even_sides() {
        let src = info(Kind::Video, true, true);
        let o = Options { quality: "small".into(), max_size: Some(720), fps: Some(24), start: Some(5.0), end: Some(15.0), ..Default::default() };
        let a = args_for("mp4", &src, &o).unwrap();
        assert_eq!(pair(&a, "-ss").as_deref(), Some("5.000"));
        assert_eq!(pair(&a, "-t").as_deref(), Some("10.000"));
        assert_eq!(pair(&a, "-crf").as_deref(), Some("29"));
        let vf = pair(&a, "-vf").unwrap();
        assert!(vf.starts_with("scale=-2:min(720\\,ih),fps=24,scale=trunc(iw/2)*2"), "{vf}");
        assert_eq!(a.last().map(String::as_str), Some("out.y"));
        let a = args_for("mp4", &src, &Options { no_audio: true, ..Default::default() }).unwrap();
        assert!(!a.contains(&"0:a:0".to_string()));
        let a = args_for("webm", &src, &Options::default()).unwrap();
        assert_eq!(pair(&a, "-c:v").as_deref(), Some("libvpx-vp9"));
        assert_eq!(pair(&a, "-c:a").as_deref(), Some("libopus"));
        let a = args_for("gif", &src, &Options::default()).unwrap();
        assert!(pair(&a, "-vf").unwrap().contains("palettegen"));
        assert!(a.contains(&"-an".to_string()));
    }

    #[test]
    fn image_targets_resize_and_cap_icons() {
        let src = info(Kind::Image, false, true);
        let a = args_for("jpg", &src, &Options { quality: "high".into(), max_size: Some(1600), ..Default::default() }).unwrap();
        assert_eq!(pair(&a, "-q:v").as_deref(), Some("2"));
        assert!(pair(&a, "-vf").unwrap().contains("min(1600\\,iw)"));
        assert_eq!(pair(&a, "-frames:v").as_deref(), Some("1"));
        let a = args_for("ico", &src, &Options { max_size: Some(1000), ..Default::default() }).unwrap();
        assert!(pair(&a, "-vf").unwrap().contains("min(256\\,iw)"), "icons are at most 256 px");
        let a = args_for("webp", &src, &Options { strip_metadata: true, ..Default::default() }).unwrap();
        assert_eq!(pair(&a, "-map_metadata").as_deref(), Some("-1"));
        let video = info(Kind::Video, true, true);
        assert!(args_for("png", &video, &Options { start: Some(3.0), ..Default::default() }).is_ok(), "a frame can be taken from a video");
        assert!(args_for("mp4", &src, &Options::default()).is_err(), "a picture cannot become a video");
    }

    #[test]
    fn a_missing_encoder_is_reported_not_attempted() {
        let c = Caps { encoders: " A....D libmp3lame x\n".into(), muxers: String::new() };
        let t = fmt("mp4_h265").unwrap();
        assert!(c.missing(t).unwrap().contains("libx265"));
        assert!(c.missing(fmt("mp3").unwrap()).is_none());
        let err = build_args(&c, Path::new("a"), Path::new("b"), &info(Kind::Video, true, true), t, &Options::default());
        assert!(err.unwrap_err().to_string().contains("not available"));
    }

    #[test]
    fn same_means_compress_in_the_inputs_family() {
        assert_eq!(resolve_same(Kind::Audio, "wav"), "mp3");
        assert_eq!(resolve_same(Kind::Audio, "flac"), "flac");
        assert_eq!(resolve_same(Kind::Video, "mov"), "mp4");
        assert_eq!(resolve_same(Kind::Image, "jpeg"), "jpg");
        assert_eq!(resolve_same(Kind::Image, "bmp"), "png");
    }

    #[test]
    fn an_output_never_replaces_a_file() {
        let d = std::env::temp_dir().join(format!("castudio-convert-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(unique_path(&d, "song", "mp3"), d.join("song.mp3"));
        std::fs::write(d.join("song.mp3"), b"x").unwrap();
        assert_eq!(unique_path(&d, "song", "mp3"), d.join("song (2).mp3"));
        std::fs::write(d.join("song (2).mp3"), b"x").unwrap();
        assert_eq!(unique_path(&d, "song", "mp3"), d.join("song (3).mp3"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_batch_needs_files_and_a_known_format() {
        let req = |files: Vec<String>, target: &str| Request { files, target: target.into(), options: Options::default(), out_dir: None };
        assert!(start_with("definitely-not-ffmpeg", req(vec![], "mp3")).is_err());
        assert!(start_with("definitely-not-ffmpeg", req(vec!["a.wav".into()], "mp3")).is_err());
        assert!(open_path("C:\\Windows").is_err(), "only what a job produced can be opened");
        assert!(status("nope").is_err());
    }

    /// Cancel stops ffmpeg, leaves no half-written file and marks the rest of the batch cancelled.
    #[test]
    fn cancel_stops_a_running_conversion() {
        let ff = std::env::var("CASTUDIO_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        if !runs(&ff) {
            eprintln!("ffmpeg not found: skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("castudio-convert-cancel-{}", uuid::Uuid::new_v4()));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let long = dir.join("long.mkv");
        let st = command(&ff)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30:duration=90", "-c:v", "mpeg4", "-q:v", "3"])
            .arg(&long)
            .status()
            .unwrap();
        assert!(st.success());
        let d = doctor_with(&ff);
        if !d.formats.iter().any(|f| f.key == "webm" && f.available) {
            eprintln!("no VP9 here: skipped");
            return;
        }
        let files: Vec<String> = vec![long.to_string_lossy().into(), long.to_string_lossy().into()];
        workers();
        let id = start_with(&ff, Request { files, target: "webm".into(), options: Options { quality: "high".into(), ..Default::default() }, out_dir: Some(out.to_string_lossy().into()) }).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert_eq!(status(&id).unwrap().items[0].state, "running", "VP9 of 90 s should still be running after 1.5 s");
        cancel(&id).unwrap();
        let st = loop {
            let st = status(&id).unwrap();
            if st.state != "running" {
                break st;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        assert_eq!(st.state, "cancelled");
        assert!(st.items.iter().all(|i| i.state == "cancelled"), "{:?}", st.items.iter().map(|i| &i.state).collect::<Vec<_>>());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0, "a cancelled job leaves no partial file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real conversions with whatever ffmpeg this machine has: makes a tone, a clip and a picture, converts each to
    /// every format ffmpeg can write, and checks the results play back. Skipped when there is no ffmpeg.
    #[test]
    fn converts_real_media() {
        let ff = std::env::var("CASTUDIO_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        if !runs(&ff) {
            eprintln!("ffmpeg not found: skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("castudio-convert-e2e-{}", uuid::Uuid::new_v4()));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let make = |args: &[&str]| {
            let st = command(&ff).args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).status().unwrap();
            assert!(st.success(), "could not make the sample {args:?}");
        };
        let tone = dir.join("tone.wav");
        let clip = dir.join("clip.mp4");
        let pic = dir.join("pic.png");
        make(&["-f", "lavfi", "-i", "sine=frequency=440:duration=2", tone.to_str().unwrap()]);
        make(&["-f", "lavfi", "-i", "testsrc=size=321x241:rate=15:duration=2", "-f", "lavfi", "-i", "sine=frequency=330:duration=2", "-c:v", "mpeg4", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", clip.to_str().unwrap()]);
        make(&["-f", "lavfi", "-i", "testsrc=size=301x201:rate=1", "-frames:v", "1", pic.to_str().unwrap()]);

        let d = doctor_with(&ff);
        assert!(d.ok);
        let ok = |key: &str| d.formats.iter().any(|f| f.key == key && f.available);
        let mut cases: Vec<(PathBuf, &str)> = vec![];
        for k in ["mp3", "m4a", "wav", "flac", "ogg", "opus", "wma", "aiff"] {
            cases.push((tone.clone(), k));
        }
        for k in ["mp3", "wav"] {
            cases.push((clip.clone(), k)); // audio out of a video
        }
        for k in ["mp4", "mp4_h265", "mkv", "webm", "mov", "avi", "gif", "jpg"] {
            cases.push((clip.clone(), k)); // video to video, to a GIF, to a still
        }
        for k in ["jpg", "png", "webp", "avif", "bmp", "tiff", "ico"] {
            cases.push((pic.clone(), k));
        }
        let mut done = vec![];
        for (input, key) in cases {
            if !ok(key) {
                eprintln!("{key}: not available here ({})", d.formats.iter().find(|f| f.key == key).map(|f| f.reason.clone()).unwrap_or_default());
                continue;
            }
            workers();
            let id = start_with(&ff, Request { files: vec![input.to_string_lossy().into()], target: key.into(), options: Options { quality: "small".into(), max_size: Some(200), ..Default::default() }, out_dir: Some(out.to_string_lossy().into()) }).unwrap();
            let st = loop {
                let st = status(&id).unwrap();
                if st.state != "running" {
                    break st;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            };
            let it = &st.items[0];
            assert_eq!(it.state, "done", "{} -> {key}: {:?}", it.name, it.error);
            let o = PathBuf::from(it.output.clone().unwrap());
            assert!(it.out_bytes > 0, "{key}: empty output");
            let back = probe_with(&ff, &o).unwrap_or_else(|e| panic!("{key}: the output does not open: {e}"));
            match fmt(key).unwrap().kind {
                Kind::Image => assert!(back.width <= 200 && back.height <= 200 && back.width > 0, "{key}: {}x{}", back.width, back.height),
                _ if key == "mp3" || key == "wav" => assert!(back.has_audio && back.duration > 1.0, "{key}"),
                Kind::Video if key != "gif" => assert!(back.height <= 200 && back.height.is_multiple_of(2) && back.width.is_multiple_of(2), "{key}: {}x{}", back.width, back.height),
                _ => {}
            }
            done.push(key);
        }
        eprintln!("converted: {done:?}");
        assert!(done.contains(&"mp3") && done.contains(&"jpg") && done.contains(&"png"), "the basic formats must work: {done:?}");

        // compress in place keeps names apart: the second run must not replace the first output
        let again = |p: &PathBuf| {
            let id = start_with(&ff, Request { files: vec![p.to_string_lossy().into()], target: "same".into(), options: Options::default(), out_dir: Some(out.to_string_lossy().into()) }).unwrap();
            loop {
                let st = status(&id).unwrap();
                if st.state != "running" {
                    break st.items[0].clone();
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        };
        let (a, b) = (again(&tone), again(&tone));
        assert_eq!((a.state.as_str(), b.state.as_str()), ("done", "done"));
        assert_ne!(a.output, b.output);

        // a broken file fails alone and does not stop the batch
        let bad = dir.join("bad.mp3");
        std::fs::write(&bad, b"this is not audio").unwrap();
        let id = start_with(&ff, Request { files: vec![bad.to_string_lossy().into(), tone.to_string_lossy().into()], target: "mp3".into(), options: Options::default(), out_dir: Some(out.to_string_lossy().into()) }).unwrap();
        let st = loop {
            let st = status(&id).unwrap();
            if st.state != "running" {
                break st;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        assert_eq!(st.items[0].state, "failed");
        assert_eq!(st.items[1].state, "done");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
