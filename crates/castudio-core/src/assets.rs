//! Asset Library: CAForge's shared asset folder (`CAAssets`) inside CAStudio.
//!
//! * Reads, never writes, the catalog (`visual/**/*.csv`, `audio/**/*.csv`, first column `id`), the final gallery
//!   (`<media>/files/<sub>/<id>[_<variant>].<ext>`) and app sound manifests (`audio/apps/<app>/*/manifest.json`,
//!   `items[].catalog_id` → `file`). `forge.db` is not needed.
//! * The folder is found from the setting `assets_root`, then CAForge's own settings (`catalog_root`), then a
//!   `CAAssets` folder at the root of any drive.
//! * The index is cached in CAStudio's data folder, so assets stay listed (marked "not mounted") while the disk is
//!   unplugged; anything that needs the file says so.
//! * Every use is recorded as `forge:<id>[/<variant>]` + SHA-256 (`asset_uses`), so a published short, deck or book
//!   can be traced back to its assets and their licence source.
//! * CAStudio's own results go back to CAForge through `CAAssets/inbox/castudio/` (`manifest.json` + files), which
//!   CAForge imports; CAStudio never edits the catalog or `forge.db`.
use crate::api::Tool;
use crate::db::get_connection;
use crate::error::StudioError;
use crate::prefs::{get_setting, save_setting};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub const ASSET_FOLDER: &str = "CAAssets";
const MEDIA: [&str; 2] = ["visual", "audio"];
const IMAGE_EXTS: [&str; 7] = ["png", "jpg", "jpeg", "webp", "gif", "svg", "avif"];
const AUDIO_EXTS: [&str; 7] = ["mp3", "wav", "ogg", "opus", "flac", "m4a", "aac"];

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ───────────────────────────── where ─────────────────────────────

fn caforge_settings_path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        directories::BaseDirs::new().map(|b| b.home_dir().join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().join(".config")))
    }?;
    Some(base.join("com.fathforce.caforge").join("settings.json"))
}

/// The catalog folder CAForge is set to, if CAForge is installed and configured.
pub fn caforge_catalog_root() -> Option<PathBuf> {
    let s = std::fs::read_to_string(caforge_settings_path()?).ok()?;
    let v: Value = serde_json::from_str(&s).ok()?;
    v.get("catalog_root").and_then(|r| r.as_str()).filter(|r| !r.trim().is_empty()).map(PathBuf::from)
}

fn disk_roots() -> Vec<PathBuf> {
    if cfg!(windows) {
        return ('C'..='Z').map(|l| PathBuf::from(format!("{l}:\\"))).filter(|p| p.exists()).collect();
    }
    let user = std::env::var("USER").unwrap_or_default();
    let mut out = vec![];
    for parent in [format!("/media/{user}"), format!("/run/media/{user}"), "/media".into(), "/mnt".into(), "/Volumes".into()] {
        if let Ok(rd) = std::fs::read_dir(parent) {
            out.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
        }
    }
    out
}

fn looks_like_catalog(p: &Path) -> bool {
    p.join("visual").is_dir() || p.join("audio").is_dir()
}

#[derive(Debug, Clone, Serialize)]
pub struct Located {
    /// the folder, when one is known (even if it is not mounted now)
    pub root: Option<String>,
    pub mounted: bool,
    /// setting | caforge | scan | cache
    pub from: String,
}

/// Where the asset folder is. Order: setting `assets_root`, CAForge's `catalog_root`, a `CAAssets` folder on any drive,
/// the folder the cached index was built from.
pub fn locate() -> Located {
    if let Some(r) = get_setting("assets_root").ok().flatten().filter(|r| !r.trim().is_empty()) {
        let p = PathBuf::from(r.trim());
        return Located { mounted: looks_like_catalog(&p), root: Some(p.to_string_lossy().into()), from: "setting".into() };
    }
    if let Some(p) = caforge_catalog_root() {
        if looks_like_catalog(&p) {
            return Located { root: Some(p.to_string_lossy().into()), mounted: true, from: "caforge".into() };
        }
        // CAForge's folder is on a disk that is not plugged in: maybe the folder is on another drive letter now
        if let Some(found) = disk_roots().into_iter().map(|d| d.join(ASSET_FOLDER)).find(|p| looks_like_catalog(p)) {
            return Located { root: Some(found.to_string_lossy().into()), mounted: true, from: "scan".into() };
        }
        return Located { root: Some(p.to_string_lossy().into()), mounted: false, from: "caforge".into() };
    }
    if let Some(found) = disk_roots().into_iter().map(|d| d.join(ASSET_FOLDER)).find(|p| looks_like_catalog(p)) {
        return Located { root: Some(found.to_string_lossy().into()), mounted: true, from: "scan".into() };
    }
    match load_cache() {
        Some(c) => Located { mounted: looks_like_catalog(Path::new(&c.root)), root: Some(c.root), from: "cache".into() },
        None => Located { root: None, mounted: false, from: "none".into() },
    }
}

