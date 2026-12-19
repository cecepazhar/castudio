use crate::window;
use castudio_core::ai::{generate_completion, GenerateAiRequest, GenerateAiResponse};
use castudio_core::document::{
    create_document, delete_document, get_blocks, get_document, list_documents, save_blocks,
    Block, CreateDocumentInput, Document, UpdateDocumentInput,
};
use castudio_core::error::StudioError;
use castudio_core::export::{
    export_epub, export_html, export_markdown, export_project_json,
};
use castudio_core::prefs::{get_ai_settings, save_ai_settings, AiSettings};
use castudio_core::project::{
    create_project, delete_project, get_bible, get_project, list_projects, save_bible,
    update_project, CreateProjectInput, Project, ProjectBible, UpdateProjectInput,
};
use castudio_core::prompt_studio::{
    create_prompt, delete_prompt, list_prompts, toggle_favorite, CreatePromptInput, PromptTemplate,
};
use castudio_core::templates::{
    generate_ebook_outline as tmpl_ebook,
    generate_instagram_carousel as tmpl_carousel,
    generate_pitchdeck as tmpl_pitchdeck,
    generate_reels_script as tmpl_reels,
};
use tauri::Window;

// Window Controls
#[tauri::command]
pub fn window_minimize(window: Window) {
    window::minimize(&window);
}

#[tauri::command]
pub fn window_maximize(window: Window) {
    window::maximize_or_unmaximize(&window);
}

#[tauri::command]
pub fn window_close(window: Window) {
    window::close(&window);
}

#[tauri::command]
pub fn window_start_dragging(window: Window) {
    window::start_dragging(&window);
}

// Projects
#[tauri::command]
pub fn cmd_list_projects() -> Result<Vec<Project>, StudioError> {
    list_projects()
}

#[tauri::command]
pub fn cmd_create_project(input: CreateProjectInput) -> Result<Project, StudioError> {
    create_project(input)
}

#[tauri::command]
pub fn cmd_get_project(id: String) -> Result<Project, StudioError> {
    get_project(&id)
}

#[tauri::command]
pub fn cmd_update_project(id: String, input: UpdateProjectInput) -> Result<Project, StudioError> {
    update_project(&id, input)
}

#[tauri::command]
pub fn cmd_delete_project(id: String) -> Result<(), StudioError> {
    delete_project(&id)
}

#[tauri::command]
pub fn cmd_get_bible(project_id: String) -> Result<ProjectBible, StudioError> {
    get_bible(&project_id)
}

#[tauri::command]
pub fn cmd_save_bible(bible: ProjectBible) -> Result<ProjectBible, StudioError> {
    save_bible(bible)
}

// Documents & Blocks
#[tauri::command]
pub fn cmd_list_documents(project_id: String) -> Result<Vec<Document>, StudioError> {
    list_documents(&project_id)
}

#[tauri::command]
pub fn cmd_create_document(input: CreateDocumentInput) -> Result<Document, StudioError> {
    create_document(input)
}

#[tauri::command]
pub fn cmd_get_document(id: String) -> Result<Document, StudioError> {
    get_document(&id)
}

#[tauri::command]
pub fn cmd_update_document(id: String, input: UpdateDocumentInput) -> Result<Document, StudioError> {
    castudio_core::document::update_document(&id, input)
}

#[tauri::command]
pub fn cmd_get_blocks(document_id: String) -> Result<Vec<Block>, StudioError> {
    get_blocks(&document_id)
}

#[tauri::command]
pub fn cmd_save_blocks(document_id: String, blocks: Vec<Block>) -> Result<Vec<Block>, StudioError> {
    save_blocks(&document_id, blocks)
}

#[tauri::command]
pub fn cmd_delete_document(id: String) -> Result<(), StudioError> {
    delete_document(&id)
}

