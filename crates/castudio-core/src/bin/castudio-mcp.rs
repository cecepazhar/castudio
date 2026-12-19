//! castudio-mcp: Shorts Studio for agents.
//!   castudio-mcp                      MCP server on stdio (add it to Claude Code / Hermes)
//!   castudio-mcp tools                list the tools
//!   castudio-mcp call <tool> [json]   run one tool and print the JSON result
use castudio_core::shorts::{api, mcp};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("serve") | Some("mcp") => {
            // a long-lived server also works the queue, so jobs run even when the app is closed
            castudio_core::queue::start_workers();
            mcp::serve()
        }
        Some("--version") | Some("-V") => println!("castudio-mcp {}", env!("CARGO_PKG_VERSION")),
        Some("tools") => {
            for t in api::tools() {
                println!("{:<24} {}", t.name, t.description);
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
            eprintln!("unknown command '{x}' (serve | tools | call <tool> [json])");
            std::process::exit(2);
        }
    }
}
