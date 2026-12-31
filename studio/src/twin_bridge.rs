//! Phase 9 Cross-Process Live GUI Twin IPC Bridge (`solid-studio-twin/1.0`).
//!
//! Exposes the currently running Solid Studio Makepad desktop window over a loopback-only
//! (`127.0.0.1:<ephemeral>`) authenticated JSONL TCP socket, enabling ANY external MCP client
//! (`solid-mcp` `studio_live_twin_call`), CLI script, or hardware/ROS2 bridge to live-drive
//! the desktop 3D viewport, stream real robot joint encoder telemetry, capture live screenshots,
//! and inspect the shared Human+Agent Action Journal!

use crate::paths;
use makepad_widgets::SignalToUI;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub struct LiveTwinRequest {
    pub cmd: String,
    pub tool: String,
    pub arguments: Value,
    pub reply_tx: Sender<Value>,
}

pub struct LiveTwinBridge {
    pub port: u16,
    pub token: String,
    pub endpoint_path: PathBuf,
    rx: Receiver<LiveTwinRequest>,
    shutdown: Arc<AtomicBool>,
    pub handled_requests: Arc<AtomicU64>,
}

fn generate_session_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let pid = std::process::id() as u64;
    let stack_hint = (&nanos as *const u64) as usize as u64;
    // SplitMix64 mixing for a strong unpredictable per-process session secret (zero external crates)
    let mut z = nanos ^ pid.rotate_left(17) ^ stack_hint.rotate_left(31) ^ 0x9e37_79b9_7f4a_7c15;
    let mix = |mut x: u64| -> u64 {
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    };
    z = mix(z);
    let z2 = mix(z.wrapping_add(0x9e37_79b9_7f4a_7c15));
    format!("{z:016x}{z2:016x}")
}

pub fn default_live_twin_descriptor_path() -> PathBuf {
    if let Some(p) = std::env::var_os("SOLID_LIVE_TWIN_FILE").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    paths::v2_cache_dir().join("live_twin.json")
}

fn handle_client(
    mut stream: TcpStream,
    expected_token: &str,
    req_tx: &Sender<LiveTwinRequest>,
    handled: &Arc<AtomicU64>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let reader_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(reader_stream);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let reply = match serde_json::from_str::<Value>(line.trim()) {
        Err(e) => json!({ "ok": false, "error": format!("Invalid JSONL twin request: {e}") }),
        Ok(msg) => {
            let tok = msg.get("token").and_then(Value::as_str).unwrap_or("");
            if tok != expected_token {
                json!({ "ok": false, "error": "Unauthorized live twin token" })
            } else {
                let cmd = msg
                    .get("cmd")
                    .and_then(Value::as_str)
                    .unwrap_or("tool_call")
                    .to_string();
                let tool = msg
                    .get("tool")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let arguments = msg
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| msg.clone());
                let (reply_tx, reply_rx) = mpsc::channel();
                if req_tx
                    .send(LiveTwinRequest {
                        cmd,
                        tool,
                        arguments,
                        reply_tx,
                    })
                    .is_err()
                {
                    json!({ "ok": false, "error": "Solid Studio UI event loop closed" })
                } else {
                    SignalToUI::set_ui_signal();
                    match reply_rx.recv_timeout(Duration::from_secs(30)) {
                        Ok(val) => {
                            handled.fetch_add(1, Ordering::Relaxed);
                            val
                        }
                        Err(_) => {
                            json!({ "ok": false, "error": "Timed out waiting for Solid Studio UI thread" })
                        }
                    }
                }
            }
        }
    };
    let mut out = serde_json::to_string(&reply).unwrap_or_else(|_| "{\"ok\":false}".into());
    out.push('\n');
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.flush();
}