// ───────────────────────────── index ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AssetFile {
    /// path relative to the asset folder, with forward slashes
    pub rel: String,
    /// "" for the main file, else the variant (east, idle, ...)
    pub variant: String,
    pub ext: String,
    pub bytes: u64,
    /// final (gallery `<media>/files/`), app (a shipped app's sound, from its payload list) or take (a source take in
    /// `<media>/src/<id>/`, not final yet)
    pub origin: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Asset {
    pub id: String,
    /// visual | audio
    pub media: String,
    pub kind: String,
    pub group: String,
    pub name_en: String,
    pub name_id: String,
    /// the catalog file it is listed in
    pub csv: String,
    pub status: String,
    pub source: String,
    pub used_by: Vec<String>,
    pub prompt: String,
    pub notes: String,
    /// visual: `spec`; audio: duration_s / loop
    pub spec: String,
    pub files: Vec<AssetFile>,
    /// has at least one file (gallery or app manifest)
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Index {
    pub root: String,
    pub built_at: i64,
    pub assets: Vec<Asset>,
    pub csv_files: usize,
    pub warnings: Vec<String>,
}

fn cache_path() -> PathBuf {
    crate::paths::data_dir().join("assets-index.json")
}

fn load_cache() -> Option<Index> {
    std::fs::read_to_string(cache_path()).ok().and_then(|s| serde_json::from_str(&s).ok())
}

fn rel_of(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            walk(&p, out, depth + 1);
        } else {
            out.push(p);
        }
    }
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Build the index from the folder (reads every catalog CSV, the galleries and app manifests).
pub fn build_index(root: &Path) -> Result<Index, StudioError> {
    if !looks_like_catalog(root) {
        return Err(StudioError::NotFound(format!("no asset catalog at {} (needs visual/ or audio/)", root.display())));
    }
    let mut idx = Index { root: root.to_string_lossy().into(), built_at: now(), ..Default::default() };
    let mut assets: Vec<Asset> = vec![];
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for media in MEDIA {
        let mut paths = vec![];
        walk(&root.join(media), &mut paths, 0);
        paths.sort();
        for p in paths.iter().filter(|p| ext_of(p) == "csv") {
            let rel = rel_of(root, p);
            if rel.contains("/files/") {
                continue;
            }
            let mut rdr = match csv::ReaderBuilder::new().flexible(true).from_path(p) {
                Ok(r) => r,
                Err(e) => {
                    idx.warnings.push(format!("{rel}: {e}"));
                    continue;
                }
            };
            let headers: Vec<String> = match rdr.headers() {
                Ok(h) => h.iter().map(|x| x.trim_start_matches('\u{feff}').to_string()).collect(),
                Err(_) => continue,
            };
            if headers.first().map(String::as_str) != Some("id") {
                continue;
            }
            idx.csv_files += 1;
            for rec in rdr.records().flatten() {
                let get = |k: &str| headers.iter().position(|h| h == k).and_then(|i| rec.get(i)).unwrap_or("").trim().to_string();
                let id = get("id");
                if id.is_empty() {
                    continue;
                }
                if by_id.contains_key(&id) {
                    idx.warnings.push(format!("{rel}: duplicate id {id}"));
                    continue;
                }
                let spec = if media == "audio" {
                    let (d, l) = (get("duration_s"), get("loop"));
                    [if d.is_empty() { String::new() } else { format!("{d} s") }, if l == "yes" { "loop".into() } else { String::new() }].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ")
                } else {
                    get("spec")
                };
                by_id.insert(id.clone(), assets.len());
                assets.push(Asset {
                    id,
                    media: media.into(),
                    kind: get("kind"),
                    group: get("group"),
                    name_en: get("name_en"),
                    name_id: get("name_id"),
                    csv: rel.clone(),
                    status: get("status"),
                    source: get("source"),
                    used_by: get("used_by").split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                    prompt: get("prompt"),
                    notes: get("notes"),
                    spec,
                    files: vec![],
                    ready: false,
                });
            }
        }
        // final gallery: <media>/files/**/<id>[_<variant>].<ext>, matched to the longest id that prefixes the name
        let mut gallery = vec![];
        walk(&root.join(media).join("files"), &mut gallery, 0);
        for p in gallery {
            let ext = ext_of(&p);
            if !(IMAGE_EXTS.contains(&ext.as_str()) || AUDIO_EXTS.contains(&ext.as_str())) {
                continue;
            }
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let (id, variant) = match_stem(&stem, &by_id);
            let Some(id) = id else { continue };
            let bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            let a = &mut assets[by_id[&id]];
            a.files.push(AssetFile { rel: rel_of(root, &p), variant, ext, bytes, origin: "final".into() });
        }
        // source takes: <media>/src/<id>/<take>.<ext> (e.g. audio/src/mus_ct_vlog_lofi_01/t01_30s.mp3)
        if let Ok(rd) = std::fs::read_dir(root.join(media).join("src")) {
            for d in rd.flatten().filter(|d| d.path().is_dir()) {
                let id = d.file_name().to_string_lossy().to_string();
                let Some(&i) = by_id.get(&id) else { continue };
                let mut takes = vec![];
                walk(&d.path(), &mut takes, 0);
                for p in takes {
                    let ext = ext_of(&p);
                    if !(IMAGE_EXTS.contains(&ext.as_str()) || AUDIO_EXTS.contains(&ext.as_str())) {
                        continue;
                    }
                    let variant = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    let bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                    assets[i].files.push(AssetFile { rel: rel_of(root, &p), variant, ext, bytes, origin: "take".into() });
                }
            }
        }
    }
    // app sound lists: audio/apps/<app>/**/*.json with items[].catalog_id + file (payloads.json, manifest.json)
    let mut app_files = vec![];
    walk(&root.join("audio").join("apps"), &mut app_files, 0);
    for m in app_files.iter().filter(|p| ext_of(p) == "json") {
        let Ok(v) = std::fs::read_to_string(m).map_err(|_| ()).and_then(|s| serde_json::from_str::<Value>(&s).map_err(|_| ())) else { continue };
        for it in v.get("items").and_then(|i| i.as_array()).into_iter().flatten() {
            let (Some(cid), Some(file)) = (it.get("catalog_id").and_then(|x| x.as_str()), it.get("file").and_then(|x| x.as_str())) else { continue };
            let Some(&i) = by_id.get(cid) else { continue };
            let p = m.parent().unwrap_or(root).join(file);
            if p.is_file() && !assets[i].files.iter().any(|f| f.rel == rel_of(root, &p)) {
                assets[i].files.push(AssetFile { rel: rel_of(root, &p), variant: String::new(), ext: ext_of(&p), bytes: std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0), origin: "app".into() });
            }
        }
    }
    let rank = |o: &str| match o {
        "final" => 0,
        "app" => 1,
        _ => 2,
    };
    for a in assets.iter_mut() {
        // finals first, then app sounds, then takes; within each, the main file before variants
        a.files.sort_by(|x, y| rank(&x.origin).cmp(&rank(&y.origin)).then(x.variant.cmp(&y.variant)).then(x.rel.cmp(&y.rel)));
        a.ready = !a.files.is_empty();
    }
    idx.assets = assets;
    Ok(idx)
}

