//! Studio's asynchronous MCP bridge associates every tool reply with its
//! request and document epoch. Only read-only inspections are resumed
//! after a verified reload. Chat has a separate cancellation channel.
#[path="mcp_transport.rs"]
mod mcp_transport;
use mcp_transport::{budget,Generation,Worker};
use std::sync::{Arc,atomic::{AtomicU64,Ordering}};
use crate::paths;
use makepad_widgets::{Cx, SignalToUI};
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};

const OCTOS_TIMEOUT_SECS: f64 = 45.0;

#[derive(Clone, Debug)]
pub enum BridgeEvent {
    McpStatus {
        connected: bool,
        tool_count: usize,
        tools: HashSet<String>,
        server_name: String,
        checkpoints: bool,
    },
    McpToolDone {
        request_id: u64,
        tool: String,
        ok: bool,
        payload_text: String,
        project_epoch: u64,
    },
    LlmReply {
        req_id: u64,
        project_epoch: u64,
        reply: String,
        from_real_octos: bool,
    },
}

use solid_domain::storage::DocumentScope;

// The private child can read the selected document without exposing a tool
// for remote callers to add paths. Each RPC receives its own epoch's scope.
struct ScopeFile(PathBuf);
impl ScopeFile {
    fn create() -> std::io::Result<Self> {
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default().as_nanos();
        let folder = std::env::temp_dir().join(format!("studio-scope-{}-{id}",std::process::id()));
        let mut dir = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dir.mode(0o700);
        }
        dir.create(&folder)?;
        Ok(Self(folder.join("document.json")))
    }
    fn set(&self, scope: &DocumentScope) -> std::io::Result<()> {
        solid_domain::storage::atomic_write(&self.0,&serde_json::to_vec(scope)?)
    }
}
impl Drop for ScopeFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        if let Some(dir) = self.0.parent() { let _ = std::fs::remove_dir(dir); }
    }
}

enum McpWorkerCmd {
    CallTool {
        scope: DocumentScope,
        request_id: u64,
        tool: String,
        args_json: String,
        project_epoch: u64,
    },
    Shutdown,
}

pub struct OctosBridge {
    pub(crate) document: DocumentScope,
    mcp_tx: Option<Sender<McpWorkerCmd>>,
    worker: Option<std::thread::JoinHandle<()>>,
    generation:Generation,
    event_rx: Receiver<BridgeEvent>,
    event_tx: Sender<BridgeEvent>,
    pub mcp_connected: bool,
    pub checkpoints: bool,
    next_mcp_id: std::cell::Cell<u64>,
    retry_left: bool,
    pub mcp_tool_count: usize,
    pub mcp_tools: HashSet<String>,
    pub octos_bin: Option<PathBuf>,
    pub solid_mcp_bin: Option<PathBuf>,
    pub thinking: bool,
    thinking_started_at: f64,
    active_req_id: u64,
    pub project_epoch: u64,
    llm_cancel_tx: Option<Sender<()>>,
    pub last_mcp_trace: String,
}

impl Default for OctosBridge {
    fn default() -> Self {
        Self::start()
    }
}

impl OctosBridge {
    pub fn start() -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        let solid_mcp_bin = paths::resolve_solid_mcp_bin();
        let octos_bin = paths::resolve_octos_bin();

        let generation=Arc::new(AtomicU64::new(1));
        let mut worker=None;
        let mcp_tx = solid_mcp_bin.clone().and_then(|bin|{
            let (cmd_tx, cmd_rx) = mpsc::channel();
            let ev_tx = event_tx.clone();
            let epoch=generation.clone();
            std::thread::Builder::new()
                .name("solid-mcp-bridge".into())
                .spawn(move || run_mcp_worker(bin, cmd_rx, ev_tx,epoch)).ok().map(|handle|{worker=Some(handle);cmd_tx})
        });
        if mcp_tx.is_none(){
            let _ = event_tx.send(BridgeEvent::McpStatus {
                connected: false,
                tool_count: 0,
                tools: HashSet::new(),
                server_name: "local-engine".into(),
                checkpoints: false,
            });
        }

