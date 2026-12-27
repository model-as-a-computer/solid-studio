use solid_cli::mcp::McpServer;
use std::io::{self, BufRead, Write};

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let mut server = McpServer::default();

    for line_res in stdin.lock().lines() {
        let line = match line_res {
            Ok(l) => l,
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<serde_json::Value>(trimmed) {
            Ok(msg) => {
                if let Some(resp) = server.handle_message(&msg) {
                    if let Ok(serialized) = serde_json::to_string(&resp) {
                        let _ = writeln!(out, "{}", serialized);
                        let _ = out.flush();
                    }
                }
            }
            Err(err) => {
                let err_resp = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": {
                        "code": -32700,
                        "message": format!("Parse error: {}", err)
                    }
                });
                let _ = writeln!(out, "{}", err_resp);
                let _ = out.flush();
            }
        }
    }
}