// AI Completions
#[tauri::command]
pub async fn cmd_generate_ai(req: GenerateAiRequest) -> Result<GenerateAiResponse, StudioError> {
    tokio::task::spawn_blocking(move || generate_completion(req))
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

#[tauri::command]
pub async fn cmd_generate_ebook_outline(
    project_id: Option<String>,
    topic: String,
    chapters_count: usize,
) -> Result<String, StudioError> {
    tokio::task::spawn_blocking(move || tmpl_ebook(project_id, &topic, chapters_count))
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

#[tauri::command]
pub async fn cmd_generate_carousel(
    project_id: Option<String>,
    topic: String,
    slides_count: usize,
) -> Result<String, StudioError> {
    tokio::task::spawn_blocking(move || tmpl_carousel(project_id, &topic, slides_count))
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

#[tauri::command]
pub async fn cmd_generate_reels(
    project_id: Option<String>,
    topic: String,
) -> Result<String, StudioError> {
    tokio::task::spawn_blocking(move || tmpl_reels(project_id, &topic))
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

#[tauri::command]
pub async fn cmd_generate_pitchdeck(
    project_id: Option<String>,
    company_name: String,
    context: String,
) -> Result<String, StudioError> {
    tokio::task::spawn_blocking(move || tmpl_pitchdeck(project_id, &company_name, &context))
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

// Exports
#[tauri::command]
pub fn cmd_export_markdown(document_id: String) -> Result<String, StudioError> {
    let p = export_markdown(&document_id)?;
    Ok(p.to_string_lossy().to_string())
}

#[tauri::command]
pub fn cmd_export_html(document_id: String) -> Result<String, StudioError> {
    let p = export_html(&document_id)?;
    Ok(p.to_string_lossy().to_string())
}

#[tauri::command]
pub fn cmd_export_epub(document_id: String) -> Result<String, StudioError> {
    let p = export_epub(&document_id)?;
    Ok(p.to_string_lossy().to_string())
}

#[tauri::command]
pub fn cmd_export_project(project_id: String) -> Result<String, StudioError> {
    let p = export_project_json(&project_id)?;
    Ok(p.to_string_lossy().to_string())
}

// Prompts
#[tauri::command]
pub fn cmd_list_prompts(category: Option<String>) -> Result<Vec<PromptTemplate>, StudioError> {
    list_prompts(category.as_deref())
}

#[tauri::command]
pub fn cmd_create_prompt(input: CreatePromptInput) -> Result<PromptTemplate, StudioError> {
    create_prompt(input)
}

#[tauri::command]
pub fn cmd_toggle_prompt_favorite(id: String) -> Result<bool, StudioError> {
    toggle_favorite(&id)
}

#[tauri::command]
pub fn cmd_delete_prompt(id: String) -> Result<(), StudioError> {
    delete_prompt(&id)
}

// Settings
#[tauri::command]
pub fn cmd_get_ai_settings() -> Result<AiSettings, StudioError> {
    get_ai_settings()
}

#[tauri::command]
pub fn cmd_save_ai_settings(settings: AiSettings) -> Result<(), StudioError> {
    save_ai_settings(settings)
}

// Omni-Channel Repurposing Engine
#[tauri::command]
pub async fn cmd_fetch_youtube_content(url: String) -> Result<String, StudioError> {
    tokio::task::spawn_blocking(move || castudio_core::repurposing::fetch_youtube_content(&url))
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

#[tauri::command]
pub fn cmd_create_campaign(
    input: castudio_core::repurposing::CreateCampaignInput,
) -> Result<castudio_core::repurposing::ContentCampaign, StudioError> {
    castudio_core::repurposing::create_campaign(input)
}

#[tauri::command]
pub fn cmd_get_campaign(
    campaign_id: String,
) -> Result<castudio_core::repurposing::ContentCampaign, StudioError> {
    castudio_core::repurposing::get_campaign(&campaign_id)
}

#[tauri::command]
pub fn cmd_list_campaigns(
    project_id: Option<String>,
) -> Result<Vec<castudio_core::repurposing::ContentCampaign>, StudioError> {
    castudio_core::repurposing::list_campaigns(project_id.as_deref())
}

#[tauri::command]
pub async fn cmd_run_repurpose(
    input: castudio_core::repurposing::RunRepurposeInput,
) -> Result<castudio_core::repurposing::ContentCampaign, StudioError> {
    tokio::task::spawn_blocking(move || castudio_core::repurposing::run_repurposing_engine(input))
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

#[tauri::command]
pub fn cmd_update_asset(
    asset_id: String,
    content: String,
) -> Result<castudio_core::repurposing::ContentAsset, StudioError> {
    castudio_core::repurposing::update_asset(&asset_id, &content)
}

#[tauri::command]
pub fn cmd_set_asset_status(
    asset_id: String,
    status: String,
) -> Result<castudio_core::repurposing::ContentAsset, StudioError> {
    castudio_core::repurposing::set_asset_status(&asset_id, &status)
}

#[tauri::command]
pub fn cmd_queue_campaign(
    campaign_id: String,
) -> Result<castudio_core::repurposing::ContentCampaign, StudioError> {
    castudio_core::repurposing::queue_entire_campaign(&campaign_id)
}

#[tauri::command]
pub fn cmd_delete_campaign(campaign_id: String) -> Result<(), StudioError> {
    castudio_core::repurposing::delete_campaign(&campaign_id)
}

// Automation, Drip Scheduling & Dispatcher Commands
#[tauri::command]
pub fn cmd_create_schedule(
    input: castudio_core::automation::CreateScheduleInput,
) -> Result<castudio_core::automation::ContentSchedule, StudioError> {
    castudio_core::automation::create_schedule(input)
}

#[tauri::command]
pub fn cmd_create_drip_batch(
    input: castudio_core::automation::CreateDripBatchInput,
) -> Result<Vec<castudio_core::automation::ContentSchedule>, StudioError> {
    castudio_core::automation::create_drip_batch(input)
}

#[tauri::command]
pub fn cmd_list_schedules(
    campaign_id: Option<String>,
    status_filter: Option<String>,
) -> Result<Vec<castudio_core::automation::ContentSchedule>, StudioError> {
    castudio_core::automation::list_schedules(campaign_id.as_deref(), status_filter.as_deref())
}

#[tauri::command]
pub fn cmd_cancel_schedule(id: String) -> Result<(), StudioError> {
    castudio_core::automation::cancel_schedule(&id)
}

#[tauri::command]
pub async fn cmd_trigger_instant_dispatch(
    id: String,
) -> Result<castudio_core::automation::ContentSchedule, StudioError> {
    castudio_core::automation::trigger_instant_dispatch(&id).await
}

#[tauri::command]
pub fn cmd_save_publishing_channel(
    channel: castudio_core::automation::PublishingChannel,
) -> Result<castudio_core::automation::PublishingChannel, StudioError> {
    castudio_core::automation::save_publishing_channel(channel)
}

#[tauri::command]
pub fn cmd_list_publishing_channels(
) -> Result<Vec<castudio_core::automation::PublishingChannel>, StudioError> {
    castudio_core::automation::list_publishing_channels()
}

#[tauri::command]
pub fn cmd_test_channel_connection(
    target_platform: String,
    endpoint_url: String,
    credentials_json: String,
    config_json: String,
) -> Result<castudio_core::automation::PublishResult, StudioError> {
    castudio_core::automation::dispatch_to_platform(
        &target_platform,
        &endpoint_url,
        &credentials_json,
        &config_json,
        "Test Ping dari CAStudio Automation",
        "Koneksi teruji sukses dari modul CAStudio Omni-Channel Content Dispatcher.",
        "test_cmp",
        "test_ch",
        chrono::Utc::now().timestamp(),
        "trk_test_ping",
    )
}



// ---------- Shorts Studio ----------
// Every Shorts operation goes through the same tool layer the MCP server and HTTP API use.

#[tauri::command]
pub async fn cmd_shorts_call(tool: String, args: serde_json::Value) -> Result<serde_json::Value, StudioError> {
    tokio::task::spawn_blocking(move || castudio_core::shorts::api::call(&tool, args))
        .await
        .map_err(|e| StudioError::Media(e.to_string()))?
}

/// Allow the page to load files from the CAForge asset folder (only that folder, and only when it is the one the
/// Asset Library found or was set to).
#[tauri::command]
pub fn cmd_assets_allow<R: tauri::Runtime>(app: tauri::AppHandle<R>, dir: String) -> Result<(), StudioError> {
    use tauri::Manager;
    let loc = castudio_core::assets::locate();
    if loc.root.as_deref() != Some(dir.as_str()) {
        return Err(StudioError::Validation("not the asset folder".into()));
    }
    app.asset_protocol_scope().allow_directory(&dir, true).map_err(|e| StudioError::Media(e.to_string()))
}

/// Any CAStudio tool (`castudio_core::api`): the same surface MCP, REST and the CLI use.
#[tauri::command]
pub async fn cmd_call(tool: String, args: serde_json::Value) -> Result<serde_json::Value, StudioError> {
    tokio::task::spawn_blocking(move || castudio_core::api::call(&tool, args))
        .await
        .map_err(|e| StudioError::Media(e.to_string()))?
}

#[tauri::command]
pub fn cmd_shorts_settings_get() -> Result<castudio_core::shorts::ShortsSettings, StudioError> {
    castudio_core::shorts::get_settings(true)
}

#[tauri::command]
pub fn cmd_shorts_settings_save(settings: castudio_core::shorts::ShortsSettings) -> Result<(), StudioError> {
    castudio_core::shorts::save_settings(&settings)
}

#[tauri::command]
pub fn cmd_agent_settings_get() -> Result<castudio_core::shorts::chat::AgentSettings, StudioError> {
    castudio_core::shorts::chat::get_agent_settings(true)
}

#[tauri::command]
pub fn cmd_agent_settings_save(settings: castudio_core::shorts::chat::AgentSettings) -> Result<(), StudioError> {
    castudio_core::shorts::chat::save_agent_settings(&settings)
}

/// Splash: a boot step (text + percent) for the splash card.
#[tauri::command]
pub fn cmd_splash_step(app: tauri::AppHandle, text: String, pct: Option<f64>) {
    crate::splash::step(&app, &text, pct);
}

/// Splash: the main window's UI is ready; it shows once the splash has been up long enough.
#[tauri::command]
pub fn cmd_splash_ready(app: tauri::AppHandle) {
    crate::splash::ready(&app);
}

/// The installed version (Cargo workspace version, same as the RPM).
#[tauri::command]
pub fn cmd_app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[tauri::command]
pub async fn cmd_ai_models(base_url: String, api_key: String) -> Result<Vec<castudio_core::shorts::chat::ModelInfo>, StudioError> {
    tokio::task::spawn_blocking(move || castudio_core::shorts::chat::models_at(&base_url, &api_key))
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

#[tauri::command]
pub async fn cmd_agent_models() -> Result<Vec<String>, StudioError> {
    tokio::task::spawn_blocking(castudio_core::shorts::chat::list_models)
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

#[tauri::command]
pub async fn cmd_shorts_chat(
    session_id: Option<String>,
    episode_id: Option<String>,
    project_id: Option<String>,
    message: String,
) -> Result<castudio_core::shorts::chat::ChatReply, StudioError> {
    tokio::task::spawn_blocking(move || castudio_core::shorts::chat::send_in(session_id.as_deref(), episode_id.as_deref(), project_id.as_deref(), &message))
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

#[tauri::command]
pub fn cmd_shorts_chat_transcript(session_id: String) -> Result<Vec<serde_json::Value>, StudioError> {
    castudio_core::shorts::chat::transcript(&session_id)
}

/// Connection details for agents: the MCP command line and the HTTP API token.
#[tauri::command]
pub fn cmd_shorts_connect_info() -> Result<serde_json::Value, StudioError> {
    let exe = std::env::current_exe().ok();
    let mcp = exe
        .as_ref()
        .and_then(|p| p.parent().map(|d| d.join(if cfg!(windows) { "castudio-mcp.exe" } else { "castudio-mcp" })))
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "castudio-mcp".into());
    let addr = castudio_core::automation::inbound_server::listen_addr();
    let host = if addr.ip().is_unspecified() { "127.0.0.1".to_string() } else { addr.ip().to_string() };
    Ok(serde_json::json!({
        "mcp_command": mcp,
        "http_base": format!("http://{host}:{}/api/v1/shorts", addr.port()),
        "api_base": format!("http://{host}:{}/api/v1", addr.port()),
        "mcp_http_url": format!("http://{host}:{}/mcp", addr.port()),
        "bind": addr.to_string(),
        "http_token": castudio_core::automation::inbound_server::shorts_api_token()?,
        "shorts_dir": castudio_core::shorts::shorts_root(),
        "tools": castudio_core::api::tools().len(),
    }))
}

/// Copy a finished file (video, cover, publish.md) to where the user chose.
#[tauri::command]
pub fn cmd_shorts_export_file<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    src: String,
    dest: String,
) -> Result<(), StudioError> {
    let root = castudio_core::shorts::shorts_root();
    let src = std::path::PathBuf::from(src);
    if !src.starts_with(&root) {
        return Err(StudioError::Validation("only files inside the Shorts folder can be exported".into()));
    }
    // Android's save dialog returns a `content://` URI that std::fs cannot open;
    // the fs plugin resolves it to a writable file descriptor.
    if dest.starts_with("content://") {
        use tauri_plugin_fs::{FsExt, OpenOptions};
        let url = tauri::Url::parse(&dest)
            .map_err(|e| StudioError::Validation(format!("invalid save location: {e}")))?;
        let mut opts = OpenOptions::new();
        opts.write(true).truncate(true).create(true);
        let mut out = app.fs().open(url, opts)?;
        let mut input = std::fs::File::open(&src)?;
        std::io::copy(&mut input, &mut out)?;
        out.sync_all()?;
        return Ok(());
    }
    std::fs::copy(&src, &dest)?;
    Ok(())
}

#[tauri::command]
pub fn cmd_shorts_read_text(path: String) -> Result<String, StudioError> {
    let root = castudio_core::shorts::shorts_root();
    let p = std::path::PathBuf::from(path);
    if !p.starts_with(&root) {
        return Err(StudioError::Validation("outside the Shorts folder".into()));
    }
    Ok(std::fs::read_to_string(p)?)
}

/// Open a folder in the system file manager.
#[tauri::command]
pub fn cmd_shorts_reveal(path: String) -> Result<(), StudioError> {
    let root = castudio_core::shorts::shorts_root();
    let p = std::path::PathBuf::from(&path);
    if !p.starts_with(&root) {
        return Err(StudioError::Validation("outside the Shorts folder".into()));
    }
    let dir = if p.is_dir() { p } else { p.parent().map(|d| d.to_path_buf()).unwrap_or(root) };
    let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(opener).arg(dir).spawn()?;
    Ok(())
}

// ---------- E-Book Studio <-> fathbook ----------

#[tauri::command]
pub fn cmd_ebook_settings_get() -> Result<castudio_core::ebook::EbookSettings, StudioError> {
    castudio_core::ebook::get_settings()
}

#[tauri::command]
pub fn cmd_ebook_settings_save(settings: castudio_core::ebook::EbookSettings) -> Result<(), StudioError> {
    castudio_core::ebook::save_settings(&settings)
}

#[tauri::command]
pub async fn cmd_ebook_doctor() -> Result<Vec<castudio_core::shorts::kit::ToolCheck>, StudioError> {
    tokio::task::spawn_blocking(castudio_core::ebook::doctor)
        .await
        .map_err(|e| StudioError::Media(e.to_string()))
}

#[tauri::command]
pub fn cmd_ebook_chapters(project_id: String) -> Result<Vec<Document>, StudioError> {
    castudio_core::ebook::chapters(&project_id)
}

#[tauri::command]
pub fn cmd_ebook_move_chapter(project_id: String, doc_id: String, delta: i32) -> Result<Vec<Document>, StudioError> {
    castudio_core::ebook::move_chapter(&project_id, &doc_id, delta)
}

#[tauri::command]
pub fn cmd_ebook_meta_get(project_id: String) -> Result<castudio_core::ebook::BookMeta, StudioError> {
    castudio_core::ebook::get_meta(&project_id)
}

#[tauri::command]
pub async fn cmd_ebook_publish(
    project_id: String,
    meta: castudio_core::ebook::BookMeta,
    force: bool,
) -> Result<castudio_core::ebook::PublishResult, StudioError> {
    tokio::task::spawn_blocking(move || castudio_core::ebook::publish(&project_id, meta, force))
        .await
        .map_err(|e| StudioError::Media(e.to_string()))?
}

#[tauri::command]
pub async fn cmd_ebook_build(project_id: String, targets: Option<Vec<String>>) -> Result<castudio_core::ebook::BuildResult, StudioError> {
    tokio::task::spawn_blocking(move || castudio_core::ebook::build(&project_id, targets))
        .await
        .map_err(|e| StudioError::Media(e.to_string()))?
}

/// The book folder this project was published to and the files already built there.
#[tauri::command]
pub fn cmd_ebook_status(project_id: String) -> Result<serde_json::Value, StudioError> {
    let Some(slug) = castudio_core::ebook::current_book(&project_id)? else {
        return Ok(serde_json::json!({ "slug": null, "outputs": [] }));
    };
    let s = castudio_core::ebook::get_settings()?;
    let book = std::path::PathBuf::from(s.repo.trim()).join("books").join(&slug);
    Ok(serde_json::json!({ "slug": slug, "dir": book, "outputs": castudio_core::ebook::outputs(&book) }))
}

#[tauri::command]
pub fn cmd_ebook_books() -> Result<Vec<castudio_core::ebook::BookInfo>, StudioError> {
    castudio_core::ebook::list_books()
}

#[tauri::command]
pub fn cmd_ebook_import(project_id: String, slug: String) -> Result<Vec<Document>, StudioError> {
    castudio_core::ebook::import_book(&project_id, &slug)
}

/// Open a file (PDF, DOCX, cover) or folder from the ebooks repo with the system's default app.
#[tauri::command]
pub fn cmd_ebook_open(path: String) -> Result<(), StudioError> {
    let p = std::path::PathBuf::from(&path);
    if !castudio_core::ebook::inside_repo(&p) || !p.exists() {
        return Err(StudioError::Validation("outside the ebooks repository".into()));
    }
    let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(opener).arg(p).spawn()?;
    Ok(())
}

// ---------- Pitch decks, proposals & SPK ----------

#[tauri::command]
pub fn cmd_docbrand_get(project_id: Option<String>) -> Result<castudio_core::pitch::DocBrand, StudioError> {
    castudio_core::pitch::get_brand(project_id.as_deref())
}

/// `project_id` None saves the global brand; a project id saves that project's own.
#[tauri::command]
pub fn cmd_docbrand_save(project_id: Option<String>, brand: castudio_core::pitch::DocBrand) -> Result<(), StudioError> {
    castudio_core::pitch::save_brand(project_id.as_deref(), &brand)
}

#[tauri::command]
pub fn cmd_pitch_list(project_id: String, kind: String) -> Result<Vec<castudio_core::pitch::DocInfo>, StudioError> {
    castudio_core::pitch::list(&project_id, &kind)
}

#[tauri::command]
pub fn cmd_pitch_starter(project_id: String, kind: String, title: String) -> Result<Document, StudioError> {
    castudio_core::pitch::starter(&project_id, &kind, &title)
}

#[tauri::command]
pub fn cmd_pitch_set_template(doc_id: String, template: bool) -> Result<Document, StudioError> {
    castudio_core::pitch::set_template(&doc_id, template)
}

#[tauri::command]
pub fn cmd_pitch_inventory(doc_id: String) -> Result<castudio_core::pitch::Inventory, StudioError> {
    castudio_core::pitch::inventory(&doc_id)
}

#[tauri::command]
pub async fn cmd_pitch_clone(
    doc_id: String,
    title: String,
    vars: std::collections::BTreeMap<String, String>,
    brief: String,
    as_template: bool,
) -> Result<castudio_core::pitch::CloneResult, StudioError> {
    tokio::task::spawn_blocking(move || castudio_core::pitch::clone_doc(&doc_id, &title, &vars, &brief, as_template))
        .await
        .map_err(|e| StudioError::Ai(e.to_string()))?
}

#[tauri::command]
pub fn cmd_pitch_render(doc_id: String) -> Result<String, StudioError> {
    castudio_core::pitch::render_html(&doc_id)
}

/// `format`: "html" or "pdf". Returns the file's path.
#[tauri::command]
pub async fn cmd_pitch_export(doc_id: String, format: String) -> Result<String, StudioError> {
    tokio::task::spawn_blocking(move || {
        let p = match format.as_str() {
            "html" => castudio_core::pitch::export_html(&doc_id)?,
            "pdf" => castudio_core::pitch::export_pdf(&doc_id)?,
            f => return Err(StudioError::Validation(format!("unknown format '{f}'"))),
        };
        Ok(p.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| StudioError::Media(e.to_string()))?
}

/// Open an exported file (or the exports folder) with the system's default app.
#[tauri::command]
pub fn cmd_pitch_open(path: String) -> Result<(), StudioError> {
    let root = castudio_core::paths::export_dir().canonicalize()?;
    let p = std::path::PathBuf::from(&path).canonicalize().map_err(|_| StudioError::NotFound(path.clone()))?;
    if !p.starts_with(&root) {
        return Err(StudioError::Validation("outside the exports folder".into()));
    }
    let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
    std::process::Command::new(opener).arg(p).spawn()?;
    Ok(())
}

// ---------- Convert Studio ----------

/// Which formats this machine's ffmpeg can write, and where converted files go by default.
#[tauri::command]
pub async fn cmd_convert_doctor() -> Result<castudio_core::convert::Doctor, StudioError> {
    tokio::task::spawn_blocking(castudio_core::convert::doctor)
        .await
        .map_err(|e| StudioError::Media(e.to_string()))
}

/// Duration, size and streams of each file; a file that cannot be read is left out and named in `errors`.
#[derive(serde::Serialize)]
pub struct ConvertProbe {
    pub files: Vec<castudio_core::convert::MediaInfo>,
    pub errors: Vec<String>,
}

#[tauri::command]
pub async fn cmd_convert_probe(paths: Vec<String>) -> Result<ConvertProbe, StudioError> {
    tokio::task::spawn_blocking(move || {
        let ff = castudio_core::convert::ffmpeg();
        let mut out = ConvertProbe { files: vec![], errors: vec![] };
        for p in paths {
            match castudio_core::convert::probe_with(&ff, std::path::Path::new(&p)) {
                Ok(i) => out.files.push(i),
                Err(e) => out.errors.push(e.to_string()),
            }
        }
        out
    })
    .await
    .map_err(|e| StudioError::Media(e.to_string()))
}

/// Queue a batch; returns the job id. Poll `cmd_convert_status` for progress.
#[tauri::command]
pub async fn cmd_convert_start(request: castudio_core::convert::Request) -> Result<String, StudioError> {
    tokio::task::spawn_blocking(move || castudio_core::convert::start(request))
        .await
        .map_err(|e| StudioError::Media(e.to_string()))?
}

#[tauri::command]
pub fn cmd_convert_status(id: String) -> Result<castudio_core::convert::JobState, StudioError> {
    castudio_core::convert::status(&id)
}

#[tauri::command]
pub fn cmd_convert_cancel(id: String) -> Result<(), StudioError> {
    castudio_core::convert::cancel(&id)
}

/// Open a converted file, or the job's output folder (only paths a job produced).
#[tauri::command]
pub fn cmd_convert_open(path: String) -> Result<(), StudioError> {
    castudio_core::convert::open_path(&path)
}
