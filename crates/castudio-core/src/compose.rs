//! Convert Studio, second half: media that changes family. Every job runs in the queue (`convert.compose`).
//!
//! * `slideshow`: pictures (optionally with a sound track) → MP4, each picture for N seconds, cut or cross-fade,
//!   fitted (contain, with bars) or filled (cover, cropped) to a frame size.
//! * `still`: one picture + one sound → MP4 (podcast cover, music upload), as long as the sound.
//! * `waveform`: a sound → MP4 with its moving waveform, over a colour or a picture.
//! * `frames`: a video → numbered pictures (PNG/JPG) every N seconds, in a new folder.
//!
//! Inputs are never changed; outputs never replace a file. A cancelled or failed job leaves no partial file.
use crate::api::{finish_or_wait, wants_wait, Tool};
use crate::convert::{self, MediaInfo};
use crate::error::StudioError;
use crate::queue::{self, JobCtx, NewJob};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Compose {
    /// slideshow | still | waveform | frames
    pub mode: String,
    /// pictures for slideshow / still, in order
    pub images: Vec<String>,
    /// a sound for slideshow (optional), still and waveform
    pub audio: Option<String>,
    /// the video for frames
    pub video: Option<String>,
    /// frame size "WxH" (default 1920x1080; 1080x1920 for vertical, 1080x1080 square)
    pub size: String,
    /// seconds per picture (slideshow, default 3); seconds between frames (frames, default 1)
    pub seconds: Option<f64>,
    /// slideshow: stretch the pictures over the whole sound track instead of `seconds`
    pub fit_to_audio: bool,
    /// slideshow: cross-fade seconds between pictures (0 = cut)
    pub transition: Option<f64>,
    /// contain (bars, nothing cut) | cover (fill, edges cropped)
    pub fit: String,
    /// background / bars / waveform colour, "#rrggbb"
    pub color: String,
    pub background: String,
    pub fps: Option<u32>,
    /// frames: png | jpg
    pub format: String,
    /// frames: at most this many pictures (default 500)
    pub max_frames: Option<u32>,
    pub out_dir: Option<String>,
    /// output file name without extension (default from the first input)
    pub name: Option<String>,
}

fn size_of(s: &str) -> Result<(u32, u32), StudioError> {
    let s = if s.trim().is_empty() { "1920x1080" } else { s.trim() };
    let (w, h) = s.split_once(['x', 'X']).ok_or_else(|| StudioError::Validation(format!("size '{s}' is not WxH")))?;
    let (w, h): (u32, u32) = (w.trim().parse().map_err(|_| StudioError::Validation(format!("width in '{s}'")))?, h.trim().parse().map_err(|_| StudioError::Validation(format!("height in '{s}'")))?);
    if !(16..=4096).contains(&w) || !(16..=4096).contains(&h) {
        return Err(StudioError::Validation("frame size must be 16..4096 per side".into()));
    }
    // H.264 wants even sides
    Ok((w / 2 * 2, h / 2 * 2))
}

fn color_of(c: &str, default: &str) -> Result<String, StudioError> {
    let c = if c.trim().is_empty() { default } else { c.trim() };
    let hex = c.trim_start_matches('#').trim_start_matches("0x");
    if hex.len() != 6 || !hex.chars().all(|x| x.is_ascii_hexdigit()) {
        return Err(StudioError::Validation(format!("colour '{c}' is not #rrggbb")));
    }
    Ok(format!("0x{}", hex.to_lowercase()))
}

fn existing(p: &str, what: &str) -> Result<PathBuf, StudioError> {
    let path = std::path::absolute(p)?;
    if !path.is_file() {
        return Err(StudioError::NotFound(format!("{what}: {p}")));
    }
    Ok(path)
}

fn check_ext(p: &Path, allowed: &[&str], what: &str) -> Result<(), StudioError> {
    let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !allowed.contains(&e.as_str()) {
        return Err(StudioError::Validation(format!("{} is not {what}", p.display())));
    }
    Ok(())
}

fn out_dir(c: &Compose) -> Result<PathBuf, StudioError> {
    let d = match c.out_dir.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => std::path::absolute(d)?,
        None => convert::default_out_dir(),
    };
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "media".into())
}

fn unique(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    p
}

fn probe(ff: &str, p: &Path) -> Result<MediaInfo, StudioError> {
    convert::probe_with(ff, p)
}