        Self {
            document: Default::default(),
            generation,
            worker,
            mcp_tx,
            checkpoints: false,
            retry_left: true,
            next_mcp_id: std::cell::Cell::new(3),
            event_rx,
            event_tx,
            mcp_connected: false,
            mcp_tool_count: 0,
            mcp_tools: HashSet::new(),
            octos_bin,
            solid_mcp_bin,
            thinking: false,
            thinking_started_at: 0.0,
            active_req_id: 0,
            project_epoch: 1,
            llm_cancel_tx: None,
            last_mcp_trace: String::new(),
        }
    }

    /// Increment monotonic `project_epoch` and cancel+reap any in-flight `octos` child process
    /// so late responses from an old project can NEVER mutate the newly opened project!
    pub fn cancel_and_bump_epoch(&mut self) -> u64 {
        self.document = Default::default();
        self.project_epoch = self.project_epoch.wrapping_add(1).max(1);
        self.generation.store(self.project_epoch,Ordering::Release);
        self.active_req_id = self.active_req_id.wrapping_add(1);
        self.thinking = false;
        if let Some(tx) = self.llm_cancel_tx.take() {
            let _ = tx.send(());
        }
        self.project_epoch
    }

    pub fn has_tool(&self, name: &str) -> bool {
        self.mcp_tools.contains(name)
    }

    /// Fire a structured `solid-mcp` JSON-RPC 2.0 `tools/call` asynchronously tagged with `project_epoch`.
    pub fn call_mcp_tool(&self, tool: &str, args_json: &str) -> u64 {
        let request_id = self.next_mcp_id.get();
        self.next_mcp_id.set(request_id.wrapping_add(1).max(3));
        if let Some(tx) = &self.mcp_tx {
            if tx.send(McpWorkerCmd::CallTool {
                scope: self.document.clone(),
                request_id,
                tool: tool.to_string(),
                args_json: args_json.to_string(),
                project_epoch: self.project_epoch,
            }).is_ok() {
                return request_id;
            }
        }
        let _ = self.event_tx.send(BridgeEvent::McpToolDone {
            request_id, tool: tool.into(), ok: false,
            payload_text: "引擎未连接".into(), project_epoch: self.project_epoch,
        });
        SignalToUI::set_ui_signal();
        request_id
    }

    /// Trigger any of the 7 v3.0 `solid-mcp` engineering tools when available on the live server.
    pub fn call_v3_tool_if_available(&self, tool: &str, args_json: &str) -> bool {
        if self.has_tool(tool) {
            self.call_mcp_tool(tool, args_json);
            true
        } else {
            false
        }
    }

    /// Dispatch a natural-language question to real `octos chat --no-session-persistence`
    /// on a cancellable background thread that kills & reaps its child on timeout or project switch.
    pub fn ask_octos_async(&mut self, studio_context: String, user_prompt: String) {
        // Cancel any previous in-flight octos child process cleanly before spawning a new one
        if let Some(tx) = self.llm_cancel_tx.take() {
            let _ = tx.send(());
        }
        self.active_req_id += 1;
        let req_id = self.active_req_id;
        let epoch = self.project_epoch;
        self.thinking = true;
        self.thinking_started_at = Cx::monotonic_now();
        let ev_tx = self.event_tx.clone();
        let octos_bin = self.octos_bin.clone();
        let cwd = paths::solidworks_home();
        let (cancel_tx, cancel_rx) = mpsc::channel();
        self.llm_cancel_tx = Some(cancel_tx);

        let _ = std::thread::Builder::new()
            .name("octos-chat-v3-worker".into())
            .spawn(move || {
                if let Some((reply, from_real)) = run_octos_oneshot_cancellable(
                    octos_bin.as_deref(),
                    &cwd,
                    &studio_context,
                    &user_prompt,
                    cancel_rx,
                ) {
                    let _ = ev_tx.send(BridgeEvent::LlmReply {
                        req_id,
                        project_epoch: epoch,
                        reply,
                        from_real_octos: from_real,
                    });
                    SignalToUI::set_ui_signal();
                }
            });
    }

    pub fn starting(&self)->bool{!self.mcp_connected && self.mcp_tx.is_some()}

    /// One automatic restart per working session. A failed handshake or a
    /// model which aborts on load must leave a usable explicit retry.
    pub fn retry(&mut self)->bool{
        if self.mcp_connected||self.mcp_tx.is_some(){return false}
        let Some(bin)=paths::resolve_solid_mcp_bin() else{return false};
        self.solid_mcp_bin=Some(bin.clone());
        let (tx,rx)=mpsc::channel();
        let events=self.event_tx.clone();
        let epoch=self.generation.clone();
        let Ok(handle)=std::thread::Builder::new().name("solid-mcp-reconnect".into())
            .spawn(move||run_mcp_worker(bin,rx,events,epoch)) else{return false};
        self.worker=Some(handle);
        self.mcp_tx=Some(tx);
        true
    }

    /// Drain all non-blocking bridge events on the UI thread, enforcing strict `project_epoch`
    /// isolation and killing+reaping any timed-out child process!
    pub fn poll_events(&mut self) -> Vec<BridgeEvent> {
        let mut out = Vec::new();
        // A worker that unwinds before reporting a channel failure would
        // otherwise strand every request in the starting or connected state.
        if let Some(worker) = self.worker.take_if(|w| w.is_finished()) {
            if worker.join().is_err() {
                let _ = self.event_tx.send(BridgeEvent::McpStatus {
                    connected: false,
                    tool_count: 0,
                    tools: HashSet::new(),
                    server_name: "solid-mcp".into(),
                    checkpoints: false,
                });
            }
        }
        while let Ok(ev) = self.event_rx.try_recv() {
            match &ev {
                BridgeEvent::McpStatus {
                    connected,
                    tool_count,
                    tools,
                    checkpoints,
                    ..
                } => {
                    self.mcp_connected = *connected;
                    self.checkpoints = *checkpoints;
                    if !*connected {
                        self.mcp_tx=None;
                        if self.retry_left{
                            self.retry_left=false;
                            self.retry();
                        }
                    }
                    self.mcp_tool_count = *tool_count;
                    self.mcp_tools = tools.clone();
                    out.push(ev);
                }
                BridgeEvent::McpToolDone {
                    tool,
                    ok,
                    project_epoch,
                    ..
                } => {
                    if *project_epoch != self.project_epoch {
                        continue; // Drop stale MCP reply from previous project epoch!
                    }
                    if *ok && tool=="cad_load_assembly" {self.retry_left=true;}
                    self.last_mcp_trace = if *ok {
                        format!("MCP {tool} ✓")
                    } else {
                        format!("MCP {tool} (未通过/回退)")
                    };
                    out.push(ev);
                }
                BridgeEvent::LlmReply {
                    req_id,
                    project_epoch,
                    ..
                } => {
                    if *project_epoch != self.project_epoch || *req_id != self.active_req_id {
                        continue; // Drop stale LLM reply from superseded request or old project!
                    }
                    self.thinking = false;
                    self.llm_cancel_tx = None;
                    out.push(ev);
                }
            }
        }
        if self.thinking && (Cx::monotonic_now() - self.thinking_started_at) >= OCTOS_TIMEOUT_SECS {
            self.thinking = false;
            self.active_req_id += 1;
            if let Some(tx) = self.llm_cancel_tx.take() {
                let _ = tx.send(()); // Immediately kill & reap timed-out octos child process!
            }
            out.push(BridgeEvent::LlmReply {
                req_id: self.active_req_id,
                project_epoch: self.project_epoch,
                reply: "Octos 实时模型响应超过 45 秒已安全终止并切回本地引擎直驱；你仍可随时发送工艺评估、壁厚反算、基准锁死与导出指令。".to_string(),
                from_real_octos: false,
            });
        }
        out
    }

    pub fn connection_badge(&self) -> String {
        if self.starting(){return "连接中…".into()}
        if !self.mcp_connected{return "引擎离线".into()}
        if self.thinking{return "思考中…".into()}
        format!("MCP {}",self.mcp_tool_count)
    }
}

