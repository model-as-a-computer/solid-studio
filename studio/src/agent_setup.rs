//! Local Multi-Agent Discovery, Qualification & Profile Persistence (Aisle Studio / Hagency model).
//!
//! Probes installed local coding-agent runtimes on this device without storing any
//! credentials or tokens:
//! - **Codex** (`codex app-server`: `initialize` -> `account/read` -> `model/list`)
//! - **AGY / Antigravity** (`agy acp --stdio`: `initialize` -> `session/new` -> live `configOptions[model]`)
//! - **Octos** (`octos serve --stdio --solo`: `profile/llm/list` + `~/.octos/profiles` discovery)

use crate::codex_bridge::CodexMode;
use crate::paths;
use makepad_widgets::SignalToUI;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRuntime {
    #[default]
    Codex,
    Antigravity,
    Octos,
}

impl AgentRuntime {
    pub const ALL: [Self; 3] = [Self::Codex, Self::Antigravity, Self::Octos];

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Codex => "Codex (OpenAI)",
            Self::Antigravity => "AGY (Antigravity)",
            Self::Octos => "Octos (本地路由)",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Antigravity => "AGY",
            Self::Octos => "Octos",
        }
    }

    pub fn default_binary(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Antigravity => "agy",
            Self::Octos => "octos",
        }
    }

    pub fn transport_summary(self) -> &'static str {
        match self {
            Self::Codex => "codex app-server · 原生 dynamicTools 全驱动 + 多模态",
            Self::Antigravity => "agy acp --stdio · ACP v1 持久会话 + 多模态截屏",
            Self::Octos => "octos serve --stdio · OUP 3.0 本地多路由会话",
        }
    }

    pub fn resolve_binary(self) -> Option<PathBuf> {
        match self {
            Self::Codex => paths::resolve_codex_bin(),
            Self::Antigravity => paths::resolve_agy_bin(),
            Self::Octos => paths::resolve_octos_bin(),
        }
    }

    pub fn fallback_models(self) -> Vec<(String, String)> {
        match self {
            Self::Codex => vec![
                ("".into(), "默认模型".into()),
                ("gpt-6.3-astra".into(), "gpt-6.3-astra".into()),
                ("gpt-6.2-astra".into(), "gpt-6.2-astra".into()),
                ("gpt-6.2-sol".into(), "gpt-6.2-sol".into()),
            ],
            Self::Antigravity => vec![
                ("gemini-4-neon".into(), "Gemini Neon (默认)".into()),
                ("gemini-4-carbon".into(), "Gemini Carbon".into()),
                ("gemini-helium".into(), "Gemini Helium".into()),
                ("gemini-4-hydrogen".into(), "Gemini Hydrogen".into()),
            ],
            Self::Octos => vec![("".into(), "默认本地路由".into())],
        }
    }

    pub fn efforts(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Codex => &[
                ("low", "Low"),
                ("medium", "Medium"),
                ("high", "High"),
                ("xhigh", "XHigh"),
            ],
            Self::Antigravity => &[
                ("low", "Low"),
                ("medium", "Medium"),
                ("high", "High"),
                ("xhigh", "XHigh"),
            ],
            Self::Octos => &[
                ("low", "Low"),
                ("medium", "Medium"),
                ("high", "High"),
                ("max", "Max"),
            ],
        }
    }
}

/// Non-credential summary of a single Octos 3.0 profile and its live LLM routes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OctosProfileInfo {
    pub id: String,
    pub name: String,
    pub default_model: String,
    pub route_count: usize,
    pub ready_routes: usize,
    pub models: Vec<(String, String)>,
    pub routes_summary: String,
}

/// Transient form draft for writing a route directly into Octos's own `~/.octos/octos.db`
/// via OUP 3.0 `profile/llm/upsert`. Solid Studio NEVER persists `api_key` to disk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OctosRouteDraft {
    pub profile_id: String,
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

pub const OCTOS_PROVIDERS: &[(&str, &str)] = &[
    ("openai", "OpenAI"),
    ("openai_compatible", "OpenAI 兼容"),
    ("anthropic", "Anthropic"),
    ("gemini", "Gemini"),
];

/// Non-credential local runtime discovery & live qualification status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentProbe {
    pub runtime: AgentRuntime,
    pub installed: bool,
    pub binary_path: Option<PathBuf>,
    pub version: Option<String>,
    pub auth_verified: bool,
    pub account_label: Option<String>,
    pub auth_detail: String,
    pub live_models: Vec<(String, String)>,
    pub octos_profiles: Vec<OctosProfileInfo>,
    pub octos_legacy_v2_count: usize,
    pub probing: bool,
}

impl AgentProbe {
    pub fn initial(runtime: AgentRuntime) -> Self {
        let bin = runtime.resolve_binary();
        let installed = bin.is_some();
        Self {
            runtime,
            installed,
            binary_path: bin,
            version: None,
            auth_verified: false,
            account_label: None,
            auth_detail: if installed {
                "正在探测本地账号与可用模型…".into()
            } else {
                format!("未检测到本机 `{}` 命令", runtime.default_binary())
            },
            live_models: Vec::new(),
            octos_profiles: Vec::new(),
            octos_legacy_v2_count: 0,
            probing: installed,
        }
    }