/// The fit filter for one picture into WxH.
fn fit_filter(fit: &str, w: u32, h: u32, bg: &str, fps: u32) -> String {
    if fit == "cover" {
        format!("scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},setsar=1,fps={fps},format=yuv420p")
    } else {
        format!("scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color={bg},setsar=1,fps={fps},format=yuv420p")
    }
}

/// Validate and plan a job: the ffmpeg arguments, the output, and how many seconds it writes (for progress).
pub struct Plan {
    pub args: Vec<String>,
    pub output: PathBuf,
    /// a folder of frames instead of one file
    pub output_is_dir: bool,
    pub seconds: f64,
}

pub fn plan(ff: &str, c: &Compose) -> Result<Plan, StudioError> {
    let s = |x: &str| x.to_string();
    let dir = out_dir(c)?;
    let fps = c.fps.unwrap_or(30).clamp(1, 60);
    let vcodec = crate::shorts::kit::video_codec(ff);
    match c.mode.as_str() {
        "slideshow" => {
            if c.images.is_empty() {
                return Err(StudioError::Validation("a slideshow needs at least one picture".into()));
            }
            if c.images.len() > 300 {
                return Err(StudioError::Validation("at most 300 pictures".into()));
            }
            let imgs: Vec<PathBuf> = c.images.iter().map(|i| existing(i, "picture")).collect::<Result<_, _>>()?;
            for i in &imgs {
                check_ext(i, convert::IMAGE_EXTS, "a picture")?;
            }
            let (w, h) = size_of(&c.size)?;
            let bg = color_of(&c.background, "#000000")?;
            let audio = c.audio.as_deref().filter(|a| !a.trim().is_empty()).map(|a| existing(a, "sound")).transpose()?;
            if let Some(a) = &audio {
                check_ext(a, convert::AUDIO_EXTS, "a sound")?;
            }
            let n = imgs.len() as f64;
            let tr = c.transition.unwrap_or(0.0).clamp(0.0, 3.0);
            let per = match (&audio, c.fit_to_audio) {
                (Some(a), true) => {
                    let d = probe(ff, a)?.duration as f64;
                    if d <= 0.0 {
                        return Err(StudioError::Media("cannot read the sound's length".into()));
                    }
                    // total = n*per - (n-1)*tr
                    ((d + (n - 1.0) * tr) / n).max(0.5)
                }
                _ => c.seconds.unwrap_or(3.0).clamp(0.3, 600.0),
            };
            let tr = tr.min(per / 2.0);
            let total = n * per - (n - 1.0) * tr;
            let mut args = vec![s("-hide_banner"), s("-y")];
            for i in &imgs {
                args.extend([s("-loop"), s("1"), s("-t"), format!("{per:.3}"), s("-i"), i.to_string_lossy().into()]);
            }
            if let Some(a) = &audio {
                args.extend([s("-i"), a.to_string_lossy().into()]);
            }
            let fitf = fit_filter(&c.fit, w, h, &bg, fps);
            let mut graph: Vec<String> = (0..imgs.len()).map(|k| format!("[{k}:v]{fitf}[p{k}]")).collect();
            let last = if imgs.len() == 1 {
                "p0".to_string()
            } else if tr > 0.0 {
                let mut prev = "p0".to_string();
                for k in 1..imgs.len() {
                    let off = k as f64 * (per - tr);
                    let out = format!("x{k}");
                    graph.push(format!("[{prev}][p{k}]xfade=transition=fade:duration={tr:.3}:offset={off:.3}[{out}]"));
                    prev = out;
                }
                prev
            } else {
                let ins: String = (0..imgs.len()).map(|k| format!("[p{k}]")).collect();
                graph.push(format!("{ins}concat=n={}:v=1:a=0[cat]", imgs.len()));
                "cat".to_string()
            };
            args.extend([s("-filter_complex"), graph.join(";"), s("-map"), format!("[{last}]")]);
            if audio.is_some() {
                args.extend([s("-map"), format!("{}:a", imgs.len()), s("-c:a"), s("aac"), s("-b:a"), s("192k"), s("-af"), format!("afade=t=out:st={:.3}:d=1", (total - 1.0).max(0.0))]);
            }
            args.extend(vcodec);
            args.extend([s("-r"), fps.to_string(), s("-t"), format!("{total:.3}"), s("-movflags"), s("+faststart")]);
            let name = c.name.clone().unwrap_or_else(|| format!("{}-slideshow", stem(&imgs[0])));
            let out = unique(&dir, &name, "mp4");
            args.push(out.to_string_lossy().into());
            Ok(Plan { args, output: out, output_is_dir: false, seconds: total })
        }
        "still" => {
            let img = existing(c.images.first().ok_or_else(|| StudioError::Validation("still needs a picture".into()))?, "picture")?;
            check_ext(&img, convert::IMAGE_EXTS, "a picture")?;
            let audio = existing(c.audio.as_deref().ok_or_else(|| StudioError::Validation("still needs a sound".into()))?, "sound")?;
            check_ext(&audio, convert::AUDIO_EXTS, "a sound")?;
            let d = probe(ff, &audio)?.duration as f64;
            let (w, h) = size_of(if c.size.trim().is_empty() { "1920x1080" } else { &c.size })?;
            let bg = color_of(&c.background, "#000000")?;
            let mut args = vec![s("-hide_banner"), s("-y"), s("-loop"), s("1"), s("-framerate"), s("2"), s("-i"), img.to_string_lossy().into(), s("-i"), audio.to_string_lossy().into()];
            args.extend([s("-vf"), fit_filter(&c.fit, w, h, &bg, 2), s("-map"), s("0:v"), s("-map"), s("1:a")]);
            args.extend(vcodec);
            args.extend([s("-tune"), s("stillimage"), s("-c:a"), s("aac"), s("-b:a"), s("192k"), s("-shortest"), s("-movflags"), s("+faststart")]);
            // libx264's -tune only exists for libx264
            if !args.iter().any(|a| a == "libx264") {
                let i = args.iter().position(|a| a == "-tune").expect("tune");
                args.drain(i..i + 2);
            }
            let name = c.name.clone().unwrap_or_else(|| format!("{}-video", stem(&audio)));
            let out = unique(&dir, &name, "mp4");
            args.push(out.to_string_lossy().into());
            Ok(Plan { args, output: out, output_is_dir: false, seconds: d })
        }
        "waveform" => {
            let audio = existing(c.audio.as_deref().ok_or_else(|| StudioError::Validation("waveform needs a sound".into()))?, "sound")?;
            check_ext(&audio, convert::AUDIO_EXTS, "a sound")?;
            let d = probe(ff, &audio)?.duration as f64;
            let (w, h) = size_of(if c.size.trim().is_empty() { "1080x1080" } else { &c.size })?;
            let wave = color_of(&c.color, "#8b5cf6")?;
            let bg = color_of(&c.background, "#0a0a0c")?;
            let wh = (h / 3).max(16) / 2 * 2;
            let mut args = vec![s("-hide_banner"), s("-y"), s("-i"), audio.to_string_lossy().into()];
            let picture = c.images.first().filter(|p| !p.trim().is_empty()).map(|p| existing(p, "picture")).transpose()?;
            let graph = match &picture {
                Some(p) => {
                    check_ext(p, convert::IMAGE_EXTS, "a picture")?;
                    args.extend([s("-loop"), s("1"), s("-i"), p.to_string_lossy().into()]);
                    format!(
                        "[1:v]{}[bg];[0:a]showwaves=s={w}x{wh}:mode=cline:rate={fps}:colors={wave},format=yuva420p[wv];[bg][wv]overlay=0:(H-h)/2:shortest=1,format=yuv420p[v]",
                        fit_filter("cover", w, h, &bg, fps).replace(",format=yuv420p", "")
                    )
                }
                None => format!("color=c={bg}:s={w}x{h}:r={fps}[bg];[0:a]showwaves=s={w}x{wh}:mode=cline:rate={fps}:colors={wave},format=yuva420p[wv];[bg][wv]overlay=0:(H-h)/2:shortest=1,format=yuv420p[v]"),
            };
            args.extend([s("-filter_complex"), graph, s("-map"), s("[v]"), s("-map"), s("0:a")]);
            args.extend(vcodec);
            args.extend([s("-c:a"), s("aac"), s("-b:a"), s("192k"), s("-t"), format!("{d:.3}"), s("-movflags"), s("+faststart")]);
            let name = c.name.clone().unwrap_or_else(|| format!("{}-waveform", stem(&audio)));
            let out = unique(&dir, &name, "mp4");
            args.push(out.to_string_lossy().into());
            Ok(Plan { args, output: out, output_is_dir: false, seconds: d })
        }
        "frames" => {
            let video = existing(c.video.as_deref().or(c.images.first().map(String::as_str)).ok_or_else(|| StudioError::Validation("frames needs a video".into()))?, "video")?;
            check_ext(&video, convert::VIDEO_EXTS, "a video")?;
            let info = probe(ff, &video)?;
            if !info.has_video {
                return Err(StudioError::Validation("this file has no picture".into()));
            }
            let every = c.seconds.unwrap_or(1.0).clamp(0.04, 3600.0);
            let max = c.max_frames.unwrap_or(500).clamp(1, 10_000);
            let ext = if c.format == "jpg" || c.format == "jpeg" { "jpg" } else { "png" };
            let name = c.name.clone().unwrap_or_else(|| format!("{}-frames", stem(&video)));
            let mut folder = dir.join(&name);
            let mut n = 2;
            while folder.exists() {
                folder = dir.join(format!("{name} ({n})"));
                n += 1;
            }
            let mut args = vec![s("-hide_banner"), s("-y"), s("-i"), video.to_string_lossy().into(), s("-vf"), format!("fps=1/{every:.4}"), s("-frames:v"), max.to_string()];
            if ext == "jpg" {
                args.extend([s("-q:v"), s("2")]);
            }
            args.push(folder.join(format!("frame_%04d.{ext}")).to_string_lossy().into());
            Ok(Plan { args, output: folder, output_is_dir: true, seconds: info.duration as f64 })
        }
        m => Err(StudioError::Validation(format!("unknown compose mode '{m}' (slideshow, still, waveform, frames)"))),
    }
}

