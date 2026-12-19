//! castudio-mcp: all of CAStudio for agents (Claude Code, Hermes, OpenClaw, n8n through the CLI).
//!   castudio-mcp                      MCP server on stdio (add it to Claude Code / Hermes)
//!   castudio-mcp http                 the local HTTP server (REST + MCP over HTTP at /mcp) and the queue, without the app
//!   castudio-mcp tools                list the tools
//!   castudio-mcp call <tool> [json]   run one tool and print the JSON result
use castudio_core::{api, mcp};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("serve") | Some("mcp") => {
            // a long-lived server also works the queue, so jobs run even when the app is closed
            castudio_core::queue::start_workers();
            mcp::serve()
        }
        Some("http") => {
            castudio_core::queue::start_workers();
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            rt.block_on(async {
                castudio_core::automation::inbound_server::start_inbound_listener_if_needed();
                eprintln!("castudio-mcp http: listening on {} (MCP at /mcp, REST at /api/v1)", castudio_core::automation::inbound_server::listen_addr());
                loop {
                    tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                }
            });
        }
        Some("--version") | Some("-V") => println!("castudio-mcp {}", env!("CARGO_PKG_VERSION")),
        Some("tools") => {
            for t in api::tools() {
                let d: String = t.description.chars().take(110).collect();
                println!("{:<26} {:<9} {}", t.name, t.studio, d);
            }
        }
        Some("call") => {
            let Some(tool) = args.get(1) else {
                eprintln!("usage: castudio-mcp call <tool> [json-args]");
                std::process::exit(2);
            };
            let a = args.get(2).map(|s| serde_json::from_str(s).unwrap_or_else(|e| {
                eprintln!("arguments are not JSON: {e}");
                std::process::exit(2)
            })).unwrap_or(serde_json::json!({}));
            match api::call(tool, a) {
                Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        }
        Some(x) => {
            eprintln!("unknown command '{x}' (serve | http | tools | call <tool> [json])");
            std::process::exit(2);
        }
    }
}