/// `char_abah_umar_east` → (`char_abah_umar`, `east`): the longest catalog id that is the name or a `_` prefix of it.
fn match_stem(stem: &str, ids: &HashMap<String, usize>) -> (Option<String>, String) {
    if ids.contains_key(stem) {
        return (Some(stem.to_string()), String::new());
    }
    let mut cut = stem.len();
    while let Some(i) = stem[..cut].rfind('_') {
        let head = &stem[..i];
        if ids.contains_key(head) {
            return (Some(head.to_string()), stem[i + 1..].to_string());
        }
        cut = i;
    }
    (None, String::new())
}

/// Rebuild the index from the folder (when mounted) and cache it.
pub fn refresh() -> Result<Index, StudioError> {
    let loc = locate();
    let Some(root) = loc.root.filter(|_| loc.mounted) else {
        return Err(StudioError::NotFound("the CAAssets folder is not available (plug in the asset disk, or set it in the Asset Library)".into()));
    };
    let idx = build_index(Path::new(&root))?;
    std::fs::write(cache_path(), serde_json::to_string(&idx)?)?;
    Ok(idx)
}

/// The index: rebuilt when the folder is mounted and the cache is missing, from another folder or older than 10
/// minutes; otherwise the cache (also while the disk is unplugged).
pub fn index() -> Result<Index, StudioError> {
    let loc = locate();
    let cached = load_cache();
    let fresh = |c: &Index| loc.root.as_deref() == Some(c.root.as_str()) && now() - c.built_at < 10 * 60 * 1000;
    match (loc.mounted, cached) {
        (true, Some(c)) if fresh(&c) => Ok(c),
        (true, _) => refresh(),
        (false, Some(c)) => Ok(c),
        (false, None) => Err(StudioError::NotFound("no asset index yet: plug in the CAAssets disk once so CAStudio can read it".into())),
    }
}

// ───────────────────────────── licence notes ─────────────────────────────

/// A short licence note for a `source` value, from CAAssets/licenses/README.md (checked by the owner on the dates
/// given there). Terms change: the README and the providers' pages are the reference, not this text.
pub fn licence_note(source: &str) -> &'static str {
    let s = source.to_lowercase();
    if s.contains("elevenlabs-music") {
        "ElevenLabs Music: penggunaan individu; distribusi streaming boleh di paket Creator; pustaka musik/jual ulang dilarang (CAAssets/licenses, 9 Des 2026). Cek syarat terbaru sebelum dipublikasikan."
    } else if s.contains("elevenlabs") {
        "ElevenLabs (paket berbayar): output milik pengguna, boleh komersial (Terms §4(c)(ii), dicek 9 Des 2026)."
    } else if s.contains("recorded") {
        "Rekaman sendiri: milik pemilik (adzan/tadarus tidak pernah AI)."
    } else if s.contains("procedural") {
        "Dibuat kode saat aplikasi berjalan; tidak ada file."
    } else if s.starts_with("ai") {
        "Gambar AI (PixelLab): output milik pengguna, tidak boleh untuk melatih model lain (ToS §3.3, dicek 8 Des 2026)."
    } else if s.contains("manual") || s.contains("paintover") {
        "Dibuat/dirapikan tangan oleh pemilik."
    } else if s.contains("calakon") || s.contains("castudio") {
        "Dibuat CAStudio/CALakon; ikuti lisensi mesin suara/gambar yang dipakai (lihat catatan aset)."
    } else {
        "Sumber belum dicatat: cek CAAssets/licenses sebelum dipublikasikan."
    }
}

// ───────────────────────────── search, get, use ─────────────────────────────

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Query {
    /// words matched against id, names, group, kind, notes (all must match)
    pub q: String,
    pub media: String,
    pub kind: String,
    pub group: String,
    pub used_by: String,
    pub status: String,
    /// only assets that have a file
    pub ready: Option<bool>,
    pub offset: usize,
    pub limit: usize,
}