fn cmd(ff: &str) -> Command {
    let mut c = Command::new(ff);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c
}

/// Run a plan with progress and cancellation. Removes the output when it fails or is cancelled.
pub fn run(ctx: &JobCtx, ff: &str, p: &Plan) -> Result<Value, StudioError> {
    if p.output_is_dir {
        std::fs::create_dir_all(&p.output)?;
    }
    let mut args = p.args.clone();
    let last = args.pop().expect("output");
    args.extend(["-progress".into(), "pipe:1".into(), "-nostats".into(), last]);
    let mut child = cmd(ff).args(&args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| StudioError::Media(format!("cannot run ffmpeg ({ff}): {e}")))?;
    let stderr = child.stderr.take();
    let errs = std::thread::spawn(move || {
        let mut t = String::new();
        if let Some(mut e) = stderr {
            let _ = e.read_to_string(&mut t);
        }
        t
    });
    let child = std::sync::Arc::new(parking_lot::Mutex::new(child));
    let watcher_done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watcher = {
        let (child, done, flag) = (child.clone(), watcher_done.clone(), ctx.cancel_flag());
        std::thread::spawn(move || {
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                if flag.load(std::sync::atomic::Ordering::SeqCst) {
                    let _ = child.lock().kill();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        })
    };
    let stdout = child.lock().stdout.take();
    if let Some(o) = stdout {
        for line in BufReader::new(o).lines().map_while(Result::ok) {
            if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<i64>().ok())
                && p.seconds > 0.0
            {
                ctx.progress((us as f64 / 1e6 / p.seconds).clamp(0.0, 0.99), "");
            }
        }
    }
    let status = child.lock().wait();
    watcher_done.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = watcher.join();
    let text = errs.join().unwrap_or_default();
    let clean = || {
        if p.output_is_dir {
            let _ = std::fs::remove_dir_all(&p.output);
        } else {
            let _ = std::fs::remove_file(&p.output);
        }
    };
    if ctx.is_cancelled() {
        clean();
        return Err(StudioError::Media("cancelled".into()));
    }
    match status {
        Ok(st) if st.success() => {}
        _ => {
            clean();
            let tail: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
            return Err(StudioError::Media(if tail.is_empty() { "ffmpeg failed".into() } else { tail.join(" | ") }));
        }
    }
    if p.output_is_dir {
        let mut files: Vec<String> = std::fs::read_dir(&p.output)?.flatten().map(|e| e.path().to_string_lossy().to_string()).collect();
        files.sort();
        if files.is_empty() {
            clean();
            return Err(StudioError::Media("no frames were written".into()));
        }
        return Ok(json!({ "output": p.output, "frames": files.len(), "first": files.first(), "last": files.last() }));
    }
    let bytes = std::fs::metadata(&p.output).map(|m| m.len()).unwrap_or(0);
    if bytes == 0 {
        clean();
        return Err(StudioError::Media("ffmpeg finished but wrote nothing".into()));
    }
    let info = probe(ff, &p.output).ok();
    Ok(json!({ "output": p.output, "bytes": bytes, "duration": info.as_ref().map(|i| i.duration), "width": info.as_ref().map(|i| i.width), "height": info.as_ref().map(|i| i.height), "has_audio": info.as_ref().map(|i| i.has_audio) }))
}