    pub fn available_models(&self) -> Vec<(String, String)> {
        if !self.live_models.is_empty() {
            return self.live_models.clone();
        }
        self.runtime.fallback_models()
    }

    pub fn octos_profile_info(&self, profile_id: &str) -> Option<&OctosProfileInfo> {
        let target = if profile_id.trim().is_empty() {
            "local"
        } else {
            profile_id.trim()
        };
        self.octos_profiles
            .iter()
            .find(|p| p.id == target)
            .or_else(|| self.octos_profiles.first())
    }

    pub fn models_for_octos_profile(&self, profile_id: &str) -> Vec<(String, String)> {
        if let Some(info) = self.octos_profile_info(profile_id) {
            if !info.models.is_empty() {
                return info.models.clone();
            }
        }
        self.available_models()
    }

    pub fn status_tag(&self) -> &'static str {
        if self.probing {
            "探测中…"
        } else if self.auth_verified {
            "已就绪"
        } else if self.installed {
            "待登录"
        } else {
            "未安装"
        }
    }
}

/// Persisted local agent selection (strictly zero API keys or secrets).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProfile {
    pub runtime: AgentRuntime,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_effort")]
    pub effort: String,
    #[serde(default = "default_octos_profile")]
    pub octos_profile: String,
    #[serde(default)]
    pub workspace_write: bool,
}

fn default_effort() -> String {
    "medium".into()
}

fn default_octos_profile() -> String {
    "local".into()
}

impl Default for AgentProfile {
    fn default() -> Self {
        Self {
            runtime: AgentRuntime::Codex,
            model: String::new(),
            effort: "medium".into(),
            octos_profile: "local".into(),
            workspace_write: false,
        }
    }
}

impl AgentProfile {
    pub fn mode(&self) -> CodexMode {
        if self.workspace_write {
            CodexMode::WorkspaceWrite
        } else {
            CodexMode::ReadOnly
        }
    }

    pub fn set_mode(&mut self, mode: CodexMode) {
        self.workspace_write = mode == CodexMode::WorkspaceWrite;
    }

    pub fn load_saved() -> Self {
        let path = paths::agent_profile_path();
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = paths::agent_profile_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, body).map_err(|e| format!("保存 Agent 配置失败：{e}"))
    }
}