impl OctosBridge {
    /// Wait for the private worker group to be reaped before Makepad leaves
    /// its event loop. A detached pipe reader cannot finish an active export.
    pub fn shutdown(&mut self) {
        self.generation.store(0,Ordering::Release);
        if let Some(tx) = self.llm_cancel_tx.take() {
            let _ = tx.send(());
        }
        if let Some(tx) = self.mcp_tx.take() {
            let _ = tx.send(McpWorkerCmd::Shutdown);
        }
        if let Some(worker)=self.worker.take(){let _=worker.join();}
        self.mcp_connected=false;
    }
}

impl Drop for OctosBridge {
    fn drop(&mut self) { self.shutdown(); }
}

pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn parse_tools(line: &str) -> (HashSet<String>, bool) {
    let empty=||(HashSet::new(),false);
    let Ok(reply)=serde_json::from_str::<serde_json::Value>(line) else{return empty()};
    if reply["jsonrpc"]!="2.0" || reply["id"]!=2 || reply.get("error").is_some() ||
        !reply["result"]["nextCursor"].is_null() {
        return empty()
    }
    let Some(tools)=reply["result"]["tools"].as_array() else{return empty()};
    let mut names=HashSet::new();
    let mut checkpoints=false;
    for item in tools{
        let Some(name)=item["name"].as_str().filter(|n|!n.trim().is_empty()) else{return empty()};
        if item["inputSchema"]["type"]!="object" || !names.insert(name.to_owned()){
            return empty()
        }
        if name=="project_save"{
            checkpoints=item["inputSchema"]["properties"]["workspace"].is_object();
        }
    }
    (names,checkpoints)
}

