//! Splash, ported from caframework: a small frameless, transparent window holding a rounded card
//! (frontend/static/splash.html) with the logo, name, tagline, version, a progress bar and the maker.
//! The main window starts hidden; it shows once the frontend says it is ready (`cmd_splash_ready`)
//! and the splash has been up for at least MIN, or after MAX whatever happens.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "splash";
const WIDTH: f64 = 440.0;
const HEIGHT: f64 = 300.0;
/// transparent room around the card for its CSS shadow, per side
const PAD: f64 = 28.0;
const MIN: Duration = Duration::from_millis(1400);
const MAX: Duration = Duration::from_millis(9000);

const TAGLINE: &str = "Autonomous Content Engineering Studio";
const BY: &str = "Cecep Azhar";
const ROLE: &str = "Founder, Fathforce Studio · 2027";

#[derive(Default)]
pub struct SplashState {
    created_at: Mutex<Option<Instant>>,
    shown_at: Mutex<Option<Instant>>,
    ready: AtomicBool,
    finished: AtomicBool,
}

impl SplashState {
    fn since_visible(&self) -> Duration {
        let at = self.shown_at.lock().ok().and_then(|g| *g).or_else(|| self.created_at.lock().ok().and_then(|g| *g));
        at.map(|t| t.elapsed()).unwrap_or_default()
    }
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Mobile has no secondary windows (and no maximize/always-on-top builder APIs): no splash.
#[cfg(mobile)]
pub fn create(_app: &tauri::App) -> bool {
    false
}

/// Make the splash window (hidden until its page has loaded) and start the min/max timer.
/// Returns false when it could not be made; the caller then shows the main window itself.
#[cfg(desktop)]
pub fn create(app: &tauri::App) -> bool {
    let handle = app.handle().clone();
    app.manage(SplashState::default());
    let query = [
        ("name", "CAStudio".to_string()),
        ("version", env!("CARGO_PKG_VERSION").to_string()),
        ("tagline", TAGLINE.into()),
        ("by", BY.into()),
        ("role", ROLE.into()),
        ("pad", (PAD as u32).to_string()),
    ]
    .iter()
    .map(|(k, v)| format!("{k}={}", encode(v)))
    .collect::<Vec<_>>()
    .join("&");
    let mut builder = WebviewWindowBuilder::new(&handle, LABEL, WebviewUrl::App(format!("splash.html?{query}").into()));
    // Webviews sharing a data folder must share browser arguments, or the second one fails to start.
    if let Some(args) = app.config().app.windows.first().and_then(|w| w.additional_browser_args.clone()) {
        builder = builder.additional_browser_args(&args);
    }
    let built = builder
        .title("CAStudio")
        .inner_size(WIDTH + PAD * 2.0, HEIGHT + PAD * 2.0)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .center()
        .visible(false)
        .build();
    if let Err(e) = built {
        eprintln!("splash: could not open the splash window: {e}");
        return false;
    }
    if let Ok(mut g) = handle.state::<SplashState>().created_at.lock() {
        *g = Some(Instant::now());
    }
    let timer = handle.clone();
    tauri::async_runtime::spawn(async move {
        let mut forced = false;
        loop {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let st = timer.state::<SplashState>();
            if st.finished.load(Ordering::SeqCst) {
                break;
            }
            let since = st.since_visible();
            // the page-load event never came: show it anyway
            if !forced && st.shown_at.lock().map(|g| g.is_none()).unwrap_or(false) && since > Duration::from_millis(1500) {
                forced = true;
                page_loaded(&timer);
            }
            if (st.ready.load(Ordering::SeqCst) && since >= MIN) || since >= MAX {
                finish(&timer);
                break;
            }
        }
    });
    true
}

/// splash.html finished loading: show the card (no blank flash before it).
pub fn page_loaded(app: &AppHandle) {
    let Some(win) = app.get_webview_window(LABEL) else { return };
    let st = app.state::<SplashState>();
    if let Ok(mut g) = st.shown_at.lock() {
        if g.is_some() {
            return;
        }
        *g = Some(Instant::now());
    }
    let _ = win.show();
}

/// The main window's frontend is ready to use.
pub fn ready(app: &AppHandle) {
    match app.try_state::<SplashState>() {
        Some(st) => st.ready.store(true, Ordering::SeqCst),
        None => show_main(app),
    }
}

/// Pass a boot step ("Memuat proyek…", 60) on to the card.
pub fn step(app: &AppHandle, text: &str, pct: Option<f64>) {
    let Some(win) = app.get_webview_window(LABEL) else { return };
    let text = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    let pct = pct.map_or("null".to_string(), |p| p.clamp(0.0, 100.0).to_string());
    let _ = win.eval(format!("window.cafSplash && window.cafSplash.step({text}, {pct});"));
}

pub fn show_main(app: &AppHandle) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.show();
        let _ = main.set_focus();
    }
}

fn finish(app: &AppHandle) {
    let st = app.state::<SplashState>();
    if st.finished.swap(true, Ordering::SeqCst) {
        return;
    }
    show_main(app);
    if let Some(win) = app.get_webview_window(LABEL) {
        let _ = win.eval("window.cafSplash && window.cafSplash.done();");
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(260)).await;
            let _ = win.close();
        });
    }
}