/// Applies clean user-home, PATH, and provider config environment variables to a spawned
/// local agent CLI so auth tokens in `~/.codex`, `~/.gemini/antigravity-cli`, and `~/.octos`
/// are accessible even inside Relax JIT's isolated `HOME`.
pub fn apply_runtime_env(cmd: &mut Command, rt: AgentRuntime) {
    if let Some(p) = std::env::var_os("SOLID_CODEX_PATH").filter(|s| !s.is_empty()) {
        cmd.env("PATH", p);
    }
    let real_home = paths::resolve_real_home();
    match rt {
        AgentRuntime::Codex => {
            if let Some(home) = &real_home {
                cmd.env("HOME", home);
            }
            if let Some(ch) = std::env::var_os("SOLID_CODEX_HOME")
                .or_else(|| std::env::var_os("CODEX_HOME"))
                .filter(|s| !s.is_empty())
            {
                cmd.env("CODEX_HOME", ch);
            } else if let Some(home) = &real_home {
                let candidate = home.join(".codex");
                if candidate.is_dir() {
                    cmd.env("CODEX_HOME", candidate);
                }
            }
        }
        AgentRuntime::Antigravity => {
            if let Some(home) = &real_home {
                cmd.env("HOME", home);
            }
            if let Some(ah) = std::env::var_os("SOLID_AGY_HOME").filter(|s| !s.is_empty()) {
                cmd.env("ANTIGRAVITY_HOME", ah);
            }
        }
        AgentRuntime::Octos => {
            if let Some(home) = &real_home {
                cmd.env("HOME", home);
            }
            if let Some(oh) = std::env::var_os("SOLID_OCTOS_HOME").filter(|s| !s.is_empty()) {
                cmd.env("OCTOS_HOME", &oh);
                cmd.env("OCTOS_DATA_DIR", &oh);
            } else if let Some(home) = &real_home {
                let candidate = home.join(".octos");
                if candidate.is_dir() {
                    cmd.env("OCTOS_HOME", &candidate);
                    cmd.env("OCTOS_DATA_DIR", &candidate);
                }
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
}

fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    {
        let pid = child.id();
        if pid > 0 {
            let _ = Command::new("kill")
                .args(["-9", &format!("-{pid}")])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn read_binary_version(bin: &Path, rt: AgentRuntime) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_runtime_env(&mut cmd, rt);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    stdout
        .lines()
        .chain(stderr.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|s| {
            s.trim_start_matches("codex-cli ")
                .trim_start_matches("codex ")
                .trim_start_matches("agy ")
                .trim_start_matches("octos ")
                .to_string()
        })
}

/// Minimal short-lived JSONL stdio RPC helper used strictly for native account/model qualification.
struct ProbeRpc {
    child: Child,
    stdin: std::process::ChildStdin,
    stdout_rx: Receiver<Option<String>>,
}

impl ProbeRpc {
    fn spawn(bin: &Path, args: &[&str], cwd: &Path, rt: AgentRuntime) -> Result<Self, String> {
        let mut cmd = Command::new(bin);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        apply_runtime_env(&mut cmd, rt);
        let mut child = cmd.spawn().map_err(|e| format!("启动失败：{e}"))?;
        let stdin = child.stdin.take().ok_or("stdin 不可用")?;
        let stdout = child.stdout.take().ok_or("stdout 不可用")?;
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("solid-agent-probe-io".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => {
                            let _ = tx.send(None);
                            break;
                        }
                        Ok(_) => {
                            let t = line.trim();
                            if !t.is_empty() && tx.send(Some(t.to_string())).is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        Ok(Self {
            child,
            stdin,
            stdout_rx: rx,
        })
    }

    fn send(&mut self, val: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(val).map_err(|e| e.to_string())?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| e.to_string())
    }

    fn call(&mut self, id: Value, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        self.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let rem = deadline.saturating_duration_since(Instant::now());
            match self.stdout_rx.recv_timeout(rem.min(Duration::from_millis(120))) {
                Ok(Some(line)) => {
                    let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if msg.get("method").is_none() && msg.get("id") == Some(&id) {
                        if let Some(err) = msg.get("error") {
                            return Err(format!("{err}"));
                        }
                        return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
                    }
                }
                Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("进程提前退出".into());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
            }
        }
        Err("探测超时".into())
    }
}

impl Drop for ProbeRpc {
    fn drop(&mut self) {
        kill_group(&mut self.child);
    }
}

pub(crate) fn parse_codex_qualification(
    acct: Result<Value, String>,
    models: Result<Value, String>,
) -> (bool, Option<String>, String, Vec<(String, String)>) {
    let (verified, label, detail) = match acct {
        Ok(val) => {
            if let Some(acc) = val.get("account").and_then(Value::as_object) {
                let email = acc.get("email").and_then(Value::as_str).filter(|s| !s.is_empty());
                let plan = acc
                    .get("planType")
                    .or_else(|| acc.get("plan"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                let lbl = match (email, plan) {
                    (Some(e), Some(p)) => format!("{e} ({p})"),
                    (Some(e), None) => e.to_string(),
                    (None, Some(p)) => format!("ChatGPT · {p}"),
                    (None, None) => "已登录本地 Codex 账号".into(),
                };
                (true, Some(lbl), "已通过 codex app-server account/read 验证".into())
            } else if val.get("requiresOpenaiAuth").and_then(Value::as_bool) == Some(false) {
                (true, Some("自定义 Provider".into()), "无需 OpenAI 登录（自定义 Provider）".into())
            } else {
                (false, None, "已安装但未登录，请点击「登录账号」执行 codex login".into())
            }
        }
        Err(e) => (false, None, format!("无法验证本地 Codex 登录：{e}")),
    };

    let mut live_models = Vec::new();
    if let Ok(val) = models {
        let arr = val
            .get("data")
            .or_else(|| val.get("models"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut default_idx = None;
        for item in arr {
            let Some(id) = item
                .get("id")
                .or_else(|| item.get("model"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let is_def = item
                .get("isDefault")
                .or_else(|| item.get("is_default"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let display = item
                .get("displayName")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(id);
            let lbl = if is_def {
                format!("{display} (默认)")
            } else {
                display.to_string()
            };
            if !live_models.iter().any(|(m, _)| m == id) {
                if is_def && default_idx.is_none() {
                    default_idx = Some(live_models.len());
                }
                live_models.push((id.to_string(), lbl));
            }
        }
        if let Some(idx) = default_idx {
            let first = live_models.remove(idx);
            live_models.insert(0, first);
        }
    }
    (verified, label, detail, live_models)
}

pub(crate) fn parse_agy_models(session_resp: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(opts) = session_resp.get("configOptions").and_then(Value::as_array) {
        if let Some(model_opt) = opts
            .iter()
            .find(|c| c.get("id").and_then(Value::as_str) == Some("model"))
        {
            let current = model_opt
                .get("currentValue")
                .and_then(Value::as_str)
                .unwrap_or("");
            if let Some(list) = model_opt.get("options").and_then(Value::as_array) {
                for item in list {
                    let Some(val) = item.get("value").and_then(Value::as_str) else {
                        continue;
                    };
                    let name = item.get("name").and_then(Value::as_str).unwrap_or(val);
                    let lbl = if val == current {
                        format!("{name} (默认)")
                    } else {
                        name.to_string()
                    };
                    if !out.iter().any(|(id, _)| id == val) {
                        out.push((val.to_string(), lbl));
                    }
                }
                if !current.is_empty() {
                    if let Some(pos) = out.iter().position(|(id, _)| id == current) {
                        let first = out.remove(pos);
                        out.insert(0, first);
                    }
                }
            }
        }
    }
    out
}

pub(crate) fn resolve_octos_data_dir() -> Option<PathBuf> {
    for var in ["SOLID_OCTOS_HOME", "OCTOS_DATA_DIR", "OCTOS_HOME"] {
        if let Some(v) = std::env::var_os(var).filter(|s| !s.is_empty()) {
            let p = PathBuf::from(v);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    paths::resolve_real_home()
        .map(|h| h.join(".octos"))
        .filter(|p| p.is_dir())
}

fn discover_octos_v3_profile_ids(data_dir: &Path) -> Vec<(String, String)> {
    let db = data_dir.join("octos.db");
    let mut out: Vec<(String, String)> = Vec::new();
    if db.is_file() {
        let query = "SELECT p.id, coalesce(nullif(p.name,''), p.id) FROM profiles p \
                     UNION \
                     SELECT r.profile_id, r.profile_id FROM llm_routes r \
                     WHERE r.profile_id NOT IN (SELECT id FROM profiles) \
                     ORDER BY 1;";
        if let Ok(res) = Command::new("sqlite3")
            .arg("-readonly")
            .arg(&db)
            .arg(query)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            if res.status.success() {
                let text = String::from_utf8_lossy(&res.stdout);
                for line in text.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let mut parts = trimmed.splitn(2, '|');
                    let id = parts.next().unwrap_or("").trim();
                    let name = parts.next().unwrap_or(id).trim();
                    if !id.is_empty() && !out.iter().any(|(k, _)| k == id) {
                        out.push((id.to_string(), name.to_string()));
                    }
                }
            }
        }
    }
    if let Some(pos) = out.iter().position(|(id, _)| id == "local") {
        let local = out.remove(pos);
        out.insert(0, local);
    } else {
        out.insert(0, ("local".into(), "Local Owner".into()));
    }
    out
}

pub(crate) fn count_unmigrated_octos_v2_profiles(
    data_dir: &Path,
    v3_ids: &[(String, String)],
) -> usize {
    let profiles_dir = data_dir.join("profiles");
    let Ok(rd) = std::fs::read_dir(profiles_dir) else {
        return 0;
    };
    let mut count = 0usize;
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if stem == "admin" || stem == "octos" {
            continue;
        }
        if !v3_ids.iter().any(|(id, _)| id == stem) {
            count += 1;
        }
    }
    count
}

pub(crate) fn parse_octos_profile_routes(
    id: &str,
    name: &str,
    resp: &Value,
) -> OctosProfileInfo {
    let mut models: Vec<(String, String)> = Vec::new();
    let default_model = resp
        .get("default_model")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut route_count = 0usize;
    let mut ready_routes = 0usize;
    let mut summary_parts: Vec<String> = Vec::new();
    if let Some(routes) = resp.get("routes").and_then(Value::as_array) {
        route_count = routes.len();
        for r in routes {
            let has_key = r.get("has_api_key").and_then(Value::as_bool).unwrap_or(false);
            if has_key {
                ready_routes += 1;
            }
            if summary_parts.len() < 2 {
                let prov = r
                    .get("label")
                    .or_else(|| r.get("provider"))
                    .and_then(Value::as_str)
                    .unwrap_or("route");
                let url = r.get("base_url").and_then(Value::as_str).unwrap_or("");
                if !url.is_empty() {
                    summary_parts.push(format!("{prov} ({url})"));
                } else {
                    summary_parts.push(prov.to_string());
                }
            }
            if let Some(arr) = r.get("models").and_then(Value::as_array) {
                for m in arr {
                    if let Some(mid) = m.as_str().filter(|s| !s.is_empty()) {
                        let lbl = if default_model.as_deref() == Some(mid) {
                            format!("{mid} (默认)")
                        } else {
                            mid.to_string()
                        };
                        if !models.iter().any(|(k, _)| k == mid) {
                            models.push((mid.to_string(), lbl));
                        }
                    }
                }
            }
        }
    }
    if let Some(dm) = &default_model {
        if let Some(pos) = models.iter().position(|(k, _)| k == dm) {
            let first = models.remove(pos);
            models.insert(0, first);
        } else {
            models.insert(0, (dm.clone(), format!("{dm} (默认)")));
        }
    }
    let resolved_default = default_model
        .or_else(|| models.first().map(|(m, _)| m.clone()))
        .unwrap_or_default();
    OctosProfileInfo {
        id: id.to_string(),
        name: name.to_string(),
        default_model: resolved_default,
        route_count,
        ready_routes,
        models,
        routes_summary: summary_parts.join(" · "),
    }
}

#[cfg(test)]
pub(crate) fn parse_octos_routes(resp: &Value) -> (bool, Option<String>, String, Vec<(String, String)>) {
    let info = parse_octos_profile_routes("local", "Local Owner", resp);
    if info.ready_routes > 0 || !info.models.is_empty() {
        let short_m = if !info.default_model.is_empty() {
            info.default_model.as_str()
        } else {
            "本地路由"
        };
        let short_disp: String = short_m.chars().take(28).collect();
        (
            true,
            Some(format!("{} 路可用 · {short_disp}", info.ready_routes.max(info.route_count))),
            "已通过 octos serve --stdio profile/llm/list 验证".into(),
            info.models,
        )
    } else {
        (
            false,
            None,
            "未检测到可用的本地 Octos 模型路由，可点击「+ 配置路由」或「导入旧版 v2」完成配置。".into(),
            Vec::new(),
        )
    }
}

pub fn qualify_runtime_blocking(rt: AgentRuntime, cwd: &Path) -> AgentProbe {
    let bin = rt.resolve_binary();
    let Some(bin_path) = bin else {
        return AgentProbe {
            runtime: rt,
            installed: false,
            binary_path: None,
            version: None,
            auth_verified: false,
            account_label: None,
            auth_detail: format!("本机未找到 `{}`，安装后点击「重新探测」。", rt.default_binary()),
            live_models: Vec::new(),
            octos_profiles: Vec::new(),
            octos_legacy_v2_count: 0,
            probing: false,
        };
    };
    let version = read_binary_version(&bin_path, rt);
    let mut probe = AgentProbe {
        runtime: rt,
        installed: true,
        binary_path: Some(bin_path.clone()),
        version: version.clone(),
        auth_verified: false,
        account_label: None,
        auth_detail: String::new(),
        live_models: Vec::new(),
        octos_profiles: Vec::new(),
        octos_legacy_v2_count: 0,
        probing: false,
    };
    match rt {
        AgentRuntime::Codex => {
            match ProbeRpc::spawn(&bin_path, &["app-server"], cwd, rt) {
                Ok(mut rpc) => {
                    let init = rpc.call(
                        json!(1),
                        "initialize",
                        json!({
                            "clientInfo": { "name": "solid-studio-probe", "version": "3.0.0" },
                            "capabilities": { "experimentalApi": true }
                        }),
                        Duration::from_secs(10),
                    );
                    if let Err(e) = init {
                        probe.auth_detail = format!("Codex 握手失败：{e}");
                        return probe;
                    }
                    let _ = rpc.send(&json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }));
                    let acct = rpc.call(json!(2), "account/read", json!({}), Duration::from_secs(8));
                    let mods = rpc.call(json!(3), "model/list", json!({}), Duration::from_secs(8));
                    let (ok, lbl, detail, live_models) = parse_codex_qualification(acct, mods);
                    probe.auth_verified = ok;
                    probe.account_label = lbl;
                    probe.auth_detail = detail;
                    probe.live_models = live_models;
                }
                Err(e) => probe.auth_detail = format!("无法启动 codex app-server：{e}"),
            }
        }
        AgentRuntime::Antigravity => {
            match ProbeRpc::spawn(
                &bin_path,
                &["acp", "--stdio", "--sandbox", "--disable-telemetry"],
                cwd,
                rt,
            ) {
                Ok(mut rpc) => {
                    let init = rpc.call(
                        json!(1),
                        "initialize",
                        json!({
                            "protocolVersion": 1,
                            "clientInfo": { "name": "solid-studio-probe", "version": "3.0.0" }
                        }),
                        Duration::from_secs(12),
                    );
                    if let Err(e) = init {
                        probe.auth_detail = format!("AGY ACP 握手失败：{e}");
                        return probe;
                    }
                    match rpc.call(
                        json!(2),
                        "session/new",
                        json!({ "cwd": cwd.display().to_string(), "mcpServers": [] }),
                        Duration::from_secs(12),
                    ) {
                        Ok(sess) => {
                            let models = parse_agy_models(&sess);
                            let ver = version.as_deref().unwrap_or("ACP v1");
                            probe.auth_verified = true;
                            probe.account_label = Some(format!("Google Antigravity ({ver})"));
                            probe.auth_detail = "已通过 agy acp --stdio (ACP v1) 实测验证".into();
                            probe.live_models = models;
                        }
                        Err(e) => {
                            probe.auth_verified = false;
                            probe.auth_detail = if e.contains("-32000") || e.to_ascii_lowercase().contains("auth") {
                                "AGY 已安装但未登录，请点击「登录账号」执行 agy login".into()
                            } else {
                                format!("AGY 会话校验失败：{e}")
                            };
                        }
                    }
                }
                Err(e) => probe.auth_detail = format!("无法启动 agy acp：{e}"),
            }
        }
        AgentRuntime::Octos => {
            let data_dir = resolve_octos_data_dir();
            let v3_ids = data_dir
                .as_deref()
                .map(discover_octos_v3_profile_ids)
                .unwrap_or_else(|| vec![("local".into(), "Local Owner".into())]);
            probe.octos_legacy_v2_count = data_dir
                .as_deref()
                .map(|d| count_unmigrated_octos_v2_profiles(d, &v3_ids))
                .unwrap_or(0);

            let cwd_str = cwd.display().to_string();
            match ProbeRpc::spawn(
                &bin_path,
                &["serve", "--stdio", "--solo", "-w", &cwd_str],
                cwd,
                rt,
            ) {
                Ok(mut rpc) => {
                    let mut profiles = Vec::new();
                    let mut rpc_failed: Option<String> = None;
                    for (idx, (pid, pname)) in v3_ids.iter().take(24).enumerate() {
                        let params = if pid == "local" {
                            json!({})
                        } else {
                            json!({ "profile_id": pid })
                        };
                        match rpc.call(
                            json!(format!("p-{idx}")),
                            "profile/llm/list",
                            params,
                            Duration::from_secs(8),
                        ) {
                            Ok(res) => {
                                let info = parse_octos_profile_routes(pid, pname, &res);
                                if pid == "local" || info.route_count > 0 || !info.models.is_empty() {
                                    profiles.push(info);
                                }
                            }
                            Err(e) => {
                                if idx == 0 {
                                    rpc_failed = Some(e);
                                    break;
                                }
                            }
                        }
                    }
                    if let Some(e) = rpc_failed {
                        probe.auth_detail = format!("Octos OUP 路由查询失败：{e}");
                    } else {
                        // Sort: keep `local` first, then profiles with models/routes
                        profiles.sort_by(|a, b| {
                            let a_local = a.id == "local";
                            let b_local = b.id == "local";
                            b_local
                                .cmp(&a_local)
                                .then_with(|| b.models.len().cmp(&a.models.len()))
                                .then_with(|| a.id.cmp(&b.id))
                        });
                        let total_routes: usize = profiles.iter().map(|p| p.route_count).sum();
                        let total_models: usize = profiles.iter().map(|p| p.models.len()).sum();
                        if let Some(first) = profiles.first() {
                            probe.live_models = first.models.clone();
                        }
                        if total_routes > 0 || total_models > 0 {
                            let first_m = profiles
                                .first()
                                .map(|p| p.default_model.as_str())
                                .filter(|s| !s.is_empty())
                                .unwrap_or("本地路由");
                            let short_m: String = first_m.chars().take(24).collect();
                            probe.auth_verified = true;
                            probe.account_label = Some(format!(
                                "{} Profile · {total_routes} 路 · {short_m}",
                                profiles.len()
                            ));
                            probe.auth_detail = if probe.octos_legacy_v2_count > 0 {
                                format!(
                                    "已通过 OUP 3.0 验证（另发现 {} 个旧版 v2 Profile 可一键导入）",
                                    probe.octos_legacy_v2_count
                                )
                            } else {
                                "已通过 octos serve --stdio (OUP 3.0) 验证".into()
                            };
                        } else {
                            probe.auth_detail =
                                "未检测到 Octos 模型路由，可点击「+ 配置路由」或「导入旧版 v2」。".into();
                        }
                        probe.octos_profiles = profiles;
                    }
                }
                Err(e) => probe.auth_detail = format!("无法启动 octos serve：{e}"),
            }
        }
    }
    probe
}

/// Launches the native browser OAuth flow for Codex or AGY (zero credentials stored by Studio).
pub fn start_runtime_login(rt: AgentRuntime, cwd: &Path) -> Result<String, String> {
    let Some(bin) = rt.resolve_binary() else {
        return Err(format!("未检测到本机 `{}` 命令，请先安装。", rt.default_binary()));
    };
    match rt {
        AgentRuntime::Codex => {
            let mut cmd = Command::new(&bin);
            cmd.arg("login")
                .current_dir(cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            apply_runtime_env(&mut cmd, rt);
            cmd.spawn().map_err(|e| format!("无法启动 codex login：{e}"))?;
            Ok("已调起 Codex 登录流程，完成浏览器登录后请点「重新验证」。".into())
        }
        AgentRuntime::Antigravity => {
            let mut cmd = Command::new(&bin);
            cmd.arg("login")
                .current_dir(cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            apply_runtime_env(&mut cmd, rt);
            cmd.spawn().map_err(|e| format!("无法启动 agy login：{e}"))?;
            Ok("已调起 AGY (Antigravity) 登录流程，完成后请点「重新验证」。".into())
        }
        AgentRuntime::Octos => Ok(
            "Octos 使用本地 `~/.octos` 路由配置，请在终端运行 `octos init` 后点「重新验证」。".into(),
        ),
    }
}

/// Runs `octos migrate -y` so legacy `~/.octos/profiles/*.json` v2 profiles and routes
/// are cleanly imported into Octos 3.0's `~/.octos/octos.db`.
pub fn migrate_octos_v2_blocking(cwd: &Path) -> Result<String, String> {
    let Some(bin) = AgentRuntime::Octos.resolve_binary() else {
        return Err("未检测到本机 `octos` 命令。".into());
    };
    let mut cmd = Command::new(&bin);
    cmd.args(["migrate", "-y"])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_runtime_env(&mut cmd, AgentRuntime::Octos);
    let out = cmd
        .output()
        .map_err(|e| format!("无法执行 octos migrate：{e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let msg = stderr.trim().if_empty_then(|| stdout.trim());
        return Err(format!("Octos v2 导入失败：{msg}"));
    }
    Ok("✓ 已调用 `octos migrate -y` 导入旧版 v2 Profile 与模型路由，正在刷新列表…".into())
}

trait StrExt {
    fn if_empty_then<'a>(&'a self, f: impl FnOnce() -> &'a str) -> &'a str;
}
impl StrExt for str {
    fn if_empty_then<'a>(&'a self, f: impl FnOnce() -> &'a str) -> &'a str {
        if self.is_empty() {
            f()
        } else {
            self
        }
    }
}

/// Writes an LLM route directly into Octos 3.0's own `~/.octos/octos.db` via OUP `profile/llm/upsert`.
/// Solid Studio never stores `draft.api_key` on disk.
pub fn upsert_octos_route_blocking(draft: &OctosRouteDraft, cwd: &Path) -> Result<String, String> {
    let Some(bin) = AgentRuntime::Octos.resolve_binary() else {
        return Err("未检测到本机 `octos` 命令。".into());
    };
    let provider = if draft.provider.trim().is_empty() {
        "openai_compatible"
    } else {
        draft.provider.trim()
    };
    let model = draft.model.trim();
    if model.is_empty() {
        return Err("请填写模型 ID（例如 DeepSeek-V4.1-Flash 或 gpt-4o）。".into());
    }
    let profile_id = if draft.profile_id.trim().is_empty() {
        "local"
    } else {
        draft.profile_id.trim()
    };
    let cwd_str = cwd.display().to_string();
    let mut rpc = ProbeRpc::spawn(
        &bin,
        &["serve", "--stdio", "--solo", "-w", &cwd_str],
        cwd,
        AgentRuntime::Octos,
    )?;
    let mut params = json!({
        "profile_id": profile_id,
        "provider": provider,
        "label": format!("{provider} ({model})"),
        "models": [model],
        "is_default": true,
    });
    if !draft.base_url.trim().is_empty() {
        params["base_url"] = json!(draft.base_url.trim());
    }
    if !draft.api_key.trim().is_empty() {
        params["api_key"] = json!(draft.api_key.trim());
    }
    rpc.call(json!("u-1"), "profile/llm/upsert", params, Duration::from_secs(10))
        .map_err(|e| format!("写入 Octos 路由失败：{e}"))?;
    Ok(format!(
        "✓ 已将 `{model}` 路由写入 Octos Profile `{profile_id}`（密钥由 ~/.octos/octos.db 管理，Studio 不留存）。"
    ))
}

/// Non-blocking parallel probe manager updating `AgentProbe` for Codex, AGY, and Octos.
pub struct AgentProbeManager {
    pub probes: [AgentProbe; 3],
    pub last_action_notice: Option<String>,
    pub octos_action_busy: bool,
    rx: Receiver<ProbeEvent>,
    tx: Sender<ProbeEvent>,
    started_initial: bool,
}

enum ProbeEvent {
    Probe(AgentProbe),
    OctosActionDone {
        probe: AgentProbe,
        notice: String,
    },
}

impl Default for AgentProbeManager {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            probes: [
                AgentProbe::initial(AgentRuntime::Codex),
                AgentProbe::initial(AgentRuntime::Antigravity),
                AgentProbe::initial(AgentRuntime::Octos),
            ],
            last_action_notice: None,
            octos_action_busy: false,
            rx,
            tx,
            started_initial: false,
        }
    }
}

impl AgentProbeManager {
    pub fn probe_for(&self, rt: AgentRuntime) -> &AgentProbe {
        match rt {
            AgentRuntime::Codex => &self.probes[0],
            AgentRuntime::Antigravity => &self.probes[1],
            AgentRuntime::Octos => &self.probes[2],
        }
    }

    pub fn ensure_started(&mut self, cwd: PathBuf) {
        if !self.started_initial {
            self.started_initial = true;
            self.trigger_all(cwd);
        }
    }

    pub fn trigger_all(&mut self, cwd: PathBuf) {
        for rt in AgentRuntime::ALL {
            self.trigger_one(rt, cwd.clone());
        }
    }

    pub fn trigger_one(&mut self, rt: AgentRuntime, cwd: PathBuf) {
        let idx = match rt {
            AgentRuntime::Codex => 0,
            AgentRuntime::Antigravity => 1,
            AgentRuntime::Octos => 2,
        };
        self.probes[idx] = AgentProbe::initial(rt);
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name(format!("solid-probe-{}", rt.default_binary()))
            .spawn(move || {
                let result = qualify_runtime_blocking(rt, &cwd);
                let _ = tx.send(ProbeEvent::Probe(result));
                SignalToUI::set_ui_signal();
            });
    }

    pub fn trigger_octos_migrate(&mut self, cwd: PathBuf) {
        self.octos_action_busy = true;
        self.probes[2].probing = true;
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name("solid-octos-migrate".into())
            .spawn(move || {
                let notice = match migrate_octos_v2_blocking(&cwd) {
                    Ok(ok) => ok,
                    Err(e) => e,
                };
                let probe = qualify_runtime_blocking(AgentRuntime::Octos, &cwd);
                let _ = tx.send(ProbeEvent::OctosActionDone { probe, notice });
                SignalToUI::set_ui_signal();
            });
    }

    pub fn trigger_octos_upsert_route(&mut self, draft: OctosRouteDraft, cwd: PathBuf) {
        self.octos_action_busy = true;
        self.probes[2].probing = true;
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name("solid-octos-upsert".into())
            .spawn(move || {
                let notice = match upsert_octos_route_blocking(&draft, &cwd) {
                    Ok(ok) => ok,
                    Err(e) => e,
                };
                let probe = qualify_runtime_blocking(AgentRuntime::Octos, &cwd);
                let _ = tx.send(ProbeEvent::OctosActionDone { probe, notice });
                SignalToUI::set_ui_signal();
            });
    }

    pub fn poll(&mut self) -> bool {
        let mut dirty = false;
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                ProbeEvent::Probe(probe) => {
                    let idx = match probe.runtime {
                        AgentRuntime::Codex => 0,
                        AgentRuntime::Antigravity => 1,
                        AgentRuntime::Octos => 2,
                    };
                    self.probes[idx] = probe;
                    dirty = true;
                }
                ProbeEvent::OctosActionDone { probe, notice } => {
                    self.octos_action_busy = false;
                    self.probes[2] = probe;
                    self.last_action_notice = Some(notice);
                    dirty = true;
                }
            }
        }
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codex_agy_and_octos_live_qualification_payloads() {
        let (ok, lbl, _, mods) = parse_codex_qualification(
            Ok(json!({ "account": { "email": "dev@example.com", "planType": "pro" } })),
            Ok(json!({ "data": [
                { "id": "m-b", "displayName": "Model B", "isDefault": false },
                { "id": "m-a", "displayName": "Model A", "isDefault": true }
            ]})),
        );
        assert!(ok);
        assert_eq!(lbl.as_deref(), Some("dev@example.com (pro)"));
        assert_eq!(mods[0].0, "m-a");
        assert!(mods[0].1.contains("默认"));

        let agy_mods = parse_agy_models(&json!({
            "configOptions": [{
                "id": "model",
                "currentValue": "gemini-4-neon",
                "options": [
                    { "value": "gemini-4-carbon", "name": "Gemini Carbon" },
                    { "value": "gemini-4-neon", "name": "Gemini Neon" }
                ]
            }]
        }));
        assert_eq!(agy_mods[0].0, "gemini-4-neon");
        assert!(agy_mods[0].1.contains("默认"));

        let (o_ok, o_lbl, _, o_mods) = parse_octos_routes(&json!({
            "default_model": "DeepSeek-V4.1",
            "routes": [{ "has_api_key": true, "models": ["DeepSeek-V4.1", "Qwen-3"] }]
        }));
        assert!(o_ok);
        assert!(o_lbl.unwrap().contains("1 路可用"));
        assert_eq!(o_mods[0].0, "DeepSeek-V4.1");
    }

    #[test]
    fn agent_profile_roundtrips_without_secrets() {
        let p = AgentProfile {
            runtime: AgentRuntime::Octos,
            model: "DeepSeek-V4.1".into(),
            effort: "high".into(),
            octos_profile: "oasp-ms001-qwen4".into(),
            workspace_write: false,
        };
        let encoded = serde_json::to_string(&p).unwrap();
        assert!(!encoded.contains("api_key") && !encoded.contains("token"));
        let decoded: AgentProfile = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, p);
    }

    #[test]
    fn parses_octos_profile_routes_and_counts_unmigrated_v2_profiles() {
        let info = parse_octos_profile_routes(
            "dev",
            "Dev Profile",
            &json!({
                "default_model": "glm-5.3",
                "routes": [
                    {
                        "label": "GLM Coding Plan",
                        "base_url": "https://api.z.ai/v4",
                        "has_api_key": true,
                        "models": ["glm-5.3", "glm-5.4"]
                    }
                ]
            }),
        );
        assert_eq!(info.id, "dev");
        assert_eq!(info.default_model, "glm-5.3");
        assert_eq!(info.route_count, 1);
        assert_eq!(info.models.len(), 2);
        assert!(info.routes_summary.contains("GLM Coding Plan"));

        let dir = std::env::temp_dir().join(format!("solid-octos-v2-cnt-{}", std::process::id()));
        let pdir = dir.join("profiles");
        let _ = std::fs::create_dir_all(&pdir);
        std::fs::write(pdir.join("dev.json"), "{}").unwrap();
        std::fs::write(pdir.join("qwen4.json"), "{}").unwrap();
        std::fs::write(pdir.join("admin.json"), "{}").unwrap();
        let v3 = vec![("local".into(), "Local".into()), ("dev".into(), "dev".into())];
        assert_eq!(count_unmigrated_octos_v2_profiles(&dir, &v3), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