/// Called by the queue for `convert.compose`.
pub fn run_job(ctx: &JobCtx, a: &Value) -> Result<Value, StudioError> {
    let ff = a.get("ff").and_then(|v| v.as_str()).map(String::from).unwrap_or_else(convert::ffmpeg);
    let c: Compose = serde_json::from_value(a.get("compose").cloned().unwrap_or_default())?;
    let p = plan(&ff, &c)?;
    run(ctx, &ff, &p)
}

/// Validate now (so mistakes come back at once), then queue the job.
pub fn start(c: &Compose, ff: Option<&str>) -> Result<queue::QueueJob, StudioError> {
    let ff = ff.map(String::from).unwrap_or_else(convert::ffmpeg);
    let p = plan(&ff, c)?;
    let label = match c.mode.as_str() {
        "slideshow" => format!("Slideshow {} gambar", c.images.len()),
        "still" => "Gambar + audio → video".into(),
        "waveform" => "Waveform → video".into(),
        _ => "Video → gambar".into(),
    };
    queue::submit(NewJob::new("convert.compose", format!("{label} · {}", p.output.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()), json!({ "ff": ff, "compose": c })))
}

pub fn tool() -> Tool {
    Tool {
        name: "convert_compose".into(),
        description: "Make media of another family (a queue job in lane 'convert'): mode slideshow (images → MP4, seconds per picture or fit_to_audio, transition cross-fade seconds, optional audio track), still (one image + audio → MP4 as long as the audio), waveform (audio → MP4 with its moving waveform over a colour or an image), frames (video → numbered PNG/JPG every `seconds`, into a new folder). size WxH (1920x1080, 1080x1920 vertical, 1080x1080 square), fit contain|cover, color/background #rrggbb. Inputs are never changed; outputs never replace a file.".into(),
        schema: json!({ "type": "object", "properties": {
            "mode": { "type": "string", "enum": ["slideshow", "still", "waveform", "frames"] },
            "images": { "type": "array", "items": { "type": "string" } }, "audio": { "type": "string" }, "video": { "type": "string" },
            "size": { "type": "string" }, "seconds": { "type": "number" }, "fit_to_audio": { "type": "boolean" }, "transition": { "type": "number" },
            "fit": { "type": "string", "enum": ["contain", "cover"] }, "color": { "type": "string" }, "background": { "type": "string" },
            "fps": { "type": "integer" }, "format": { "type": "string", "enum": ["png", "jpg"] }, "max_frames": { "type": "integer" },
            "out_dir": { "type": "string" }, "name": { "type": "string" }, "wait": crate::api::wait_prop()
        }, "required": ["mode"] }),
        studio: "convert",
    }
}

