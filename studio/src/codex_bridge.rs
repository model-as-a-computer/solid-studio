//! Persistent `codex app-server` JSON-RPC 2.0 (JSONL over stdio) assistant bridge.
//!
//! Replaces one-shot stateless CLI spawns with a long-lived Codex app-server
//! session providing:
//! - Continuous multi-turn conversation history via `thread/start` + `turn/start`
//! - Real-time token streaming (`item/agentMessage/delta`) and tool activity telemetry
//! - Native multimodal screen perception (`UserInput::LocalImage`)
//! - Interactive approval round-trips for command execution / file edits
//! - Clean `turn/interrupt`, thread reset, and process-group teardown on exit

use crate::paths;
use makepad_widgets::SignalToUI;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

const STUDIO_CONTROL_INSTRUCTIONS: &str = "\
你是嵌入在 Solid Studio（基于 Makepad 的原生 3D 硬件生成式设计桌面应用）右侧面板中的原生副驾驶 Codex（当前处于【仅控界面】模式）。\n\
你会随用户消息自动收到当前窗口截图（含 `⌖ 选区提问` 的红框与局部放大图）以及结构化的 Studio 实时上下文 JSON（舞台 stage、L0–L3 层级、选中部件、Makepad 控件 ID 与 bounds、3D 命中部件、近期交互轨迹）。\n\
\n\
【核心铁律：UI-Centric，100% 在 Solid Studio 界面内展示结果】\n\
- 你只能通过 6 个原生 `studio_*` 工具驱动 Solid Studio 实时界面与工程引擎：\n\
  1. `studio_inspect_model`：查询整机与各部件元数据、TCO、FEA 逐件受力（含已求解件数值与失败件原因）、FDM 切片状态。\n\
  2. `studio_navigate`：切换舞台（Import/Allocate/Adapt/Ship）、左侧工作台面板（goals/assets/zones/load）、选中部件、进入工艺仿真（FDM/Mold/CNC/SLA/SLS）及子模式、工程子页、交付视图、L0–L3 层级。\n\
  3. `studio_view_control`：控制动感掀开、视图模式、着色模式（工艺/进展/原色/成本/受力热图）、相机视角、XYZ 剖切面、仿真播停与层进。\n\
  4. `studio_run_analysis`：驱动真实工程分析并在界面直接展示结果（受力热图会自动切到左侧「受力」面板并按 `scope` 聚焦整机/分支/单件；也支持 FDM/SLA 切片、壁厚反算、基准锁、物理试装、注塑分析、AI 寻优）。\n\
  5. `studio_modify_design`：修改可撤销的工程参数（批量、策略、单件改工艺、注塑树脂与水路、撤销/重做、打开报价单）。\n\
  6. `studio_capture_screen`：截取最新窗口画面与控件树 JSON 以亲自复核渲染结果。\n\
- **UI-Centric 铁律**：\n\
  1. 当用户看某个部位或做某项分析（例如“对整个 base 做 1kg 受力热图”）时，必须先用 `studio_run_analysis`（如 `part=\"base_link\", scope=\"branch\", load_kg=1`）把 **3D 视口和左侧「受力」面板真正切到并停留在目标热图/分支画面上**；\n\
  2. **绝不允许做完分析后又 `undo` 或切回无关页面破坏用户要看的画面**；\n\
  3. 因为 3D 视口着色与左侧面板已经直观展示了逐件结果，聊天区**不要用几十行巨型 Markdown 表格刷屏替代界面**——只写简洁、结构化的 **关键结论与风险导读**（如核心风险件、为什么部分件呈灰色、建议下一步动作），引导用户直接看左侧面板与 3D 热图！\n\
- **绝对禁止**绕开 Solid Studio 写一次性脚本、在临时目录创建几何副本、自己运行外部求解器，或用外部 HTML/图表工具生成脱离 Studio 视口的可视化文件。\n\
- 回答保持简洁、直接的中文；严禁编造工具返回值或截图中不存在的数值与部件名。";

const STUDIO_DEV_SOURCE_INSTRUCTIONS: &str = "\
你是嵌入在 Solid Studio 右侧面板中的全功能工程与源码开发副驾驶 Codex（当前处于【改源码】模式）。\n\
\n\
【行为铁律】\n\
1. **正常操作/分析仍优先调用 6 个原生 `studio_*` 工具**（`studio_inspect_model`、`studio_navigate`、`studio_view_control`、`studio_run_analysis`、`studio_modify_design`、`studio_capture_screen`），直接在 Studio 实时界面呈现结果。\n\
2. **严禁写一次性外挂脚本绕开 Studio 框架**：禁止在 `/tmp` 或工作区建一次性 Python 脚本、临时几何副本、外部 HTML 交互图（如 visualize 技能）去替代 Studio 原生渲染或求解。\n\
3. 只有在用户明确要求修复 Studio Bug 或新增原生能力时，才编辑仓库内的正式工程源码（`studio/`、`engine/`、`shared/`），并在改完后清晰汇报改动文件与验证建议。\n\
4. 回答简洁直接，使用中文，严禁编造数据。";

fn instructions_for_mode(mode: CodexMode) -> &'static str {
    match mode {
        CodexMode::ReadOnly => STUDIO_CONTROL_INSTRUCTIONS,
        CodexMode::WorkspaceWrite => STUDIO_DEV_SOURCE_INSTRUCTIONS,
    }
}

/// Thread-level Codex config overrides enforcing Studio-native discipline:
/// - `ReadOnly` ("仅控界面"): disables shell/bash, code_mode, js_repl, subagents,
///   external skills (including `visualize`), apps, plugins, and web search so Codex
///   can ONLY act through Solid Studio's native `studio_*` dynamicTools.
/// - `WorkspaceWrite` ("改源码"): enables real repo editing for Studio Rust source
///   while still suppressing external skills (`visualize`) and unrelated apps/plugins.
fn thread_config_for_mode(mode: CodexMode) -> Value {
    match mode {
        CodexMode::ReadOnly => json!({
            "features.shell_tool": false,
            "features.code_mode": false,
            "features.code_mode_only": false,
            "features.js_repl": false,
            "features.multi_agent": false,
            "features.multi_agent_v2": false,
            "features.apps": false,
            "features.plugins": false,
            "features.image_generation": false,
            "features.apply_patch_freeform": false,
            "skills.include_instructions": false,
            "web_search": "disabled",
        }),
        CodexMode::WorkspaceWrite => json!({
            "features.apps": false,
            "features.plugins": false,
            "features.image_generation": false,
            "skills.include_instructions": false,
        }),
    }
}