fn parse_response(line: &str, expected: u64) -> (bool, String) {
    let Ok(reply) = serde_json::from_str::<serde_json::Value>(line) else {
        return (false, "引擎返回的内容无法读取".into());
    };
    if reply["id"] != expected {
        return (false, "引擎响应编号不匹配".into());
    }
    if let Some(error) = reply.get("error") {
        return (false, error.to_string());
    }
    let result = &reply["result"];
    // A structured response is authoritative. Some MCP servers return only a
    // human summary in content, or omit the text mirror entirely.
    if let Some(obj)=result.get("structuredContent").filter(|v|!v.is_null()){
        return (result.get("isError").is_none_or(|v|v==false),obj.to_string())
    }
    let Some(text) = result["content"][0]["text"].as_str() else {
        return (false, "引擎未返回工具结果".into());
    };
    (result.get("isError").is_none_or(|v| v == false), text.to_owned())
}

fn run_mcp_worker(bin: PathBuf, cmd_rx: Receiver<McpWorkerCmd>, ev_tx: Sender<BridgeEvent>,generation:Generation) {
    let disconnected = || {
        let _ = ev_tx.send(BridgeEvent::McpStatus {
            connected: false, tool_count: 0, tools: HashSet::new(),
            checkpoints: false, server_name: "solid-mcp".into(),
        });
        SignalToUI::set_ui_signal();
    };
    loop {
    let mut command=Command::new(&bin);
    // Navigation events belong to this desktop's journal. Opening another
    // person's project must work without write access to their archive.
    let Ok(authority) = ScopeFile::create() else { disconnected(); return; };
    command.env("SOLID_STUDIO_CLIENT","1").env("SOLID_MCP_DOCUMENT",&authority.0);
    let Ok(mut worker)=Worker::spawn(command,generation.clone())else{
        disconnected();
        return;
    };
    let run = || -> std::io::Result<()> {
        let hello = worker.exchange(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"solid-studio","version":"3.0.0"}}}"#,budget("initialize"))?;
        let response: serde_json::Value = serde_json::from_str(&hello)?;
        if response["id"] != 1 || !response["result"].is_object() {
            return Err(std::io::Error::other("握手失败"));
        }
        let list = worker.exchange(concat!(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n", r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#),budget("tools/list"))?;
        let (tools, checkpoints) = parse_tools(&list);
        if tools.is_empty() {
            return Err(std::io::Error::other("未发现可用工具"));
        }
        let _ = ev_tx.send(BridgeEvent::McpStatus {
            connected: true, tool_count: tools.len(), tools, checkpoints, server_name: "solid-mcp".into(),
        });
        SignalToUI::set_ui_signal();
        loop {
            let command=match cmd_rx.recv_timeout(std::time::Duration::from_millis(280)){
                Ok(cmd)=>cmd,
                Err(mpsc::RecvTimeoutError::Disconnected)=>break,
                Err(mpsc::RecvTimeoutError::Timeout)=>{
                    if worker.exited()?{return Err(std::io::Error::other("引擎已退出"));}
                    continue
                }
            };
            let McpWorkerCmd::CallTool{request_id,tool,args_json,project_epoch,scope}=command else{break};
            if project_epoch!=generation.load(Ordering::Acquire){continue}
            authority.set(&scope)?;
            let req = format!(
                "{{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"tools/call\",\"params\":{{\"name\":\"{}\",\"arguments\":{}}}}}",
                request_id, json_escape(&tool), if args_json.trim().is_empty() { "{}" } else { &args_json }
            );
            let reply = worker.exchange_for(&req,budget(&tool),Some(project_epoch))
                .and_then(|line| checked_reply(line, request_id));
            let (ok, payload_text) = match &reply {
                Ok(line) => parse_response(line, request_id),
                Err(e) => (false, format!("引擎连接中断：{e}")),
            };
            let _ = ev_tx.send(BridgeEvent::McpToolDone {
                request_id, tool, ok, payload_text, project_epoch,
            });
            SignalToUI::set_ui_signal();
            reply?;
        }
        Ok(())
    };
    let result = { let mut run = run; run() };
    drop(worker);
    if generation.load(Ordering::Acquire) == 0 { return; }
    if result.as_ref().is_err_and(|e|e.kind()==std::io::ErrorKind::Interrupted) {
        // Preserve the queue for the new epoch, discard the old worker and
        // perform a fresh handshake before consuming another command.
        continue;
    }
    if result.is_err(){ disconnected(); }
    return;
    }
}