pub fn search(q: &Query) -> Result<Value, StudioError> {
    let idx = index()?;
    let loc = locate();
    let words: Vec<String> = q.q.to_lowercase().split_whitespace().map(String::from).collect();
    let hits: Vec<&Asset> = idx
        .assets
        .iter()
        .filter(|a| q.media.is_empty() || a.media == q.media)
        .filter(|a| q.kind.is_empty() || a.kind == q.kind)
        .filter(|a| q.group.is_empty() || a.group == q.group)
        .filter(|a| q.used_by.is_empty() || a.used_by.iter().any(|u| u == &q.used_by))
        .filter(|a| q.status.is_empty() || a.status == q.status)
        .filter(|a| q.ready.is_none_or(|r| a.ready == r))
        .filter(|a| {
            if words.is_empty() {
                return true;
            }
            let hay = format!("{} {} {} {} {} {} {}", a.id, a.name_en, a.name_id, a.group, a.kind, a.notes, a.csv).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect();
    let limit = if q.limit == 0 { 60 } else { q.limit.min(500) };
    let page: Vec<Value> = hits.iter().skip(q.offset).take(limit).map(|a| summary(a, &idx.root)).collect();
    Ok(json!({ "total": hits.len(), "offset": q.offset, "limit": limit, "mounted": loc.mounted, "root": idx.root, "assets": page }))
}

fn summary(a: &Asset, root: &str) -> Value {
    let main = a.files.iter().find(|f| f.variant.is_empty()).or(a.files.first());
    json!({
        "id": a.id, "ref": format!("forge:{}", a.id), "media": a.media, "kind": a.kind, "group": a.group,
        "name_en": a.name_en, "name_id": a.name_id, "status": a.status, "source": a.source, "used_by": a.used_by,
        "spec": a.spec, "ready": a.ready, "variants": a.files.iter().map(|f| f.variant.clone()).filter(|v| !v.is_empty()).collect::<Vec<_>>(),
        "file": main.map(|f| Path::new(root).join(&f.rel).to_string_lossy().to_string()),
        "ext": main.map(|f| f.ext.clone()),
        "origin": main.map(|f| f.origin.clone()),
    })
}

fn find(id: &str) -> Result<(Index, Asset), StudioError> {
    let idx = index()?;
    let id = id.strip_prefix("forge:").unwrap_or(id);
    let id = id.split('/').next().unwrap_or(id);
    let a = idx.assets.iter().find(|a| a.id == id).cloned().ok_or_else(|| StudioError::NotFound(format!("asset {id}")))?;
    Ok((idx, a))
}

pub fn get(id: &str) -> Result<Value, StudioError> {
    let (idx, a) = find(id)?;
    let loc = locate();
    let mut v = serde_json::to_value(&a)?;
    v["ref"] = json!(format!("forge:{}", a.id));
    v["licence"] = json!(licence_note(&a.source));
    v["mounted"] = json!(loc.mounted);
    v["paths"] = json!(a.files.iter().map(|f| json!({ "variant": f.variant, "origin": f.origin, "path": Path::new(&idx.root).join(&f.rel), "bytes": f.bytes, "ext": f.ext })).collect::<Vec<_>>());
    v["uses"] = json!(uses(&format!("forge:{}", a.id), "")?);
    Ok(v)
}

fn sha256_file(p: &Path) -> Result<String, StudioError> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}

#[derive(Debug, Clone, Serialize)]
pub struct Use {
    pub asset_ref: String,
    pub path: String,
    pub sha256: String,
    pub source: String,
    pub licence: String,
    /// where the file was copied to (when `dest` was given)
    pub copied_to: Option<String>,
}

/// Resolve an asset (`id`, `forge:id`, `forge:id/variant`) to its file, record the use, and optionally copy the file
/// into `dest` (a folder; the copy never replaces an existing file), so the work keeps it when the disk is unplugged.
pub fn use_asset(r: &str, variant: Option<&str>, used_in: &str, target_id: &str, dest: Option<&Path>) -> Result<Use, StudioError> {
    let (idx, a) = find(r)?;
    if !locate().mounted {
        return Err(StudioError::NotFound("the CAAssets disk is not plugged in: the asset is listed but its file cannot be read now".into()));
    }
    let variant = variant.map(String::from).or_else(|| r.strip_prefix("forge:").and_then(|x| x.split_once('/')).map(|(_, v)| v.to_string())).unwrap_or_default();
    let f = a
        .files
        .iter()
        .find(|f| f.variant == variant)
        .or_else(|| if variant.is_empty() { a.files.first() } else { None })
        .ok_or_else(|| StudioError::NotFound(if a.files.is_empty() { format!("asset {} has no final file yet (status {})", a.id, a.status) } else { format!("asset {} has no variant '{variant}'", a.id) }))?;
    let src = Path::new(&idx.root).join(&f.rel);
    let sha = sha256_file(&src)?;
    let asset_ref = if f.variant.is_empty() { format!("forge:{}", a.id) } else { format!("forge:{}/{}", a.id, f.variant) };
    let copied_to = match dest {
        Some(d) => {
            std::fs::create_dir_all(d)?;
            let name = src.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| format!("{}.{}", a.id, f.ext));
            let mut out = d.join(&name);
            // same content already there: reuse it
            if out.exists() && sha256_file(&out).ok().as_deref() != Some(sha.as_str()) {
                let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let mut n = 2;
                while out.exists() {
                    out = d.join(format!("{stem} ({n}).{}", f.ext));
                    n += 1;
                }
            }
            if !out.exists() {
                std::fs::copy(&src, &out)?;
            }
            Some(out.to_string_lossy().to_string())
        }
        None => None,
    };
    let pool = get_connection()?;
    pool.lock().execute(
        "INSERT INTO asset_uses (id, asset_ref, sha256, source, used_in, target_id, path, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![uuid::Uuid::now_v7().to_string(), asset_ref, sha, a.source, used_in, target_id, copied_to.clone().unwrap_or_else(|| src.to_string_lossy().to_string()), now()],
    )?;
    Ok(Use { asset_ref, path: src.to_string_lossy().into(), sha256: sha, source: a.source.clone(), licence: licence_note(&a.source).into(), copied_to })
}