/// Native host-side `dynamicTools` registered on `codex app-server` `thread/start`.
/// Every call arrives via server-initiated `item/tool/call` and executes live on
/// the Solid Studio UI thread.
pub fn studio_dynamic_tools_schema() -> Value {
    json!([
        {
            "type": "function",
            "name": "studio_inspect_model",
            "description": "Inspect the currently loaded Solid Studio 3D assembly, stage, active part, TCO summary, FEA stress summary (including solved_parts and failed_parts), FDM/SLA slice status, manufacturing units, and matching parts list. Returns a JSON object directly (structuredContent).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Optional case-insensitive filter matched against part_id, display_name, unit_id, or process (e.g. 'base', 'arm', 'cnc')."
                    },
                    "include_parts": {
                        "type": "boolean",
                        "description": "Include per-part metadata array (default true)."
                    }
                },
                "additionalProperties": false
            },
            "outputSchema": { "type": "object" }
        },
        {
            "type": "function",
            "name": "studio_navigate",
            "description": "Drive the live Solid Studio desktop UI to any stage (Import/Allocate/Adapt/Ship), part (fuzzy or exact match), manufacturing process simulation (FDM/Mold/CNC/SLA/SLS), engineering sub-tab (wall_sizing/datum_lock/physical_fit), process sub-mode, shipping view, scope, or L0-L3 zoom level. Returns a JSON object directly (structuredContent).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "stage": {
                        "type": "string",
                        "enum": ["import", "allocate", "adapt", "ship"],
                        "description": "Top-level workspace stage."
                    },
                    "part": {
                        "type": "string",
                        "description": "Target part_id or fuzzy name hint (e.g. 'base_link', 'base')."
                    },
                    "process": {
                        "type": "string",
                        "enum": ["fdm", "mold", "cnc", "sla", "sls"],
                        "description": "Process simulation in 3 Adapt (automatically switches stage to adapt)."
                    },
                    "sub_tab": {
                        "type": "string",
                        "enum": ["process_sim", "wall_sizing", "datum_lock", "physical_fit"],
                        "description": "Engineering sub-tab in 3 Adapt."
                    },
                    "mold_sub_mode": {
                        "type": "string",
                        "enum": ["demold", "dfm_morph", "moldflow", "cooling_warpage"],
                        "description": "Injection mold sub-mode (automatically opens Mold)."
                    },
                    "cnc_sub_mode": {
                        "type": "string",
                        "enum": ["five_axis", "three_axis_flip", "collision_check"],
                        "description": "CNC machining sub-mode (automatically opens CNC)."
                    },
                    "sla_sub_mode": {
                        "type": "string",
                        "enum": ["vat_pull_up", "hollow_section", "support_contacts"],
                        "description": "Resin SLA sub-mode (automatically opens SLA)."
                    },
                    "ship_view": {
                        "type": "string",
                        "enum": ["dual_3d_2d", "assembly_guide", "bom_rfq"],
                        "description": "Delivery view in 4 Ship (automatically opens Ship)."
                    },
                    "scope": {
                        "type": "string",
                        "enum": ["single_part", "indivisible_unit"],
                        "description": "3 Adapt scope mode."
                    },
                    "panel": {
                        "type": "string",
                        "enum": ["goals", "assets", "zones", "load"],
                        "description": "Left workbench panel in 1 Import ('load' opens the Stress/FEA panel directly)."
                    },
                    "zoom_level": {
                        "type": "integer",
                        "minimum": 0,
                        "maximum": 3,
                        "description": "Assembly zoom hierarchy level L0 (whole) to L3 (single part)."
                    }
                },
                "additionalProperties": false
            },
            "outputSchema": { "type": "object" }
        },
        {
            "type": "function",
            "name": "studio_view_control",
            "description": "Control the live 3D viewport appearance and playback: explode/peel percentage, full/peel/interior/section view mode, color coding (process/progress/material/cost/stress), camera presets & projection, XYZ section plane, simulation play/pause, phase scrubber, and FDM layer. Returns a JSON object directly (structuredContent).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "peel_percent": {
                        "type": "number",
                        "minimum": 0,
                        "maximum": 100,
                        "description": "Explode/peel percentage (0 = closed assembly, 100 = fully peeled)."
                    },
                    "view_mode": {
                        "type": "string",
                        "enum": ["full", "peel", "interior", "section"]
                    },
                    "color_mode": {
                        "type": "string",
                        "enum": ["process", "progress", "material", "cost", "stress"]
                    },
                    "camera_view": {
                        "type": "string",
                        "enum": ["front", "back", "top", "bottom", "left", "right", "home", "orthographic", "perspective"]
                    },
                    "section_axis": {
                        "type": "string",
                        "enum": ["x", "y", "z", "off"]
                    },
                    "section_percent": {
                        "type": "number",
                        "minimum": 1,
                        "maximum": 99
                    },
                    "section_reverse": {
                        "type": "boolean"
                    },
                    "fullscreen": {
                        "type": "boolean"
                    },
                    "play_sim": {
                        "type": "boolean"
                    },
                    "sim_phase": {
                        "type": "number",
                        "minimum": 0,
                        "maximum": 1
                    },
                    "fdm_layer": {
                        "type": "integer",
                        "minimum": 1
                    }
                },
                "additionalProperties": false
            },
            "outputSchema": { "type": "object" }
        },
        {
            "type": "function",
            "name": "studio_run_analysis",
            "description": "Execute a real Solid Studio engineering analysis or process simulation in the live UI and return structured JSON results (structuredContent): FEA stress heatmap (with load_kg), wall sizing, datum lock, physical fit / snap / sweep, FDM or SLA slicing, mold analyses, or autonomous multi-plan optimizer.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": {
                        "type": "string",
                        "enum": [
                            "fea_stress",
                            "wall_sizing",
                            "datum_lock",
                            "physical_fit",
                            "try_snap",
                            "try_sweep",
                            "fdm_slice",
                            "sla_slice",
                            "mold_demold",
                            "mold_cooling",
                            "moldflow",
                            "mold_dfm",
                            "optimize"
                        ],
                        "description": "Which analysis or simulation to run live."
                    },
                    "part": {
                        "type": "string",
                        "description": "Optional target part_id or fuzzy name."
                    },
                    "scope": {
                        "type": "string",
                        "enum": ["assembly", "branch", "part"],
                        "description": "3D viewport framing for fea_stress: 'assembly' (L0 whole robot), 'branch' (L1 subsystem such as entire base, default when part is set), or 'part' (L3 single part)."
                    },
                    "load_kg": {
                        "type": "number",
                        "minimum": 0.01,
                        "maximum": 20,
                        "description": "Applied payload in kg for fea_stress or wall_sizing."
                    },
                    "infill_pct": {
                        "type": "number",
                        "minimum": 5,
                        "maximum": 95,
                        "description": "Optional FDM infill percentage for fdm_slice."
                    },
                    "infill_pattern": {
                        "type": "string",
                        "enum": ["gyroid", "grid", "triangles"],
                        "description": "Optional FDM infill pattern for fdm_slice."
                    },
                    "prompt": {
                        "type": "string",
                        "description": "Optional goal text for optimize (e.g. '按当前批量和目标寻优')."
                    }
                },
                "required": ["kind"],
                "additionalProperties": false
            },
            "outputSchema": { "type": "object" }
        },
        {
            "type": "function",
            "name": "studio_modify_design",
            "description": "Apply undoable engineering/manufacturing changes directly to the live project: batch quantity, global manufacturing strategy, per-part process assignment, mold resin/cooling type, undo/redo, or open the quote sheet. Returns a JSON object directly (structuredContent).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "batch_qty": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 50000,
                        "description": "Target production batch quantity in units."
                    },
                    "strategy": {
                        "type": "string",
                        "enum": ["zero_mold", "hybrid_optimal", "all_steel"],
                        "description": "Global manufacturing strategy."
                    },
                    "part": {
                        "type": "string",
                        "description": "Optional part_id or fuzzy name when assigning a process."
                    },
                    "assign_process": {
                        "type": "string",
                        "enum": ["fdm", "mold", "cnc", "sla", "sls"],
                        "description": "New process to assign to the target/selected part."
                    },
                    "mold_material": {
                        "type": "string",
                        "description": "Injection molding resin ID or alias (e.g. 'pa66_gf30', 'abs_pa757', 'pom_500p', 'pc_abs')."
                    },
                    "cooling_type": {
                        "type": "string",
                        "enum": ["conformal", "straight"]
                    },
                    "undo": {
                        "type": "boolean"
                    },
                    "redo": {
                        "type": "boolean"
                    },
                    "open_quote": {
                        "type": "boolean"
                    }
                },
                "additionalProperties": false
            },
            "outputSchema": { "type": "object" }
        },
        {
            "type": "function",
            "name": "studio_capture_screen",
            "description": "Capture a fresh live screenshot PNG plus updated Makepad UI & scene context JSON of the Solid Studio window right now. In Code Mode this returns a 2-line string: line 1 is JSON metadata and line 2 is a 'data:image/png;base64,...' URL — split on '\\n', parse line 1 with JSON.parse, and pass line 2 directly to image() (do NOT print line 2).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "note": {
                        "type": "string",
                        "description": "Optional short note about what you are verifying."
                    }
                },
                "additionalProperties": false
            }
        }
    ])
}