pub fn call(a: &Value) -> Result<Value, StudioError> {
    let c: Compose = serde_json::from_value(a.clone())?;
    let j = start(&c, None)?;
    if wants_wait(a) {
        return finish_or_wait(&j.id, a);
    }
    finish_or_wait(&j.id, &json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ff() -> Option<String> {
        let f = std::env::var("CASTUDIO_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
        cmd(&f).arg("-version").output().ok().filter(|o| o.status.success()).map(|_| f)
    }

    fn make(ff: &str, args: &[&str]) {
        let st = cmd(ff).args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).status().unwrap();
        assert!(st.success(), "sample {args:?}");
    }

    #[test]
    fn plans_reject_bad_input() {
        let ff = "ffmpeg";
        assert!(plan(ff, &Compose { mode: "slideshow".into(), ..Default::default() }).is_err());
        assert!(plan(ff, &Compose { mode: "nope".into(), ..Default::default() }).is_err());
        assert!(size_of("1080x1920").is_ok() && size_of("1081x1921").unwrap() == (1080, 1920));
        assert!(size_of("big").is_err() && size_of("10x10").is_err());
        assert_eq!(color_of("#8B5CF6", "#000000").unwrap(), "0x8b5cf6");
        assert!(color_of("red", "#000000").is_err());
    }

    /// Real ffmpeg: all four modes produce playable output with the expected length and size. Skipped without ffmpeg.
    #[test]
    fn composes_real_media() {
        let Some(ff) = ff() else {
            eprintln!("ffmpeg not found: skipped");
            return;
        };
        let dir = std::env::temp_dir().join(format!("castudio-compose-{}", uuid::Uuid::new_v4()));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().to_string();
        make(&ff, &["-f", "lavfi", "-i", "testsrc=size=640x480:rate=1", "-frames:v", "1", &p("a.png")]);
        make(&ff, &["-f", "lavfi", "-i", "testsrc2=size=300x600:rate=1", "-frames:v", "1", &p("b.jpg")]);
        make(&ff, &["-f", "lavfi", "-i", "sine=frequency=440:duration=4", &p("t.mp3")]);
        make(&ff, &["-f", "lavfi", "-i", "testsrc=size=320x240:rate=10:duration=3", "-c:v", "mpeg4", &p("v.mp4")]);
        let o = Some(out.to_string_lossy().to_string());
        let ctx = JobCtx::detached();
        // slideshow with cross-fade and audio fitted: 2 pictures over a 4 s track
        let c = Compose { mode: "slideshow".into(), images: vec![p("a.png"), p("b.jpg")], audio: Some(p("t.mp3")), fit_to_audio: true, transition: Some(0.5), size: "1080x1920".into(), out_dir: o.clone(), ..Default::default() };
        let r = run(&ctx, &ff, &plan(&ff, &c).unwrap()).unwrap();
        assert_eq!((r["width"].as_u64(), r["height"].as_u64()), (Some(1080), Some(1920)), "{r}");
        assert!((r["duration"].as_f64().unwrap() - 4.0).abs() < 0.4, "{r}");
        assert_eq!(r["has_audio"], true);
        // slideshow without audio, cut, cover
        let c = Compose { mode: "slideshow".into(), images: vec![p("a.png"), p("b.jpg"), p("a.png")], seconds: Some(1.0), fit: "cover".into(), size: "1080x1080".into(), out_dir: o.clone(), ..Default::default() };
        let r = run(&ctx, &ff, &plan(&ff, &c).unwrap()).unwrap();
        assert!((r["duration"].as_f64().unwrap() - 3.0).abs() < 0.4, "{r}");
        assert_eq!(r["has_audio"], false);
        // still + audio
        let c = Compose { mode: "still".into(), images: vec![p("b.jpg")], audio: Some(p("t.mp3")), out_dir: o.clone(), ..Default::default() };
        let r = run(&ctx, &ff, &plan(&ff, &c).unwrap()).unwrap();
        assert!((r["duration"].as_f64().unwrap() - 4.0).abs() < 0.6, "{r}");
        assert_eq!(r["has_audio"], true);
        // waveform over a picture and over a colour
        for imgs in [vec![], vec![p("a.png")]] {
            let c = Compose { mode: "waveform".into(), audio: Some(p("t.mp3")), images: imgs, size: "640x360".into(), out_dir: o.clone(), ..Default::default() };
            let r = run(&ctx, &ff, &plan(&ff, &c).unwrap()).unwrap();
            assert_eq!((r["width"].as_u64(), r["height"].as_u64()), (Some(640), Some(360)), "{r}");
            assert!((r["duration"].as_f64().unwrap() - 4.0).abs() < 0.5, "{r}");
        }
        // frames every 1 s from a 3 s video
        let c = Compose { mode: "frames".into(), video: Some(p("v.mp4")), seconds: Some(1.0), format: "jpg".into(), out_dir: o.clone(), ..Default::default() };
        let r = run(&ctx, &ff, &plan(&ff, &c).unwrap()).unwrap();
        assert!((2..=4).contains(&r["frames"].as_u64().unwrap()), "{r}");
        // outputs never replace: the same slideshow twice gives two files
        let c = Compose { mode: "still".into(), images: vec![p("b.jpg")], audio: Some(p("t.mp3")), out_dir: o.clone(), name: Some("same".into()), ..Default::default() };
        let a = run(&ctx, &ff, &plan(&ff, &c).unwrap()).unwrap();
        let b = run(&ctx, &ff, &plan(&ff, &c).unwrap()).unwrap();
        assert_ne!(a["output"], b["output"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