impl LiveTwinBridge {
    /// Start the loopback TCP live twin bridge and publish its discovery descriptor.
    pub fn start_with_path(endpoint_path: PathBuf) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("Failed to bind live twin loopback socket: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| e.to_string())?
            .port();
        let _ = listener.set_nonblocking(true);

        let token = generate_session_token();
        if let Some(parent) = endpoint_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let descriptor = json!({
            "protocol": "solid-studio-twin/1.0",
            "pid": std::process::id(),
            "host": "127.0.0.1",
            "port": port,
            "token": token,
        });
        let tmp = endpoint_path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(&descriptor).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
        let _ = std::fs::rename(&tmp, &endpoint_path);

        let (tx, rx) = mpsc::channel();
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_bg = Arc::clone(&shutdown);
        let handled = Arc::new(AtomicU64::new(0));
        let handled_bg = Arc::clone(&handled);
        let expected_token = token.clone();

        let _ = thread::Builder::new()
            .name("solid-live-twin-ipc".into())
            .spawn(move || {
                while !shutdown_bg.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let tok = expected_token.clone();
                            let req_tx = tx.clone();
                            let h = Arc::clone(&handled_bg);
                            thread::spawn(move || handle_client(stream, &tok, &req_tx, &h));
                        }
                        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(35));
                        }
                        Err(_) => break,
                    }
                }
            });

        Ok(Self {
            port,
            token,
            endpoint_path,
            rx,
            shutdown,
            handled_requests: handled,
        })
    }

    /// Start the default live twin bridge (auto-disabled during unit tests unless explicitly called).
    pub fn start_default() -> Option<Self> {
        if cfg!(test) && std::env::var_os("SOLID_LIVE_TWIN_FILE").is_none() {
            return None;
        }
        Self::start_with_path(default_live_twin_descriptor_path()).ok()
    }

    pub fn drain_requests(&self) -> Vec<LiveTwinRequest> {
        let mut out = Vec::new();
        while let Ok(req) = self.rx.try_recv() {
            out.push(req);
        }
        out
    }

    pub fn handled_count(&self) -> u64 {
        self.handled_requests.load(Ordering::Relaxed)
    }

    pub fn endpoint_display(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }
}

impl Drop for LiveTwinBridge {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        cleanup_descriptor_if_owned(&self.endpoint_path, std::process::id());
    }
}

fn cleanup_descriptor_if_owned(path: &Path, my_pid: u32) {
    if let Ok(raw) = std::fs::read_to_string(path) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if v.get("pid").and_then(Value::as_u64) == Some(my_pid as u64) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_twin_ipc_enforces_token_and_roundtrips_json_over_loopback() {
        let tmp = std::env::temp_dir().join(format!(
            "solid_live_twin_test_{}.json",
            std::process::id()
        ));
        let bridge = LiveTwinBridge::start_with_path(tmp.clone()).unwrap();
        assert!(tmp.is_file());

        // 1. Unauthorized token is rejected immediately
        let mut s_bad = TcpStream::connect(("127.0.0.1", bridge.port)).unwrap();
        writeln!(s_bad, "{}", json!({"token":"wrong","cmd":"tool_call","tool":"studio_inspect_model"})).unwrap();
        let mut line = String::new();
        BufReader::new(s_bad).read_line(&mut line).unwrap();
        let resp_bad: Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(resp_bad["ok"], false);

        // 2. Authorized request arrives on UI queue and receives live reply!
        let port = bridge.port;
        let tok = bridge.token.clone();
        let client = thread::spawn(move || {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            writeln!(
                s,
                "{}",
                json!({
                    "token": tok,
                    "cmd": "tool_call",
                    "tool": "studio_inspect_model",
                    "arguments": {"include_parts": false}
                })
            )
            .unwrap();
            let mut rline = String::new();
            BufReader::new(s).read_line(&mut rline).unwrap();
            serde_json::from_str::<Value>(rline.trim()).unwrap()
        });

        let mut got = None;
        for _ in 0..80 {
            let reqs = bridge.drain_requests();
            if let Some(req) = reqs.into_iter().next() {
                assert_eq!(req.tool, "studio_inspect_model");
                let _ = req.reply_tx.send(json!({"ok": true, "echo": "live_gui_ok"}));
                got = Some(());
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(got.is_some(), "expected IPC request on bridge queue");
        let resp_ok = client.join().unwrap();
        assert_eq!(resp_ok["ok"], true);
        assert_eq!(resp_ok["echo"], "live_gui_ok");
        assert_eq!(bridge.handled_count(), 1);

        drop(bridge);
        assert!(!tmp.exists(), "descriptor file should be cleaned up on drop");
    }
}
