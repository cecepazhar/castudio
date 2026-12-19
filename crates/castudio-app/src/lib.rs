mod commands;
mod splash;
mod window;

use tauri::Builder;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[allow(unused_mut)]
    let mut builder = Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init());

    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    {
        builder = builder.plugin(tauri_plugin_process::init());
    }

    builder
        // splash.html loaded -> only now show the splash window, so it never flashes blank
        .on_page_load(|webview, payload| {
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) && webview.label() == splash::LABEL {
                use tauri::Manager;
                splash::page_loaded(webview.app_handle());
            }
        })
        .invoke_handler(tauri::generate_handler![
            // Window controls
            commands::window_minimize,
            commands::window_maximize,
            commands::window_close,
            commands::window_start_dragging,
            // Projects & Bible
            commands::cmd_list_projects,
            commands::cmd_create_project,
            commands::cmd_get_project,
            commands::cmd_update_project,
            commands::cmd_delete_project,
            commands::cmd_get_bible,
            commands::cmd_save_bible,
            // Documents & Blocks
            commands::cmd_list_documents,
            commands::cmd_create_document,
            commands::cmd_get_document,
            commands::cmd_update_document,
            commands::cmd_get_blocks,
            commands::cmd_save_blocks,
            commands::cmd_delete_document,
            // AI Generators
            commands::cmd_generate_ai,
            commands::cmd_generate_ebook_outline,
            commands::cmd_generate_carousel,
            commands::cmd_generate_reels,
            // Exports
            commands::cmd_export_markdown,
            commands::cmd_export_html,
            commands::cmd_export_epub,
            commands::cmd_export_project,
            // Prompts
            commands::cmd_list_prompts,
            commands::cmd_create_prompt,
            commands::cmd_toggle_prompt_favorite,
            commands::cmd_delete_prompt,
            // Settings
            commands::cmd_get_ai_settings,
            commands::cmd_save_ai_settings,
            // Omni-Channel Repurposing Engine
            commands::cmd_fetch_youtube_content,
            commands::cmd_create_campaign,
            commands::cmd_get_campaign,
            commands::cmd_list_campaigns,
            commands::cmd_run_repurpose,
            commands::cmd_update_asset,
            commands::cmd_set_asset_status,
            commands::cmd_queue_campaign,
            commands::cmd_delete_campaign,
            // Automation, Drip Scheduling & Dispatcher Commands
            commands::cmd_create_schedule,
            commands::cmd_create_drip_batch,
            commands::cmd_list_schedules,
            commands::cmd_cancel_schedule,
            commands::cmd_trigger_instant_dispatch,
            commands::cmd_save_publishing_channel,
            commands::cmd_list_publishing_channels,
            commands::cmd_test_channel_connection,
            // Shorts Studio
            commands::cmd_shorts_call,
            commands::cmd_call,
            commands::cmd_assets_allow,
            commands::cmd_shorts_settings_get,
            commands::cmd_shorts_settings_save,
            commands::cmd_agent_settings_get,
            commands::cmd_agent_settings_save,
            commands::cmd_agent_models,
            commands::cmd_ai_models,
            commands::cmd_app_version,
            commands::cmd_splash_step,
            commands::cmd_splash_ready,
            commands::cmd_shorts_chat,
            commands::cmd_shorts_chat_transcript,
            commands::cmd_shorts_connect_info,
            commands::cmd_shorts_export_file,
            commands::cmd_shorts_read_text,
            commands::cmd_shorts_reveal,
            // E-Book Studio <-> fathbook
            commands::cmd_ebook_settings_get,
            commands::cmd_ebook_settings_save,
            commands::cmd_ebook_doctor,
            commands::cmd_ebook_chapters,
            commands::cmd_ebook_move_chapter,
            commands::cmd_ebook_meta_get,
            commands::cmd_ebook_publish,
            commands::cmd_ebook_build,
            commands::cmd_ebook_status,
            commands::cmd_ebook_books,
            commands::cmd_ebook_import,
            commands::cmd_ebook_open,
            // Pitch decks, proposals & SPK
            commands::cmd_docbrand_get,
            commands::cmd_docbrand_save,
            commands::cmd_pitch_list,
            commands::cmd_pitch_starter,
            commands::cmd_pitch_set_template,
            commands::cmd_pitch_inventory,
            commands::cmd_pitch_clone,
            commands::cmd_pitch_render,
            commands::cmd_pitch_export,
            commands::cmd_pitch_open,
            // Convert Studio
            commands::cmd_convert_doctor,
            commands::cmd_convert_probe,
            commands::cmd_convert_start,
            commands::cmd_convert_status,
            commands::cmd_convert_cancel,
            commands::cmd_convert_open,
        ])
        .setup(|app| {
            // let the Shorts page show its videos and covers (asset protocol), only from the Shorts folder
            {
                use tauri::Manager;
                let _ = app.asset_protocol_scope().allow_directory(castudio_core::shorts::shorts_root(), true);
                // Audio Studio's library, and converted / exported files the pages play or show
                let _ = app.asset_protocol_scope().allow_directory(castudio_core::audio::root(), true);
                let _ = app.asset_protocol_scope().allow_directory(castudio_core::convert::default_out_dir(), true);
                // and images/sounds from the CAForge asset folder (Asset Library), when its disk is plugged in
                let loc = castudio_core::assets::locate();
                if let (true, Some(root)) = (loc.mounted, loc.root) {
                    let _ = app.asset_protocol_scope().allow_directory(root, true);
                }
            }
            // Start Tokio cron worker and local Axum inbound listener on 127.0.0.1:20130.
            // setup() runs outside any Tokio runtime, so enter Tauri's: without it both were skipped.
            tauri::async_runtime::block_on(async {
                castudio_core::automation::init_automation_subsystem();
            });
            // The job queue (Shorts steps, conversions, book builds, audio, exports) runs in this process.
            castudio_core::queue::start_workers();
            // The main window starts hidden (tauri.conf.json); the splash shows it when the UI is ready.
            if !splash::create(app) {
                splash::show_main(app.handle());
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running CAStudio application");
}