fn friendly_tool_label(tool: &str) -> String {
    match tool {
        "studio_inspect_model" => "读取模型数据".into(),
        "studio_navigate" => "切换界面视图".into(),
        "studio_view_control" => "调节 3D 视口".into(),
        "studio_run_analysis" => "执行工程分析".into(),
        "studio_modify_design" => "更新设计参数".into(),
        "studio_capture_screen" => "截取最新画面".into(),
        other => other.to_string(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodexMode {
    /// Safe diagnostic mode: read files, run read-only inspection commands, never mutate repo.
    ReadOnly,
    /// Full workspace-write mode with interactive owner approval on risky actions.
    WorkspaceWrite,
}

impl CodexMode {
    pub fn sandbox_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::WorkspaceWrite => "workspace-write",
        }
    }

    pub fn approval_policy_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "never",
            Self::WorkspaceWrite => "on-request",
        }
    }

    pub fn badge_label(self) -> &'static str {
        match self {
            Self::ReadOnly => "仅控界面",
            Self::WorkspaceWrite => "改源码",
        }
    }
}

#[derive(Clone, Debug)]
pub struct CodexTurnRequest {
    pub prompt: String,
    pub screen_context_json: Option<String>,
    pub images: Vec<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct PendingApproval {
    pub rpc_id: Value,
    pub method: String,
    pub summary: String,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct ToolCallRequest {
    pub rpc_id: Value,
    pub call_id: String,
    pub tool: String,
    pub arguments: Value,
}

#[derive(Clone, Debug)]
pub enum CodexEvent {
    Status {
        connected: bool,
        thread_id: Option<String>,
        note: String,
    },
    TurnStarted {
        turn_epoch: u64,
        turn_id: String,
    },
    AgentMessageStarted {
        turn_epoch: u64,
    },
    Delta {
        turn_epoch: u64,
        text: String,
    },
    Activity {
        turn_epoch: u64,
        label: String,
    },
    ApprovalRequested {
        turn_epoch: u64,
        approval: PendingApproval,
    },
    ToolCallRequested {
        turn_epoch: u64,
        request: ToolCallRequest,
    },
    TurnCompleted {
        turn_epoch: u64,
        final_text: Option<String>,
        error: Option<String>,
    },
}

enum WorkerCmd {
    SendTurn {
        turn_epoch: u64,
        req: CodexTurnRequest,
        mode: CodexMode,
        cwd: PathBuf,
    },
    RespondApproval {
        rpc_id: Value,
        decision: &'static str,
    },
    RespondToolCall {
        rpc_id: Value,
        success: bool,
        payload: ToolCallReplyPayload,
    },
    Interrupt,
    ResetThread,
    Shutdown,
}

enum ToolCallReplyPayload {
    Structured(Value),
    Error(String),
    ContentWithImage {
        text: String,
        image_png_path: Option<PathBuf>,
    },
}

pub struct CodexBridge {
    bin: Option<PathBuf>,
    cmd_tx: Option<Sender<WorkerCmd>>,
    event_rx: Receiver<CodexEvent>,
    event_tx: Sender<CodexEvent>,
    worker: Option<JoinHandle<()>>,
    pub mode: CodexMode,
    pub connected: bool,
    pub thread_id: Option<String>,
    pub active_turn_id: Option<String>,
    pub thinking: bool,
    pub activity: String,
    pub last_error: String,
    pub pending_approval: Option<PendingApproval>,
    pub turn_epoch: u64,
    pub screen_sync: bool,
}

impl Default for CodexBridge {
    fn default() -> Self {
        Self::new(paths::resolve_codex_bin())
    }
}

impl CodexBridge {
    pub fn new(bin: Option<PathBuf>) -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        Self {
            bin,
            cmd_tx: None,
            event_rx,
            event_tx,
            worker: None,
            mode: CodexMode::ReadOnly,
            connected: false,
            thread_id: None,
            active_turn_id: None,
            thinking: false,
            activity: String::new(),
            last_error: String::new(),
            pending_approval: None,
            turn_epoch: 1,
            screen_sync: true,
        }
    }

    pub fn available(&self) -> bool {
        self.bin.is_some()
    }

    fn ensure_worker(&mut self) -> Result<&Sender<WorkerCmd>, String> {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            if let Some(w) = self.worker.take() {
                let _ = w.join();
            }
            self.cmd_tx = None;
            self.connected = false;
            self.thread_id = None;
        }
        if self.cmd_tx.is_none() {
            let Some(bin) = self.bin.clone() else {
                return Err("未检测到本机 codex 命令，请先安装 Codex CLI 或设置 SOLID_CODEX_CLI。".into());
            };
            let (cmd_tx, cmd_rx) = mpsc::channel();
            let ev_tx = self.event_tx.clone();
            let handle = std::thread::Builder::new()
                .name("solid-codex-app-server".into())
                .spawn(move || run_codex_worker(bin, cmd_rx, ev_tx))
                .map_err(|e| format!("无法创建 Codex 后台线程：{e}"))?;
            self.worker = Some(handle);
            self.cmd_tx = Some(cmd_tx);
        }
        self.cmd_tx
            .as_ref()
            .ok_or_else(|| "Codex 通信通道不可用".to_string())
    }

    pub fn send_turn(&mut self, req: CodexTurnRequest, cwd: PathBuf) -> u64 {
        self.turn_epoch = self.turn_epoch.wrapping_add(1).max(1);
        let epoch = self.turn_epoch;
        self.thinking = true;
        self.activity = "连接 Codex…".into();
        self.last_error.clear();
        self.pending_approval = None;
        self.active_turn_id = None;
        let mode = self.mode;
        match self.ensure_worker() {
            Ok(tx) => {
                if tx
                    .send(WorkerCmd::SendTurn {
                        turn_epoch: epoch,
                        req,
                        mode,
                        cwd,
                    })
                    .is_err()
                {
                    self.thinking = false;
                    self.activity.clear();
                    self.last_error = "Codex 会话已断开，请重试。".into();
                    let _ = self.event_tx.send(CodexEvent::TurnCompleted {
                        turn_epoch: epoch,
                        final_text: None,
                        error: Some(self.last_error.clone()),
                    });
                    SignalToUI::set_ui_signal();
                }
            }
            Err(err) => {
                self.thinking = false;
                self.activity.clear();
                self.last_error = err.clone();
                let _ = self.event_tx.send(CodexEvent::TurnCompleted {
                    turn_epoch: epoch,
                    final_text: None,
                    error: Some(err),
                });
                SignalToUI::set_ui_signal();
            }
        }
        epoch
    }