/// Recorded uses, by asset ref prefix (`forge:id`) and/or target (episode, deck, book id).
pub fn uses(asset_ref: &str, target_id: &str) -> Result<Vec<Value>, StudioError> {
    let pool = get_connection()?;
    let conn = pool.lock();
    let mut st = conn.prepare(
        "SELECT asset_ref, sha256, source, used_in, target_id, path, created_at FROM asset_uses
         WHERE (?1 = '' OR asset_ref = ?1 OR asset_ref LIKE ?1 || '/%') AND (?2 = '' OR target_id = ?2) ORDER BY created_at DESC LIMIT 500",
    )?;
    let rows = st.query_map(params![asset_ref, target_id], |r| {
        Ok(json!({ "ref": r.get::<_, String>(0)?, "sha256": r.get::<_, String>(1)?, "source": r.get::<_, String>(2)?, "used_in": r.get::<_, String>(3)?, "target_id": r.get::<_, String>(4)?, "path": r.get::<_, String>(5)?, "at": r.get::<_, i64>(6)? }))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

// ───────────────────────────── back to CAForge ─────────────────────────────

/// ID prefixes CAForge's CONVENTIONS.md allows, per media.
const AUDIO_PREFIXES: [&str; 4] = ["mus_", "sting_", "amb_", "sfx_"];
const VISUAL_PREFIXES: [&str; 6] = ["illus_", "icon_", "ui_", "fx_", "store_", "prop_"];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Export {
    /// the file CAStudio made
    pub path: String,
    pub id: String,
    /// visual | audio
    pub media: String,
    pub kind: String,
    pub name_en: String,
    pub name_id: String,
    pub group: String,
    /// e.g. ai:elevenlabs, ai:calakon-clone, castudio:procedural
    pub source: String,
    pub prompt: String,
    pub notes: String,
    pub used_by: String,
    /// audio: seconds
    pub duration_s: Option<f64>,
    pub looped: bool,
}

pub fn validate_export(e: &Export, idx: Option<&Index>) -> Result<(), StudioError> {
    let id_ok = !e.id.is_empty() && e.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') && !e.id.starts_with('_') && !e.id.ends_with('_');
    if !id_ok {
        return Err(StudioError::Validation(format!("'{}' is not a CAForge id: English, lower case, snake_case", e.id)));
    }
    let prefixes: &[&str] = match e.media.as_str() {
        "audio" => &AUDIO_PREFIXES,
        "visual" => &VISUAL_PREFIXES,
        m => return Err(StudioError::Validation(format!("media must be visual or audio, not '{m}'"))),
    };
    if !prefixes.iter().any(|p| e.id.starts_with(p)) {
        return Err(StudioError::Validation(format!("a CAStudio {} asset id starts with one of {}", e.media, prefixes.join(", "))));
    }
    if e.source.trim().is_empty() {
        return Err(StudioError::Validation("source is required (no asset without a licence source)".into()));
    }
    if let Some(i) = idx
        && i.assets.iter().any(|a| a.id == e.id)
    {
        return Err(StudioError::Validation(format!("the catalog already has an asset '{}'", e.id)));
    }
    let ext = ext_of(Path::new(&e.path));
    let ok = if e.media == "audio" { AUDIO_EXTS.contains(&ext.as_str()) } else { IMAGE_EXTS.contains(&ext.as_str()) };
    if !ok {
        return Err(StudioError::Validation(format!("a .{ext} file cannot be a {} asset", e.media)));
    }
    Ok(())
}

pub fn inbox_dir(root: &Path) -> PathBuf {
    root.join("inbox").join("castudio")
}

/// Put a CAStudio result in `CAAssets/inbox/castudio/` for CAForge to import (it becomes a catalog row + take there).
pub fn export_to_forge(e: &Export) -> Result<Value, StudioError> {
    let loc = locate();
    let root = loc.root.filter(|_| loc.mounted).ok_or_else(|| StudioError::NotFound("the CAAssets disk is not plugged in".into()))?;
    let root = PathBuf::from(root);
    let idx = index().ok();
    validate_export(e, idx.as_ref())?;
    let src = PathBuf::from(&e.path);
    if !src.is_file() {
        return Err(StudioError::NotFound(e.path.clone()));
    }
    let inbox = inbox_dir(&root);
    let files = inbox.join("files");
    std::fs::create_dir_all(&files)?;
    let manifest_p = inbox.join("manifest.json");
    let mut manifest: Value = std::fs::read_to_string(&manifest_p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| json!({ "format": 1, "from": "castudio", "items": [] }));
    if manifest["items"].as_array().is_some_and(|l| l.iter().any(|i| i["id"] == e.id.as_str() && i["state"] == "pending")) {
        return Err(StudioError::Validation(format!("'{}' is already waiting in the CAForge inbox", e.id)));
    }
    let ext = ext_of(&src);
    let dest = files.join(format!("{}.{ext}", e.id));
    std::fs::copy(&src, &dest)?;
    let sha = sha256_file(&dest)?;
    let item = json!({
        "id": e.id, "media": e.media, "kind": e.kind, "name_en": e.name_en, "name_id": e.name_id, "group": if e.group.is_empty() { "castudio" } else { e.group.as_str() },
        "source": e.source, "prompt": e.prompt, "notes": e.notes, "used_by": e.used_by, "duration_s": e.duration_s, "loop": e.looped,
        "file": format!("files/{}.{ext}", e.id), "sha256": sha, "bytes": std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0),
        "created_at": chrono::Utc::now().to_rfc3339(), "state": "pending",
    });
    manifest["items"].as_array_mut().expect("items").push(item.clone());
    let tmp = inbox.join("manifest.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&manifest)?)?;
    std::fs::rename(&tmp, &manifest_p)?;
    Ok(json!({ "inbox": inbox, "item": item }))
}

pub fn inbox() -> Result<Value, StudioError> {
    let loc = locate();
    let Some(root) = loc.root.filter(|_| loc.mounted) else { return Ok(json!({ "mounted": false, "items": [] })) };
    let p = inbox_dir(Path::new(&root)).join("manifest.json");
    let m: Value = std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| json!({ "items": [] }));
    Ok(json!({ "mounted": true, "path": p, "items": m["items"] }))
}

/// Called by the queue for `asset.export`.
pub fn run_job(_ctx: &crate::queue::JobCtx, a: &Value) -> Result<Value, StudioError> {
    export_to_forge(&serde_json::from_value(a.clone())?)
}

// ───────────────────────────── status ─────────────────────────────

pub fn status() -> Value {
    let loc = locate();
    let idx = index().ok();
    let mut by_media: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(i) = &idx {
        for m in MEDIA {
            let all: Vec<&Asset> = i.assets.iter().filter(|a| a.media == m).collect();
            let ready = all.iter().filter(|a| a.ready).count();
            let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
            for a in all.iter().filter(|a| a.ready) {
                *kinds.entry(a.kind.clone()).or_default() += 1;
            }
            by_media.insert(m.into(), json!({ "total": all.len(), "ready": ready, "files": all.iter().map(|a| a.files.len()).sum::<usize>(), "ready_by_kind": kinds }));
        }
    }
    let pending = inbox().ok().and_then(|v| v["items"].as_array().map(|l| l.iter().filter(|i| i["state"] == "pending").count())).unwrap_or(0);
    json!({
        "root": loc.root, "mounted": loc.mounted, "from": loc.from,
        "caforge_settings": caforge_settings_path().filter(|p| p.exists()),
        "indexed_at": idx.as_ref().map(|i| i.built_at), "csv_files": idx.as_ref().map(|i| i.csv_files),
        "total": idx.as_ref().map(|i| i.assets.len()), "by_media": by_media,
        "warnings": idx.as_ref().map(|i| i.warnings.len()).unwrap_or(0), "inbox_pending": pending,
    })
}

// ───────────────────────────── tools ─────────────────────────────

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

fn t(name: &str, d: &str, schema: Value) -> Tool {
    Tool { name: name.into(), description: d.into(), schema, studio: "asset" }
}

pub fn tools() -> Vec<Tool> {
    vec![
        t("asset_status", "Where the CAForge asset folder (CAAssets) is, whether its disk is plugged in, how many assets have files (by media and kind) and items waiting in the CAForge inbox.", obj(json!({}), &[])),
        t("asset_search", "Search the CAForge asset catalog: images (visual: object, sheet, icon, tile, ui, fx, illustration, portrait, store) and sounds (audio: sfx, ambience, music, stinger). q matches id, names (en/id), group, notes. ready=true keeps only assets with a final file.", obj(json!({
            "q": { "type": "string" }, "media": { "type": "string", "enum": ["visual", "audio"] }, "kind": { "type": "string" }, "group": { "type": "string" },
            "used_by": { "type": "string", "description": "project tag: lereng, satwantara, nusantara-lib, cacalm, izzah" }, "status": { "type": "string" },
            "ready": { "type": "boolean" }, "offset": { "type": "integer" }, "limit": { "type": "integer", "description": "default 60, max 500" }
        }), &[])),
        t("asset_get", "One asset: catalog fields, prompt, files and variants with full paths, licence note for its source, and where CAStudio used it.", obj(json!({ "id": { "type": "string", "description": "asset id or forge:<id>" } }), &["id"])),
        t("asset_use", "Use an asset in CAStudio work: returns its file path, SHA-256 and licence note and records the use (used_in: shorts, deck, ebook, audio, convert; target_id: episode/document id). With dest (a folder), the file is copied there so the work keeps it when the disk is unplugged.", obj(json!({
            "id": { "type": "string", "description": "id, forge:<id> or forge:<id>/<variant>" }, "variant": { "type": "string" },
            "used_in": { "type": "string" }, "target_id": { "type": "string" }, "dest": { "type": "string" }
        }), &["id"])),
        t("asset_uses", "Where assets were used: filter by asset ref (forge:<id>) and/or target id.", obj(json!({ "ref": { "type": "string" }, "target_id": { "type": "string" } }), &[])),
        t("asset_refresh", "Re-read the asset folder (after CAForge added or finalised assets).", obj(json!({}), &[])),
        t("asset_set_root", "Set the asset folder by hand (empty to go back to CAForge's setting / automatic search).", obj(json!({ "root": { "type": "string" } }), &["root"])),
        t("asset_export_to_forge", "Send a file CAStudio made (music, SFX, cover, illustration) to CAForge's inbox so it becomes a catalog asset other projects can reuse. id: English snake_case with a CAForge prefix (audio: mus_, sting_, amb_, sfx_; visual: illus_, icon_, ui_, fx_, store_, prop_). source is required (e.g. ai:elevenlabs).", obj(json!({
            "path": { "type": "string" }, "id": { "type": "string" }, "media": { "type": "string", "enum": ["visual", "audio"] }, "kind": { "type": "string" },
            "name_en": { "type": "string" }, "name_id": { "type": "string" }, "group": { "type": "string" }, "source": { "type": "string" }, "prompt": { "type": "string" },
            "notes": { "type": "string" }, "used_by": { "type": "string" }, "duration_s": { "type": "number" }, "looped": { "type": "boolean" }
        }), &["path", "id", "media", "source"])),
        t("asset_inbox", "Items CAStudio sent to CAForge's inbox and their state (pending until CAForge imports them).", obj(json!({}), &[])),
    ]
}

fn s<'a>(a: &'a Value, k: &str) -> Result<&'a str, StudioError> {
    a.get(k).and_then(|v| v.as_str()).ok_or_else(|| StudioError::Validation(format!("missing string argument '{k}'")))
}