fn checked_reply(line: String, expected: u64) -> std::io::Result<String> {
    let reply: serde_json::Value = serde_json::from_str(&line)?;
    if reply["jsonrpc"] != "2.0" || reply["id"].as_u64()!=Some(expected)
        || reply.get("error").is_some()==reply.get("result").is_some() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,"引擎响应编号或格式不匹配"));
    }
    Ok(line)
}

fn strip_ansi(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                let _ = chars.next();
                for ch in chars.by_ref() {
                    if ('@'..='~').contains(&ch) {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn run_octos_oneshot_cancellable(
    octos_bin: Option<&std::path::Path>,
    cwd: &std::path::Path,
    studio_context: &str,
    user_prompt: &str,
    cancel_rx: Receiver<()>,
) -> Option<(String, bool)> {
    let Some(bin) = octos_bin else {
        return Some((
            format!(
                "当前环境未检测到 octos 命令行（已启用本地通用 CAD 引擎直驱）。可直接输入「按200台选最优工艺」「反算壁厚」「锁死主基准」「检查变形干涉」等指令。\n（实时上下文：{studio_context}）"
            ),
            false,
        ));
    };

    let full_prompt = format!(
        "你是通用硬件生成式设计工作台 Solid Studio v3.0 的内置工程副驾驶 Octos。请严格基于当前载入的真实 CAD 上下文用简洁中文（3~5 行以内）直接回答工程问题，严禁编造无关产品数据。\n当前工作台上下文：{studio_context}\n用户问题：{user_prompt}"
    );

    let mut cmd = Command::new(bin);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let child = match cmd.arg("chat")
        .arg("--no-session-persistence")
        .arg("--max-iterations")
        .arg("3")
        .arg("--cwd")
        .arg(cwd)
        .arg(&full_prompt)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return Some((
                format!("无法启动 Octos 实时对话（{e}），已自动回退本地引擎直驱。"),
                false,
            ));
        }
    };

    let output = match mcp_transport::chat_output(child, cancel_rx) {
        Ok(Some(output)) => output,
        Ok(None) => return None,
        Err(e) => return Some((format!("Octos 输出读取失败（{e}），已自动回退本地引擎直驱。"),false)),
    };
    let stdout = strip_ansi(&String::from_utf8_lossy(&output.stdout));
    let trimmed = stdout.trim();
    if output.status.success() && !trimmed.is_empty() {
        let clipped: String = trimmed.chars().take(640).collect();
        return Some((clipped, true));
    }

    let stderr = strip_ansi(&String::from_utf8_lossy(&output.stderr));
    let first_err = stderr
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("模型未配置或网络离线");
    Some((
        format!(
            "Octos 实时模型暂不可用（{}），已无缝保持本地通用 CAD 直驱；可继续发指令评估工艺、反算壁厚、锁死基准或复验装配合格率。",
            first_err.chars().take(80).collect::<String>()
        ),
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_tool_contract_matches_the_whole_response() {
        let bin=paths::resolve_solid_mcp_bin().expect("matching engine");
        let worker=Worker::spawn(Command::new(bin),Arc::new(AtomicU64::new(1))).unwrap();
        let hello=worker.exchange(r#"{"jsonrpc":"2.0","method":"initialize","id":1,"params":{}}"#,budget("initialize")).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&hello).unwrap()["id"],1);
        let response=worker.exchange(r#"{"jsonrpc":"2.0","method":"tools/list","id":2,"params":{}}"#,budget("tools/list")).unwrap();
        let (tools,checkpoints)=parse_tools(&response);
        let mut reply=serde_json::from_str::<serde_json::Value>(&response).unwrap();
        let advertised=reply["result"]["tools"].as_array().unwrap();
        assert_eq!(advertised.len(),73);
        assert_eq!(tools.len(),advertised.len());
        assert!(advertised.iter().all(|v|tools.contains(v["name"].as_str().unwrap())));
        assert!(checkpoints);
        for key in ["mdo_recommend_process_mix","fea_size_wall_anisotropic","datum_lock_and_offset",
            "assembly_verify_deformed_fit","assembly_monte_carlo_yield","assembly_simulate_contact_fit",
            "drawing_export_iso_2d_pdf"]{
            assert!(tools.contains(key),"Missing {key}");
        }
        reply["result"]["tools"][0]["name"]=reply["result"]["tools"][1]["name"].clone();
        assert!(parse_tools(&reply.to_string()).0.is_empty());
        assert!(parse_tools(&response[..response.trim_end().len()-1]).0.is_empty());
    }

    #[test]
    fn mcp_payload_extractor_and_tool_parser_work() {
        let sample = r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"cad_load_assembly","description":"load","inputSchema":{"type":"object"}},{"name":"fab_slice_beads","description":"slice","inputSchema":{"type":"object"}}]}}"#;
        let (names, _) = parse_tools(sample);
        assert!(names.contains("cad_load_assembly"));
        assert!(names.contains("fab_slice_beads"));

        let call_resp = r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"{\"ok\":true,\"parts\":3}"}]}}"#;
        assert_eq!(parse_response(call_resp, 3).1, r#"{"ok":true,"parts":3}"#);
        let reply=r#"{"id":5,"result":{"isError":false,"structuredContent":{"batch_qty":315},"content":[{"text":"summary"}]}}"#;
        assert_eq!(parse_response(reply,5),(true,r#"{"batch_qty":315}"#.into()));
        assert!(!parse_response(reply,4).0);
        assert!(checked_reply("out of band".into(),3).is_err());
        assert!(checked_reply(call_resp.into(),4).is_err());
        assert!(checked_reply(call_resp.into(),3).is_ok());
    }

    #[test]
    fn epoch_guard_drops_stale_mcp_and_llm_events_on_project_switch() {
        let (event_tx, event_rx) = mpsc::channel();
        let mut bridge = OctosBridge {
            document: Default::default(),
            generation:Arc::new(AtomicU64::new(1)),
            worker:None,
            mcp_tx: None,
            checkpoints: false,
            retry_left: false,
            next_mcp_id: std::cell::Cell::new(3),
            event_rx,
            event_tx: event_tx.clone(),
            mcp_connected: true,
            mcp_tool_count: 58,
            mcp_tools: HashSet::new(),
            octos_bin: None,
            solid_mcp_bin: None,
            thinking: true,
            thinking_started_at: 0.0,
            active_req_id: 7,
            project_epoch: 1,
            llm_cancel_tx: None,
            last_mcp_trace: String::new(),
        };

        // Queue stale events from epoch 1
        let _ = event_tx.send(BridgeEvent::McpToolDone {
            request_id: 4,
            tool: "deliver_by_atomic_units".to_string(),
            ok: true,
            payload_text: "{\"total_files\":5}".to_string(),
            project_epoch: 1,
        });
        let _ = event_tx.send(BridgeEvent::LlmReply {
            req_id: 7,
            project_epoch: 1,
            reply: "stale reply from old project".to_string(),
            from_real_octos: true,
        });

        // Switch project -> bumps epoch to 2 and cancels active request!
        let new_epoch = bridge.cancel_and_bump_epoch();
        assert_eq!(new_epoch, 2);
        assert!(!bridge.thinking);

        // Queue fresh event from epoch 2
        let _ = event_tx.send(BridgeEvent::McpToolDone {
            request_id: 4,
            tool: "mdo_recommend_process_mix".to_string(),
            ok: true,
            payload_text: "{\"ok\":true}".to_string(),
            project_epoch: 2,
        });

        let drained = bridge.poll_events();
        assert_eq!(drained.len(), 1, "stale epoch-1 events MUST be dropped!");
        match &drained[0] {
            BridgeEvent::McpToolDone { tool, project_epoch, .. } => {
                assert_eq!(tool, "mdo_recommend_process_mix");
                assert_eq!(*project_epoch, 2);
            }
            _ => panic!("expected fresh epoch-2 McpToolDone"),
        }
    }
}