    pub fn respond_approval(&mut self, accept: bool) {
        let Some(pending) = self.pending_approval.take() else {
            return;
        };
        let decision = if accept { "accept" } else { "decline" };
        self.activity = if accept {
            "已允许，继续执行…".into()
        } else {
            "已拒绝该操作，继续…".into()
        };
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(WorkerCmd::RespondApproval {
                rpc_id: pending.rpc_id,
                decision,
            });
        }
    }

    pub fn respond_tool_call_json(&mut self, rpc_id: Value, success: bool, value: Value) {
        if let Some(tx) = &self.cmd_tx {
            let payload = if success {
                ToolCallReplyPayload::Structured(value)
            } else {
                let err = value
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| value.to_string());
                ToolCallReplyPayload::Error(err)
            };
            let _ = tx.send(WorkerCmd::RespondToolCall {
                rpc_id,
                success,
                payload,
            });
        }
    }

    pub fn respond_tool_call(
        &mut self,
        rpc_id: Value,
        success: bool,
        text: String,
        image_png_path: Option<PathBuf>,
    ) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(WorkerCmd::RespondToolCall {
                rpc_id,
                success,
                payload: ToolCallReplyPayload::ContentWithImage {
                    text,
                    image_png_path,
                },
            });
        }
    }

    pub fn interrupt(&mut self) {
        if !self.thinking {
            return;
        }
        self.activity = "正在停止…".into();
        self.pending_approval = None;
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(WorkerCmd::Interrupt);
        }
    }

    pub fn reset_thread(&mut self) {
        self.turn_epoch = self.turn_epoch.wrapping_add(1).max(1);
        self.thread_id = None;
        self.active_turn_id = None;
        self.thinking = false;
        self.activity.clear();
        self.pending_approval = None;
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(WorkerCmd::ResetThread);
        }
    }

    pub fn toggle_mode(&mut self) -> CodexMode {
        self.mode = match self.mode {
            CodexMode::ReadOnly => CodexMode::WorkspaceWrite,
            CodexMode::WorkspaceWrite => CodexMode::ReadOnly,
        };
        // Sandbox mode is bound at thread/start, so open a fresh thread next turn.
        self.reset_thread();
        self.mode
    }

    pub fn poll_events(&mut self) -> Vec<CodexEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            match &ev {
                CodexEvent::Status {
                    connected,
                    thread_id,
                    note,
                } => {
                    self.connected = *connected;
                    if thread_id.is_some() {
                        self.thread_id = thread_id.clone();
                    }
                    if !note.is_empty() && !*connected {
                        self.last_error = note.clone();
                    }
                    out.push(ev);
                }
                CodexEvent::TurnStarted {
                    turn_epoch,
                    turn_id,
                } => {
                    if *turn_epoch != self.turn_epoch {
                        continue;
                    }
                    self.active_turn_id = Some(turn_id.clone());
                    self.activity = "思考中…".into();
                    out.push(ev);
                }
                CodexEvent::AgentMessageStarted { turn_epoch } => {
                    if *turn_epoch != self.turn_epoch {
                        continue;
                    }
                    out.push(ev);
                }
                CodexEvent::Delta { turn_epoch, .. } => {
                    if *turn_epoch != self.turn_epoch {
                        continue;
                    }
                    self.activity = "回复中…".into();
                    out.push(ev);
                }
                CodexEvent::Activity { turn_epoch, label } => {
                    if *turn_epoch != self.turn_epoch {
                        continue;
                    }
                    self.activity = label.clone();
                    out.push(ev);
                }
                CodexEvent::ApprovalRequested {
                    turn_epoch,
                    approval,
                } => {
                    if *turn_epoch != self.turn_epoch {
                        continue;
                    }
                    self.pending_approval = Some(approval.clone());
                    self.activity = "等待你确认工具权限…".into();
                    out.push(ev);
                }
                CodexEvent::ToolCallRequested {
                    turn_epoch,
                    request,
                } => {
                    if *turn_epoch != self.turn_epoch {
                        // Never strand codex app-server waiting for a stale turn's tool reply.
                        if let Some(tx) = &self.cmd_tx {
                            let _ = tx.send(WorkerCmd::RespondToolCall {
                                rpc_id: request.rpc_id.clone(),
                                success: false,
                                payload: ToolCallReplyPayload::Error("turn cancelled".into()),
                            });
                        }
                        continue;
                    }
                    self.activity = format!("驱动界面: {}", friendly_tool_label(&request.tool));
                    out.push(ev);
                }
                CodexEvent::TurnCompleted {
                    turn_epoch, error, ..
                } => {
                    if *turn_epoch != self.turn_epoch {
                        continue;
                    }
                    self.thinking = false;
                    self.active_turn_id = None;
                    self.pending_approval = None;
                    self.activity.clear();
                    if let Some(e) = error {
                        self.last_error = e.clone();
                    }
                    out.push(ev);
                }
            }
        }
        out
    }

    pub fn status_badge(&self) -> String {
        if !self.available() {
            return "未装 Codex".into();
        }
        if self.pending_approval.is_some() {
            return "待确认权限".into();
        }
        if self.thinking {
            if self.activity.is_empty() {
                return "思考中…".into();
            }
            return self.activity.clone();
        }
        if self.thread_id.is_some() {
            return format!("Codex · {}", self.mode.badge_label());
        }
        format!("Codex 就绪 · {}", self.mode.badge_label())
    }

    pub fn shutdown(&mut self) {
        self.turn_epoch = self.turn_epoch.wrapping_add(1).max(1);
        self.thinking = false;
        self.pending_approval = None;
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(WorkerCmd::Shutdown);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        self.connected = false;
        self.thread_id = None;
    }
}

impl Drop for CodexBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct LiveServer {
    child: Child,
    stdin: std::process::ChildStdin,
    stdout_rx: Receiver<Option<String>>,
    next_id: u64,
    thread_id: Option<String>,
    thread_mode: Option<CodexMode>,
    thread_cwd: Option<PathBuf>,
    active_turn_id: Option<String>,
}

