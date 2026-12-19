#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V" || a == "-v") {
        println!("castudio {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // `castudio mcp`: serve CAStudio to Claude Code / Hermes / OpenClaw over stdio instead of opening the window
    if args.get(1).map(String::as_str) == Some("mcp") {
        castudio_core::queue::start_workers();
        castudio_core::mcp::serve();
        return;
    }
    castudio_app_lib::run();
}