fn opt<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).and_then(|v| v.as_str()).filter(|v| !v.is_empty())
}

pub fn call(name: &str, a: &Value) -> Result<Value, StudioError> {
    match name {
        "asset_status" => Ok(status()),
        "asset_search" => search(&serde_json::from_value(a.clone()).unwrap_or_default()),
        "asset_get" => get(s(a, "id")?),
        "asset_use" => Ok(serde_json::to_value(use_asset(s(a, "id")?, opt(a, "variant"), opt(a, "used_in").unwrap_or("other"), opt(a, "target_id").unwrap_or(""), opt(a, "dest").map(Path::new))?)?),
        "asset_uses" => Ok(json!(uses(opt(a, "ref").unwrap_or(""), opt(a, "target_id").unwrap_or(""))?)),
        "asset_refresh" => {
            let i = refresh()?;
            Ok(json!({ "root": i.root, "assets": i.assets.len(), "ready": i.assets.iter().filter(|a| a.ready).count(), "csv_files": i.csv_files, "warnings": i.warnings }))
        }
        "asset_set_root" => {
            let r = s(a, "root")?.trim().to_string();
            if !r.is_empty() && !looks_like_catalog(Path::new(&r)) {
                return Err(StudioError::Validation(format!("{r} has no visual/ or audio/ folder")));
            }
            save_setting("assets_root", &r)?;
            let _ = std::fs::remove_file(cache_path());
            Ok(status())
        }
        "asset_export_to_forge" => export_to_forge(&serde_json::from_value(a.clone())?),
        "asset_inbox" => inbox(),
        _ => Err(StudioError::NotFound(format!("tool {name}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small CAAssets-shaped folder: two CSVs, a gallery with a variant, an app manifest.
    fn sample() -> PathBuf {
        let root = std::env::temp_dir().join(format!("castudio-assets-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("visual/animals")).unwrap();
        std::fs::create_dir_all(root.join("visual/files/animals")).unwrap();
        std::fs::create_dir_all(root.join("audio/apps/cacalm/ai")).unwrap();
        std::fs::write(root.join("visual/animals/mammals.csv"), "\u{feff}id,name_en,name_id,group,kind,spec,source,prompt,phase,used_by,priority,status,notes\nanimal_cat,cat,Kucing,pets,sheet,8 dir,ai,a cat,1,\"lereng,satwantara\",P1,planned,\nanimal_cat_big,big cat,Kucing besar,pets,object,,ai,,2,,G,planned,\nanimal_dog,dog,Anjing,pets,object,,manual,,1,lereng,P1,planned,\n").unwrap();
        std::fs::write(root.join("visual/files/animals/animal_cat.png"), b"png1").unwrap();
        std::fs::write(root.join("visual/files/animals/animal_cat_east.png"), b"png2").unwrap();
        std::fs::write(root.join("visual/files/animals/animal_cat_big.png"), b"png3").unwrap();
        std::fs::write(root.join("audio/apps/cacalm.csv"), "id,name_en,name_id,group,kind,duration_s,loop,variants,prompt,source,phase,used_by,priority,status,notes\ncacalm_ch_rain,Rain,Hujan,Nature,ambience,endless,yes,,rain,ai:elevenlabs,2,cacalm,G,final,\n").unwrap();
        std::fs::write(root.join("audio/apps/cacalm/ai/ch-rain.mp3"), b"mp3").unwrap();
        std::fs::write(root.join("audio/apps/cacalm/ai/payloads.json"), r#"{"items":[{"catalog_id":"cacalm_ch_rain","file":"ch-rain.mp3"}]}"#).unwrap();
        std::fs::create_dir_all(root.join("audio/music")).unwrap();
        std::fs::write(root.join("audio/music/music-content.csv"), "id,name_en,name_id,group,kind,duration_s,loop,variants,prompt,source,phase,used_by,priority,status,notes\nmus_ct_vlog,lofi vlog,Vlog santai,Konten,music,180,yes,,lofi,ai:elevenlabs-music,2,,G,generated,\n").unwrap();
        std::fs::create_dir_all(root.join("audio/src/mus_ct_vlog")).unwrap();
        std::fs::write(root.join("audio/src/mus_ct_vlog/t01_30s.mp3"), b"mp3a").unwrap();
        root
    }

    #[test]
    fn index_reads_catalog_gallery_and_app_manifest() {
        let root = sample();
        let idx = build_index(&root).unwrap();
        assert_eq!(idx.assets.len(), 5);
        assert_eq!(idx.csv_files, 3);
        let vlog = idx.assets.iter().find(|a| a.id == "mus_ct_vlog").unwrap();
        assert_eq!((vlog.files.len(), vlog.files[0].origin.as_str(), vlog.files[0].variant.as_str()), (1, "take", "t01_30s"));
        let cat = idx.assets.iter().find(|a| a.id == "animal_cat").unwrap();
        assert_eq!(cat.files.len(), 2, "main + east variant");
        assert_eq!(cat.files[1].variant, "east");
        assert_eq!(cat.used_by, vec!["lereng", "satwantara"]);
        // the longer id wins: animal_cat_big.png is not a variant of animal_cat
        let big = idx.assets.iter().find(|a| a.id == "animal_cat_big").unwrap();
        assert_eq!(big.files.len(), 1);
        assert!(big.files[0].variant.is_empty());
        let dog = idx.assets.iter().find(|a| a.id == "animal_dog").unwrap();
        assert!(!dog.ready);
        let rain = idx.assets.iter().find(|a| a.id == "cacalm_ch_rain").unwrap();
        assert!(rain.ready);
        assert_eq!(rain.files[0].rel, "audio/apps/cacalm/ai/ch-rain.mp3");
        assert_eq!(rain.files[0].origin, "app");
        assert_eq!(rain.spec, "endless s, loop");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn search_use_and_export_through_tools() {
        let root = sample();
        call("asset_set_root", &json!({ "root": root.to_string_lossy() })).unwrap();
        let r = call("asset_search", &json!({ "q": "kucing", "ready": true })).unwrap();
        assert_eq!(r["total"], 2);
        let r = call("asset_search", &json!({ "media": "audio" })).unwrap();
        assert_eq!(r["total"], 2);
        let g = call("asset_get", &json!({ "id": "forge:animal_cat" })).unwrap();
        assert!(g["licence"].as_str().unwrap().contains("PixelLab"));
        let dest = root.join("episode");
        let u = call("asset_use", &json!({ "id": "forge:animal_cat/east", "used_in": "shorts", "target_id": "ep1", "dest": dest.to_string_lossy() })).unwrap();
        assert_eq!(u["asset_ref"], "forge:animal_cat/east");
        assert!(dest.join("animal_cat_east.png").is_file());
        // the same file again is reused, not copied twice
        call("asset_use", &json!({ "id": "forge:animal_cat/east", "dest": dest.to_string_lossy() })).unwrap();
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 1);
        let uses = call("asset_uses", &json!({ "ref": "forge:animal_cat" })).unwrap();
        assert_eq!(uses.as_array().unwrap().len(), 2);
        assert!(call("asset_use", &json!({ "id": "animal_dog" })).is_err(), "no final file");
        // export: id rules, then a real inbox entry
        let made = root.join("rain-loop.wav");
        std::fs::write(&made, b"wav").unwrap();
        let bad = call("asset_export_to_forge", &json!({ "path": made.to_string_lossy(), "id": "Rain", "media": "audio", "source": "ai:elevenlabs" }));
        assert!(bad.is_err());
        let bad = call("asset_export_to_forge", &json!({ "path": made.to_string_lossy(), "id": "rain_loop", "media": "audio", "source": "ai:elevenlabs" }));
        assert!(bad.is_err(), "needs an audio prefix");
        let ok = call("asset_export_to_forge", &json!({ "path": made.to_string_lossy(), "id": "amb_castudio_rain", "media": "audio", "kind": "ambience", "source": "ai:elevenlabs", "name_en": "Rain" })).unwrap();
        assert_eq!(ok["item"]["state"], "pending");
        assert!(root.join("inbox/castudio/files/amb_castudio_rain.wav").is_file());
        assert!(call("asset_export_to_forge", &json!({ "path": made.to_string_lossy(), "id": "amb_castudio_rain", "media": "audio", "source": "x" })).is_err(), "already pending");
        assert_eq!(call("asset_status", &json!({})).unwrap()["inbox_pending"], 1);
        // the catalog itself was not touched
        assert!(std::fs::read_to_string(root.join("visual/animals/mammals.csv")).unwrap().contains("animal_dog,dog"));
        call("asset_set_root", &json!({ "root": "" })).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }
}