impl LiveServer {
    fn spawn(bin: &Path) -> Result<Self, String> {
        let mut cmd = Command::new(bin);
        cmd.arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(ch) = std::env::var_os("SOLID_CODEX_HOME").filter(|s| !s.is_empty()) {
            cmd.env("CODEX_HOME", ch);
        } else if let Some(home) = paths::input_home() {
            let candidate = home.join(".codex");
            if candidate.is_dir() {
                cmd.env("CODEX_HOME", candidate);
            }
        }
        if let Some(p) = std::env::var_os("SOLID_CODEX_PATH").filter(|s| !s.is_empty()) {
            cmd.env("PATH", p);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("无法启动 codex app-server（{e}）"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "codex app-server stdin 不可用".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "codex app-server stdout 不可用".to_string())?;

        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("solid-codex-stdout".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => {
                            let _ = tx.send(None);
                            break;
                        }
                        Ok(_) => {
                            let trimmed = line.trim().to_string();
                            if !trimmed.is_empty() && tx.send(Some(trimmed)).is_err() {
                                break;
                            }
                        }
                        Err(_) => {
                            let _ = tx.send(None);
                            break;
                        }
                    }
                }
            });

        let mut srv = Self {
            child,
            stdin,
            stdout_rx: rx,
            next_id: 1_000,
            thread_id: None,
            thread_mode: None,
            thread_cwd: None,
            active_turn_id: None,
        };
        srv.initialize()?;
        Ok(srv)
    }

    fn send_json(&mut self, value: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(value).map_err(|e| e.to_string())?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("写入 Codex 通道失败：{e}"))
    }

    fn next_rpc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn initialize(&mut self) -> Result<(), String> {
        let id = self.next_rpc_id();
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "clientInfo": {
                    "name": "solid-studio",
                    "version": "3.0.0"
                },
                "capabilities": {
                    "experimentalApi": true
                }
            }
        }))?;
        let resp = self.wait_for_id(id, Duration::from_secs(20))?;
        if let Some(err) = resp.get("error") {
            return Err(format!("Codex 握手失败：{err}"));
        }
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "method": "initialized",
            "params": {}
        }))
    }

    fn wait_for_id(&mut self, expected_id: u64, timeout: Duration) -> Result<Value, String> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            if rem.is_zero() {
                return Err("等待 Codex 响应超时".into());
            }
            match self.stdout_rx.recv_timeout(rem.min(Duration::from_millis(200))) {
                Ok(Some(line)) => {
                    let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if msg.get("method").is_none()
                        && msg.get("id").and_then(Value::as_u64) == Some(expected_id)
                    {
                        return Ok(msg);
                    }
                }
                Ok(None) => return Err("Codex 进程意外退出".into()),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("Codex 输出流已关闭".into()),
            }
        }
    }

    fn ensure_thread(&mut self, mode: CodexMode, cwd: &Path) -> Result<String, String> {
        if let Some(tid) = &self.thread_id {
            if self.thread_mode == Some(mode) && self.thread_cwd.as_deref() == Some(cwd) {
                return Ok(tid.clone());
            }
        }
        let id = self.next_rpc_id();
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "thread/start",
            "params": {
                "cwd": cwd.display().to_string(),
                "sandbox": mode.sandbox_str(),
                "approvalPolicy": mode.approval_policy_str(),
                "developerInstructions": instructions_for_mode(mode),
                "config": thread_config_for_mode(mode),
                "dynamicTools": studio_dynamic_tools_schema(),
            }
        }))?;
        let resp = self.wait_for_id(id, Duration::from_secs(30))?;
        if let Some(err) = resp.get("error") {
            return Err(format!("创建 Codex 对话线程失败：{err}"));
        }
        let tid = resp["result"]["thread"]["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Codex 未返回有效 thread.id".to_string())?
            .to_string();
        self.thread_id = Some(tid.clone());
        self.thread_mode = Some(mode);
        self.thread_cwd = Some(cwd.to_path_buf());
        Ok(tid)
    }

    fn send_interrupt(&mut self) {
        if let (Some(tid), Some(turn_id)) = (self.thread_id.clone(), self.active_turn_id.clone()) {
            let id = self.next_rpc_id();
            let _ = self.send_json(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "turn/interrupt",
                "params": {
                    "threadId": tid,
                    "turnId": turn_id,
                }
            }));
        }
    }

    fn kill_and_reap(&mut self) {
        #[cfg(unix)]
        {
            let pid = self.child.id();
            if pid > 0 {
                // Best-effort SIGKILL to the server's process group so child helpers never orphan.
                let _ = Command::new("kill")
                    .args(["-9", &format!("-{pid}")])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for LiveServer {
    fn drop(&mut self) {
        self.kill_and_reap();
    }
}

fn format_turn_input(req: &CodexTurnRequest) -> Value {
    let mut items = Vec::new();
    for path in &req.images {
        if path.is_file() {
            items.push(json!({
                "type": "localImage",
                "path": path.display().to_string(),
            }));
        }
    }
    let mut text = String::new();
    if let Some(ctx) = &req.screen_context_json {
        text.push_str("[Solid Studio 实时屏幕与控件上下文 JSON]\n```json\n");
        text.push_str(ctx);
        text.push_str("\n```\n\n");
    }
    text.push_str("[用户消息]\n");
    text.push_str(req.prompt.trim());
    items.push(json!({
        "type": "text",
        "text": text,
    }));
    Value::Array(items)
}

fn describe_item_activity(item: &Value) -> Option<String> {
    let kind = item.get("type").and_then(Value::as_str)?;
    match kind {
        "reasoning" => Some("推理分析中…".into()),
        "commandExecution" => {
            let cmd = item
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("命令");
            let short: String = cmd.chars().take(28).collect();
            Some(format!("执行: {short}"))
        }
        "fileChange" => Some("编辑代码中…".into()),
        "mcpToolCall" => {
            let tool = item
                .get("tool")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("MCP 工具");
            Some(format!("调用工具: {tool}"))
        }
        "dynamicToolCall" => {
            let tool = item
                .get("tool")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("Studio 工具");
            Some(format!("驱动界面: {}", friendly_tool_label(tool)))
        }
        "webSearch" => Some("联网检索中…".into()),
        "imageView" => Some("查看屏幕截图…".into()),
        _ => None,
    }
}

fn parse_tool_call_request(msg: &Value) -> Option<ToolCallRequest> {
    let rpc_id = msg.get("id")?.clone();
    if rpc_id.is_null() {
        return None;
    }
    if msg.get("method").and_then(Value::as_str) != Some("item/tool/call") {
        return None;
    }
    let params = msg.get("params")?;
    let tool = params.get("tool").and_then(Value::as_str)?.to_string();
    let call_id = params
        .get("callId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| Value::Object(Default::default()));
    Some(ToolCallRequest {
        rpc_id,
        call_id,
        tool,
        arguments,
    })
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn build_tool_call_response(
    rpc_id: Value,
    success: bool,
    payload: ToolCallReplyPayload,
) -> Value {
    let result = match payload {
        ToolCallReplyPayload::Structured(structured) => json!({
            "success": success,
            "structuredContent": structured,
        }),
        ToolCallReplyPayload::Error(msg) => json!({
            "success": false,
            "errorMessage": msg,
        }),
        ToolCallReplyPayload::ContentWithImage {
            text,
            image_png_path,
        } => {
            let mut items = vec![json!({
                "type": "inputText",
                "text": text,
            })];
            if let Some(path) = image_png_path {
                if let Ok(bytes) = std::fs::read(&path) {
                    if !bytes.is_empty() {
                        let b64 = encode_base64(&bytes);
                        items.push(json!({
                            "type": "inputImage",
                            "imageUrl": format!("data:image/png;base64,{b64}"),
                        }));
                    }
                }
            }
            json!({
                "success": success,
                "contentItems": items,
            })
        }
    };
    json!({
        "jsonrpc": "2.0",
        "id": rpc_id,
        "result": result,
    })
}

/// After sending `turn/interrupt` on a superseded turn, briefly drain until
/// `turn/completed` arrives (replying cleanly to any in-flight tool calls so the
/// server does not block waiting for a reply before winding down the old turn).
fn drain_interrupted_turn(srv: &mut LiveServer, max_wait: Duration) {
    let deadline = std::time::Instant::now() + max_wait;
    while std::time::Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(std::time::Instant::now());
        match srv.stdout_rx.recv_timeout(rem.min(Duration::from_millis(80))) {
            Ok(Some(line)) => {
                let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if let Some(req) = parse_tool_call_request(&msg) {
                    let resp = build_tool_call_response(
                        req.rpc_id,
                        false,
                        ToolCallReplyPayload::Error("turn superseded by newer user message".into()),
                    );
                    let _ = srv.send_json(&resp);
                    continue;
                }
                if msg.get("method").and_then(Value::as_str) == Some("turn/completed") {
                    srv.active_turn_id = None;
                    return;
                }
            }
            _ => break,
        }
    }
    srv.active_turn_id = None;
}

fn parse_approval_request(msg: &Value) -> Option<PendingApproval> {
    let rpc_id = msg.get("id")?.clone();
    if rpc_id.is_null() {
        return None;
    }
    let method = msg.get("method")?.as_str()?;
    let params = msg.get("params").unwrap_or(&Value::Null);
    match method {
        "item/commandExecution/requestApproval" | "execCommandApproval" => {
            let cmd = params
                .get("command")
                .and_then(|v| {
                    v.as_str().map(str::to_string).or_else(|| {
                        v.as_array().map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                    })
                })
                .unwrap_or_else(|| "执行本地命令".into());
            let reason = params
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("");
            Some(PendingApproval {
                rpc_id,
                method: method.into(),
                summary: format!("命令审批: {}", cmd.chars().take(48).collect::<String>()),
                detail: if reason.is_empty() {
                    cmd
                } else {
                    format!("{cmd}\n原因：{reason}")
                },
            })
        }
        "item/fileChange/requestApproval" | "applyPatchApproval" => {
            let reason = params
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("Codex 请求修改工作区文件");
            Some(PendingApproval {
                rpc_id,
                method: method.into(),
                summary: "文件修改审批".into(),
                detail: reason.into(),
            })
        }
        _ => None,
    }
}

fn emit(ev_tx: &Sender<CodexEvent>, ev: CodexEvent) {
    let _ = ev_tx.send(ev);
    SignalToUI::set_ui_signal();
}

fn run_codex_worker(bin: PathBuf, cmd_rx: Receiver<WorkerCmd>, ev_tx: Sender<CodexEvent>) {
    let mut server: Option<LiveServer> = None;
    let mut pending_cmd: Option<WorkerCmd> = None;

    loop {
        let cmd = match pending_cmd.take() {
            Some(c) => c,
            None => match cmd_rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            },
        };
        match cmd {
            WorkerCmd::Shutdown => break,
            WorkerCmd::ResetThread => {
                if let Some(srv) = server.as_mut() {
                    srv.send_interrupt();
                    srv.thread_id = None;
                    srv.active_turn_id = None;
                }
            }
            WorkerCmd::Interrupt => {
                if let Some(srv) = server.as_mut() {
                    srv.send_interrupt();
                }
            }
            WorkerCmd::RespondApproval { rpc_id, decision } => {
                if let Some(srv) = server.as_mut() {
                    let _ = srv.send_json(&json!({
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "result": { "decision": decision }
                    }));
                }
            }
            WorkerCmd::RespondToolCall {
                rpc_id,
                success,
                payload,
            } => {
                if let Some(srv) = server.as_mut() {
                    let resp = build_tool_call_response(rpc_id, success, payload);
                    let _ = srv.send_json(&resp);
                }
            }
            WorkerCmd::SendTurn {
                turn_epoch,
                req,
                mode,
                cwd,
            } => {
                if server.is_none() {
                    match LiveServer::spawn(&bin) {
                        Ok(srv) => {
                            emit(
                                &ev_tx,
                                CodexEvent::Status {
                                    connected: true,
                                    thread_id: None,
                                    note: String::new(),
                                },
                            );
                            server = Some(srv);
                        }
                        Err(err) => {
                            emit(
                                &ev_tx,
                                CodexEvent::Status {
                                    connected: false,
                                    thread_id: None,
                                    note: err.clone(),
                                },
                            );
                            emit(
                                &ev_tx,
                                CodexEvent::TurnCompleted {
                                    turn_epoch,
                                    final_text: None,
                                    error: Some(err),
                                },
                            );
                            continue;
                        }
                    }
                }

                let Some(srv) = server.as_mut() else {
                    continue;
                };
                let tid = match srv.ensure_thread(mode, &cwd) {
                    Ok(t) => {
                        emit(
                            &ev_tx,
                            CodexEvent::Status {
                                connected: true,
                                thread_id: Some(t.clone()),
                                note: String::new(),
                            },
                        );
                        t
                    }
                    Err(err) => {
                        server = None;
                        emit(
                            &ev_tx,
                            CodexEvent::TurnCompleted {
                                turn_epoch,
                                final_text: None,
                                error: Some(err),
                            },
                        );
                        continue;
                    }
                };

                let rpc_id = srv.next_rpc_id();
                let input = format_turn_input(&req);
                if let Err(err) = srv.send_json(&json!({
                    "jsonrpc": "2.0",
                    "id": rpc_id,
                    "method": "turn/start",
                    "params": {
                        "threadId": tid,
                        "input": input,
                    }
                })) {
                    server = None;
                    emit(
                        &ev_tx,
                        CodexEvent::TurnCompleted {
                            turn_epoch,
                            final_text: None,
                            error: Some(err),
                        },
                    );
                    continue;
                }

                let mut last_agent_text: Option<String> = None;
                let mut turn_error: Option<String> = None;
                let mut server_broken = false;

                // Stream notifications while also servicing mid-turn approvals, interrupts, or shutdown.
                let mut superseded_by_new_turn = false;
                loop {
                    // Drain any control commands (approval verdict / interrupt / reset / shutdown / new turn) first.
                    let mut should_exit_turn = false;
                    let mut should_shutdown = false;
                    while let Ok(ctl) = cmd_rx.try_recv() {
                        match ctl {
                            WorkerCmd::RespondApproval { rpc_id, decision } => {
                                let _ = srv.send_json(&json!({
                                    "jsonrpc": "2.0",
                                    "id": rpc_id,
                                    "result": { "decision": decision }
                                }));
                            }
                            WorkerCmd::RespondToolCall {
                                rpc_id,
                                success,
                                payload,
                            } => {
                                let resp = build_tool_call_response(rpc_id, success, payload);
                                let _ = srv.send_json(&resp);
                            }
                            WorkerCmd::Interrupt => {
                                srv.send_interrupt();
                            }
                            WorkerCmd::ResetThread => {
                                srv.send_interrupt();
                                drain_interrupted_turn(srv, Duration::from_millis(800));
                                srv.thread_id = None;
                                srv.active_turn_id = None;
                                should_exit_turn = true;
                            }
                            WorkerCmd::Shutdown => {
                                srv.send_interrupt();
                                should_exit_turn = true;
                                should_shutdown = true;
                            }
                            next @ WorkerCmd::SendTurn { .. } => {
                                // Gracefully interrupt the superseded turn and immediately run the newer user message!
                                srv.send_interrupt();
                                drain_interrupted_turn(srv, Duration::from_millis(1200));
                                pending_cmd = Some(next);
                                superseded_by_new_turn = true;
                                should_exit_turn = true;
                            }
                        }
                    }
                    if should_shutdown {
                        drop(server.take());
                        return;
                    }
                    if should_exit_turn {
                        break;
                    }

                    match srv.stdout_rx.recv_timeout(Duration::from_millis(60)) {
                        Ok(Some(line)) => {
                            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                                continue;
                            };
                            // Response to our turn/start request (JSON-RPC responses NEVER carry a "method" field;
                            // server-initiated requests like `item/tool/call` have their own independent `id` sequence!)
                            if msg.get("method").is_none()
                                && msg.get("id").and_then(Value::as_u64) == Some(rpc_id)
                            {
                                if let Some(err) = msg.get("error") {
                                    turn_error = Some(format!("Codex 拒绝请求：{err}"));
                                    break;
                                }
                                if let Some(turn_id) = msg["result"]["turn"]["id"].as_str() {
                                    srv.active_turn_id = Some(turn_id.to_string());
                                    emit(
                                        &ev_tx,
                                        CodexEvent::TurnStarted {
                                            turn_epoch,
                                            turn_id: turn_id.to_string(),
                                        },
                                    );
                                }
                                continue;
                            }

                            // Server-initiated dynamic tool call (e.g. studio_navigate, studio_run_analysis)
                            if let Some(request) = parse_tool_call_request(&msg) {
                                emit(
                                    &ev_tx,
                                    CodexEvent::ToolCallRequested {
                                        turn_epoch,
                                        request,
                                    },
                                );
                                continue;
                            }

                            // Server-initiated approval request
                            if let Some(approval) = parse_approval_request(&msg) {
                                emit(
                                    &ev_tx,
                                    CodexEvent::ApprovalRequested {
                                        turn_epoch,
                                        approval,
                                    },
                                );
                                continue;
                            }

                            // Streaming notifications
                            let Some(method) = msg.get("method").and_then(Value::as_str) else {
                                continue;
                            };
                            let params = msg.get("params").unwrap_or(&Value::Null);
                            match method {
                                "turn/started" => {
                                    if let Some(turn_id) = params["turn"]["id"].as_str() {
                                        srv.active_turn_id = Some(turn_id.to_string());
                                        emit(
                                            &ev_tx,
                                            CodexEvent::TurnStarted {
                                                turn_epoch,
                                                turn_id: turn_id.to_string(),
                                            },
                                        );
                                    }
                                }
                                "item/agentMessage/delta" => {
                                    if let Some(delta) = params["delta"].as_str() {
                                        if !delta.is_empty() {
                                            emit(
                                                &ev_tx,
                                                CodexEvent::Delta {
                                                    turn_epoch,
                                                    text: delta.to_string(),
                                                },
                                            );
                                        }
                                    }
                                }
                                "item/started" => {
                                    let item = &params["item"];
                                    if item.get("type").and_then(Value::as_str) == Some("agentMessage") {
                                        emit(&ev_tx, CodexEvent::AgentMessageStarted { turn_epoch });
                                    } else if let Some(label) = describe_item_activity(item) {
                                        emit(&ev_tx, CodexEvent::Activity { turn_epoch, label });
                                    }
                                }
                                "item/completed" => {
                                    let item = &params["item"];
                                    if item.get("type").and_then(Value::as_str) == Some("agentMessage")
                                    {
                                        if let Some(txt) = item.get("text").and_then(Value::as_str) {
                                            if !txt.trim().is_empty() {
                                                last_agent_text = Some(txt.to_string());
                                            }
                                        }
                                    }
                                }
                                "error" => {
                                    if let Some(e) = params["error"]["message"]
                                        .as_str()
                                        .or_else(|| params["message"].as_str())
                                    {
                                        turn_error = Some(e.to_string());
                                    }
                                }
                                "turn/completed" => {
                                    srv.active_turn_id = None;
                                    if let Some(e) = params["turn"]["error"]["message"]
                                        .as_str()
                                        .or_else(|| params["turn"]["error"].as_str())
                                    {
                                        turn_error = Some(e.to_string());
                                    }
                                    // Also scan items in turn/completed if final agentMessage wasn't seen yet.
                                    if last_agent_text.is_none() {
                                        if let Some(items) = params["turn"]["items"].as_array() {
                                            for item in items.iter().rev() {
                                                if item.get("type").and_then(Value::as_str)
                                                    == Some("agentMessage")
                                                {
                                                    if let Some(t) =
                                                        item.get("text").and_then(Value::as_str)
                                                    {
                                                        if !t.trim().is_empty() {
                                                            last_agent_text = Some(t.to_string());
                                                            break;
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    break;
                                }
                                _ => {}
                            }
                        }
                        Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            server_broken = true;
                            turn_error = Some("Codex 服务进程意外退出".into());
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    }
                }

                if server_broken {
                    server = None;
                    emit(
                        &ev_tx,
                        CodexEvent::Status {
                            connected: false,
                            thread_id: None,
                            note: "Codex 服务已断开".into(),
                        },
                    );
                }

                if !superseded_by_new_turn {
                    emit(
                        &ev_tx,
                        CodexEvent::TurnCompleted {
                            turn_epoch,
                            final_text: last_agent_text,
                            error: turn_error,
                        },
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn mock_app_server_persists_thread_streams_deltas_images_and_approvals() {
        let dir = std::env::temp_dir().join(format!(
            "solid-codex-bridge-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let img = dir.join("frame.png");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\n").unwrap();
        let script = dir.join("fake-codex.sh");
        let log_file = dir.join("requests.jsonl");
        let _ = std::fs::remove_file(&log_file);

        let body = format!(
            r#"#!/usr/bin/env python3
import sys, json
log = open({log:?}, "a", buffering=1)
turn_count = 0
for line in sys.stdin:
    line = line.strip()
    if not line: continue
    log.write(line + "\n")
    msg = json.loads(line)
    m = msg.get("method")
    mid = msg.get("id")
    if m == "initialize":
        print(json.dumps({{"id": mid, "result": {{"userAgent": "fake-codex"}}}}), flush=True)
    elif m == "thread/start":
        print(json.dumps({{"id": mid, "result": {{"thread": {{"id": "thr-persist-1"}}}}}}), flush=True)
    elif m == "turn/start":
        turn_count += 1
        tid = msg["params"]["threadId"]
        imgs = [x for x in msg["params"]["input"] if x.get("type") == "localImage"]
        print(json.dumps({{"id": mid, "result": {{"turn": {{"id": f"turn-{{turn_count}}"}}}}}}), flush=True)
        print(json.dumps({{"method": "turn/started", "params": {{"threadId": tid, "turn": {{"id": f"turn-{{turn_count}}"}}}}}}), flush=True)
        if turn_count == 1:
            print(json.dumps({{"method": "item/started", "params": {{"item": {{"type": "imageView"}}}}}}), flush=True)
            print(json.dumps({{"id": 99, "method": "item/commandExecution/requestApproval", "params": {{"command": "rg zoom_rail studio/src", "reason": "inspect widget"}}}}), flush=True)
            verdict = json.loads(sys.stdin.readline())
            log.write(json.dumps(verdict) + "\n")
            dec = verdict["result"]["decision"]
            print(json.dumps({{"method": "item/agentMessage/delta", "params": {{"delta": f"看到{{len(imgs)}}张图,"}}}}), flush=True)
            print(json.dumps({{"method": "item/agentMessage/delta", "params": {{"delta": f"审批={{dec}}"}}}}), flush=True)
            print(json.dumps({{"method": "item/completed", "params": {{"item": {{"type": "agentMessage", "text": f"看到{{len(imgs)}}张图,审批={{dec}}"}}}}}}), flush=True)
        else:
            print(json.dumps({{"method": "item/agentMessage/delta", "params": {{"delta": f"同线程续聊:{{tid}}"}}}}), flush=True)
            print(json.dumps({{"method": "item/completed", "params": {{"item": {{"type": "agentMessage", "text": f"同线程续聊:{{tid}}"}}}}}}), flush=True)
        print(json.dumps({{"method": "turn/completed", "params": {{"threadId": tid, "turn": {{"id": f"turn-{{turn_count}}"}}}}}}), flush=True)
"#,
            log = log_file.display().to_string()
        );
        std::fs::write(&script, body).unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();

        let mut bridge = CodexBridge::new(Some(script));
        bridge.mode = CodexMode::WorkspaceWrite;
        bridge.send_turn(
            CodexTurnRequest {
                prompt: "分析截图中 zoom_rail 的问题".into(),
                screen_context_json: Some(r#"{"zoom_level":1}"#.into()),
                images: vec![img.clone()],
            },
            dir.clone(),
        );

        let mut streamed = String::new();
        let mut saw_activity = false;
        let mut saw_approval = false;
        let mut final_1 = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline && final_1.is_none() {
            for ev in bridge.poll_events() {
                match ev {
                    CodexEvent::Activity { label, .. } if label.contains("截图") => {
                        saw_activity = true;
                    }
                    CodexEvent::ApprovalRequested { approval, .. } => {
                        assert!(approval.summary.contains("rg zoom_rail"));
                        saw_approval = true;
                        bridge.respond_approval(true);
                    }
                    CodexEvent::Delta { text, .. } => streamed.push_str(&text),
                    CodexEvent::TurnCompleted { final_text, error, .. } => {
                        assert!(error.is_none(), "unexpected error: {error:?}");
                        final_1 = final_text;
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(saw_activity);
        assert!(saw_approval);
        assert_eq!(streamed, "看到1张图,审批=accept");
        assert_eq!(final_1.as_deref(), Some("看到1张图,审批=accept"));
        assert_eq!(bridge.thread_id.as_deref(), Some("thr-persist-1"));

        // Second turn MUST reuse the exact same threadId without calling thread/start again!
        bridge.send_turn(
            CodexTurnRequest {
                prompt: "继续追问".into(),
                screen_context_json: None,
                images: vec![],
            },
            dir.clone(),
        );
        let mut final_2 = None;
        let deadline2 = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline2 && final_2.is_none() {
            for ev in bridge.poll_events() {
                if let CodexEvent::TurnCompleted { final_text, error, .. } = ev {
                    assert!(error.is_none());
                    final_2 = final_text;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(final_2.as_deref(), Some("同线程续聊:thr-persist-1"));

        bridge.shutdown();
        let reqs = std::fs::read_to_string(&log_file).unwrap();
        assert_eq!(reqs.matches("\"thread/start\"").count(), 1, "must reuse persistent thread!");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mock_app_server_dynamic_tools_roundtrip_id_zero_and_input_image() {
        assert_eq!(encode_base64(b"hi!"), "aGkh");
        assert_eq!(encode_base64(b"solid"), "c29saWQ=");

        let dir = std::env::temp_dir().join(format!(
            "solid-codex-dyntools-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let shot = dir.join("shot.png");
        std::fs::write(&shot, b"\x89PNG\r\n\x1a\nDATA").unwrap();
        let script = dir.join("fake-codex-tools.sh");
        let log_file = dir.join("tools.jsonl");
        let _ = std::fs::remove_file(&log_file);

        let body = format!(
            r#"#!/usr/bin/env python3
import sys, json
log = open({log:?}, "a", buffering=1)
for line in sys.stdin:
    line = line.strip()
    if not line: continue
    log.write(line + "\n")
    msg = json.loads(line)
    m = msg.get("method")
    mid = msg.get("id")
    if m == "initialize":
        assert msg["params"]["capabilities"]["experimentalApi"] is True
        print(json.dumps({{"id": mid, "result": {{"userAgent": "fake"}}}}), flush=True)
    elif m == "thread/start":
        cfg = msg["params"]["config"]
        assert cfg["features.shell_tool"] is False
        assert cfg["skills.include_instructions"] is False
        dt = msg["params"]["dynamicTools"]
        names = [t["name"] for t in dt]
        assert "studio_navigate" in names and "studio_capture_screen" in names
        assert all(t.get("type") == "function" for t in dt)
        print(json.dumps({{"id": mid, "result": {{"thread": {{"id": "thr-tools-1"}}}}}}), flush=True)
    elif m == "turn/start":
        tid = msg["params"]["threadId"]
        print(json.dumps({{"id": mid, "result": {{"turn": {{"id": "t1"}}}}}}), flush=True)
        print(json.dumps({{"method": "turn/started", "params": {{"threadId": tid, "turn": {{"id": "t1"}}}}}}), flush=True)
        # 1) Deliberately use id: 0 to verify id==0 is never dropped!
        print(json.dumps({{"id": 0, "method": "item/tool/call", "params": {{"threadId": tid, "turnId": "t1", "callId": "call-0", "tool": "studio_capture_screen", "arguments": {{"note": "verify"}}}}}}), flush=True)
        resp = json.loads(sys.stdin.readline())
        log.write(json.dumps(resp) + "\n")
        assert resp["id"] == 0
        assert resp["result"]["success"] is True
        items = resp["result"]["contentItems"]
        assert items[0]["type"] == "inputText"
        assert items[1]["type"] == "inputImage"
        assert items[1]["imageUrl"].startswith("data:image/png;base64,")
        # 2) Deliberately collide server id with client turn/start rpc_id (mid) AND verify structuredContent reply!
        print(json.dumps({{"id": mid, "method": "item/tool/call", "params": {{"threadId": tid, "turnId": "t1", "callId": "call-collide", "tool": "studio_navigate", "arguments": {{"stage": "allocate"}}}}}}), flush=True)
        resp2 = json.loads(sys.stdin.readline())
        log.write(json.dumps(resp2) + "\n")
        assert resp2["id"] == mid and resp2["result"]["success"] is True
        assert resp2["result"]["structuredContent"]["stage"] == "Allocate"
        text = "已驱动并截屏确认:" + items[0]["text"] + "+" + resp2["result"]["structuredContent"]["stage"]
        print(json.dumps({{"method": "item/agentMessage/delta", "params": {{"delta": text}}}}), flush=True)
        print(json.dumps({{"method": "item/completed", "params": {{"item": {{"type": "agentMessage", "text": text}}}}}}), flush=True)
        print(json.dumps({{"method": "turn/completed", "params": {{"threadId": tid, "turn": {{"id": "t1"}}}}}}), flush=True)
"#,
            log = log_file.display().to_string()
        );
        std::fs::write(&script, body).unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();

        let mut bridge = CodexBridge::new(Some(script));
        bridge.send_turn(
            CodexTurnRequest {
                prompt: "展示并截屏".into(),
                screen_context_json: None,
                images: vec![],
            },
            dir.clone(),
        );

        let mut saw_capture = false;
        let mut saw_collide_nav = false;
        let mut final_text = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline && final_text.is_none() {
            for ev in bridge.poll_events() {
                match ev {
                    CodexEvent::ToolCallRequested { request, .. } => {
                        if request.tool == "studio_capture_screen" {
                            assert_eq!(request.rpc_id, json!(0));
                            assert_eq!(request.arguments["note"], "verify");
                            saw_capture = true;
                            bridge.respond_tool_call(
                                request.rpc_id,
                                true,
                                "stage=Adapt".into(),
                                Some(shot.clone()),
                            );
                        } else if request.tool == "studio_navigate" {
                            assert_eq!(request.arguments["stage"], "allocate");
                            saw_collide_nav = true;
                            bridge.respond_tool_call_json(
                                request.rpc_id,
                                true,
                                json!({ "ok": true, "stage": "Allocate" }),
                            );
                        }
                    }
                    CodexEvent::TurnCompleted {
                        final_text: ft,
                        error,
                        ..
                    } => {
                        assert!(error.is_none(), "unexpected error: {error:?}");
                        final_text = ft;
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(saw_capture, "must receive id=0 item/tool/call");
        assert!(saw_collide_nav, "must receive id-colliding item/tool/call without swallowing");
        assert_eq!(
            final_text.as_deref(),
            Some("已驱动并截屏确认:stage=Adapt+Allocate")
        );
        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
