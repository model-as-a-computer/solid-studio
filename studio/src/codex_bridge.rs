//! Persistent multi-agent JSON-RPC 2.0 (JSONL over stdio) assistant bridge.
//!
//! Supports three local agent runtimes using the Aisle / Hagency no-credential model:
//! - **Codex** (`codex app-server`): persistent `thread/start` + `turn/start`,
//!   native host `dynamicTools` (`structuredContent`), multimodal `localImage`, approvals.
//! - **AGY / Antigravity** (`agy acp --stdio`): persistent ACP v1 `session/new` +
//!   `session/prompt` (multimodal PNG `image` blocks + text), live model/thought_level
//!   switching (`session/set_config_option`), streaming `session/update`, interactive
//!   `session/request_permission`, and `session/cancel`.
//! - **Octos** (`octos serve --stdio --solo`): persistent OUP 3.0 `session/open` +
//!   `turn/start`, streaming `message/reasoning_delta` & `message/delta`, and `turn/interrupt`.

use crate::agent_setup::{apply_runtime_env, AgentProfile, AgentRuntime};
use makepad_widgets::SignalToUI;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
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
- 你只能通过 12 个原生 `studio_*` 工具驱动 Solid Studio 实时界面与工程引擎：\n\
  1. `studio_inspect_model`：查询整机与各部件元数据、TCO、FEA 逐件受力（含已求解件数值与失败件原因）、FDM 切片状态。\n\
  2. `studio_repair_geometry` 支持单件、分支和全部待修复件。精密修复请用 `precision`，自适应缝合、局部重构并校验双向曲面偏差，`max_deviation_mm` 默认 0.05 mm。未通过的零件保留原网格。默认禁止自动体素重建。\n\
  3. `studio_measure`：原生 3D 几何测量、视口标尺与干涉检测（单件尺寸与 3D X×Y×Z 标尺、两点 3D 测距 `point_to_point`、两件间距/碰撞、整机全局 X 光干涉碰撞扫描、拓扑缺陷详情）。\n\
  4. `studio_edit_geometry`：原生纯 Rust 直接建模与布尔特征修改（平面裁切去耳朵 `trim_plane`、方槽切除 `cut_box`、在顶面/侧面加装加强板 `add_plate`、批量钻孔与沉头孔 `drill_hole`、加圆柱/凸台/加强筋 `add_box`/`add_cylinder`/`add_rib`、拆分+定位销 `split_half`、抽壳+排液孔 `hollow_shell`、平移旋转缩放、两件布尔并/差/交 `boolean_part`；支持 `ops` 原子组合，实时刷新 3D 视口、TCO、切片与 FEA，支持一键撤销）。\n\
  5. `studio_prep_process`：全工艺专属前处理与 CAM/DXF 导出：\n\
     - 增材：FDM 自动最优摆放 `auto_orient` / 有机树状支撑 `set_supports` / 256×256 多件排盘与真实 `.gcode.3mf` 导出 `nest_plates`；SLA 抽壳排液与吸盘孤岛审计 `sla/auto_prep`；SLS 3D 排包与清粉检测 `sls/nest_3d`；\n\
     - 减材 CNC：`cnc/afr`（3D 孔/深径比/槽腔/内尖角/薄壁/倒扣特征识别）、`cnc/gcode`（自动生成面铣+等高开粗+精铣+G83啄钻真实 `.nc` ISO Fanuc/GRBL G-Code 并在 3D 视口实时显示刀路）；\n\
     - 注塑深度：`mold/dfm_audit`（壁厚分布与不均比+缩痕热区+熔接线+困气+最优开模轴与 3D 分型线）、`mold/add_ribs`（添加 55% 壁厚均厚加强筋）；\n\
     - 钣金折弯：`sheet_metal/unfold`（折弯识别+K因子展开+PEM压铆螺柱/螺母+导出真实激光切割 `.dxf`+可选 `assign=true` 设为钣金件）、`sheet_metal/make_bracket`（将顶板/平板转为带 90° 折边和 PEM 孔的真实钣金件并导出 `.dxf`）；\n\
     - 硅胶复模：`vacuum_cast/analyze`（母模/硅胶块/单模寿命/翻模套数/PU树脂成本与 5–500 套多工艺交叉对比，可选 `assign=true`）。\n\
  6. `studio_navigate`：切换舞台（Import/Allocate/Adapt/Ship）、左侧工作台面板（goals/assets/zones/load）、选中部件、进入工艺仿真（FDM/Mold/CNC/SLA/SLS/SheetMetal/VacuumCast）及子模式、工程子页、交付视图、L0–L3 层级。\n\
  7. `studio_view_control`：控制动感掀开、视图模式、着色模式（工艺/进展/原色/成本/受力热图）、相机视角、XYZ 剖切面、仿真播停与层进。\n\
  8. `studio_run_analysis`：驱动真实工程分析并在界面直接展示结果（受力热图支持设置 `scenario` 悬臂/扭矩/压紧/跌落、`force_axis`、`fixed_face`、`loaded_face`、`load_kg`、`target_fos`、`max_deflection_mm` 并自动切到左侧「受力」面板按 `scope` 聚焦；也支持 FDM/SLA 切片、壁厚反算、基准锁、物理试装、注塑分析、AI 寻优）。\n\
  9. `studio_modify_design`：修改可撤销的工程参数（批量、策略、单件改工艺、注塑树脂与水路、撤销/重做、打开报价单）。\n\
  10. `studio_export_deliverable`：一站式交付、解析 B-Rep STEP、工程图、全格式互操作与真实打印机直连：\n\
     - `kind=\"brep_step\"`：纯 Rust 解析实体 AP242 STEP 导出（平面合并 + 圆柱孔拟合 `PLANE` / `CYLINDRICAL_SURFACE` / `CIRCLE` + `MANIFOLD_SOLID_BREP`）；\n\
     - `kind=\"drawing_gdt\"`：生成带三视图 + 45° 剖面线剖视图 A-A + ISO 1101 GD&T 与 Ra 粗糙度的完整 A3 矢量 `.pdf` 与 AutoCAD `.dxf` 工程图；\n\
     - `kind=\"cad_export\"`：导出全格式 CAD（`glb` glTF 2.0 整机 / `obj` / `igs` IGES 5.3 / `step` AP242 / `stl` / `dxf`）；\n\
     - `kind=\"factory_pack\"`：一键打包完整工厂可生产变体包 `.zip`（修复/改型后干净 `.urdf` + 水密 STL/STEP + GD&T PDF/DXF + 钣金 DXF + CNC `.nc` G-Code + FDM `.gcode.3mf` + 整机 `.glb`/`.obj` + BOM 校验清单）；\n\
     - `kind=\"printer_probe\"` / `\"printer_send\"`：真实局域网直连 Klipper/Moonraker、OctoPrint 或 Bambu LAN 探测状态并上传/启动 `.gcode`/`.gcode.3mf` 打印任务。\n\
  11. `studio_kinematics`：原生 URDF 多关节正运动学实时联动、动态全行程自碰撞扫描、姿态耦合多体受力 FEA（`pose_fea`）与参数化特征树编辑重放（`inspect_joints` / `set_pose` / `reset_pose` / `sweep_collisions` / `pose_fea` / `inspect_features` / `suppress_feature` / `tweak_feature` / `delete_feature`），实时驱动 3D 视口联动并高亮碰撞/应力。\n\
  12. `studio_capture_screen`：截取最新窗口画面与控件树 JSON 以亲自复核渲染结果。\n\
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
1. **正常操作/修模/直接建模/全工艺前处理/运动学联动/交付导出/测量/分析仍优先调用 12 个原生 `studio_*` 工具**（`studio_inspect_model`、`studio_repair_geometry`、`studio_measure`、`studio_edit_geometry`、`studio_prep_process`、`studio_export_deliverable`、`studio_kinematics`、`studio_navigate`、`studio_view_control`、`studio_run_analysis`、`studio_modify_design`、`studio_capture_screen`），绝不写临时 Python 脚本去修 STL、切耳朵、打孔、排盘、出工程图或导出文件。\n\
2. **严禁写一次性外挂脚本绕开 Studio 框架**：禁止在 `/tmp` 或工作区建一次性 Python 脚本、临时几何副本、外部 HTML 交互图（如 visualize 技能）去替代 Studio 原生渲染或求解。\n\
3. 只有在用户明确要求修复 Studio Bug 或新增原生能力时，才编辑仓库内的正式工程源码（`studio/`、`engine/`、`shared/`），并在改完后清晰汇报改动文件与验证建议。\n\
4. 回答简洁直接，使用中文，严禁编造数据。";

fn instructions_for_mode(mode: CodexMode) -> &'static str {
    match mode {
        CodexMode::ReadOnly => STUDIO_CONTROL_INSTRUCTIONS,
        CodexMode::WorkspaceWrite => STUDIO_DEV_SOURCE_INSTRUCTIONS,
    }
}

fn portable_agent_instructions(rt: AgentRuntime, mode: CodexMode) -> String {
    let name = rt.display_name();
    let policy = match mode {
        CodexMode::ReadOnly => "\
当前处于【仅控界面】模式：\n\
- **严禁**调用 `read_file`、`run_command`、`rg`、`bash`、`write_file` 等任何本地文件或终端工具（会被直接拦截）！\n\
- 上下文 JSON 的 `parts` 字段已包含当前装配全部精确 `part_id` 与工艺，请直接依据上下文 JSON 与截图作答，不要去磁盘读取 URDF 或翻查仓库源码。\n\
- 严禁创建临时脚本、几何副本或外部 HTML 页面。",
        CodexMode::WorkspaceWrite => "\
当前处于【改源码】模式：\n\
- 正常展示与工程分析请直接用 `studio-action` 驱动 Studio 实时界面；仅在用户明确要求修 Bug 或改功能时才编辑仓库源码。",
    };
    format!(
        "你是嵌入在 Solid Studio（原生 3D 硬件生成式设计桌面应用）右侧面板中的工程助手（运行时：{name}）。\n\
         {policy}\n\
         【如何直接驱动 Solid Studio 界面】\n\
         当用户要求做受力分析、切片、切换视图或改参数时，直接在回复末尾附加一个或多个 `studio-action` 代码块，Studio 会立刻在 3D 视口和左侧面板实时执行：\n\
         ```studio-action\n\
         {{\"tool\": \"studio_run_analysis\", \"arguments\": {{\"kind\": \"fea_stress\", \"part\": \"<精确part_id或模糊名>\", \"scope\": \"branch\", \"load_kg\": 0.5}}}}\n\
         ```\n\
         可用 tool 与关键参数：\n\
         - `studio_repair_geometry` 支持 `scope`(`all_invalid`/`part`/`branch`)、`part` 和 `strategy`(`auto`/`topology_only`/`voxel_remesh`/`precision`)。精密模式按 `max_deviation_mm` 校验双向曲面偏差，默认 0.05 mm。仅 auto 可显式设置 `allow_voxel_fallback=true`。修模必须调用此原生工具，严禁写 Python 脚本！\n\
         - `studio_measure`: 3D 尺寸/壁厚与 3D 标尺测距、拓扑缺陷诊断与整机干涉碰撞检测！参数：`kind`(`part_dimensions`/`point_to_point`/`clear_ruler`/`part_pair`/`interference`/`topology_defects`), 可选 `part`, `part_b`, `point_a_mm`, `point_b_mm`, `tolerance_mm`。\n\
         - `studio_edit_geometry`: 直接建模与布尔特征修改（严禁写 Python 改模型！）：参数 `part` + `ops` 数组（支持 `trim_plane`、`cut_box`、`add_plate`、`add_box`、`add_cylinder`、`drill_hole` 批量孔/沉头孔、`add_rib`、`split_half`、`hollow_shell`、`translate`/`rotate`/`scale`），或 `op: \"boolean_part\"` + `other_part` + `mode`。\n\
         - `studio_prep_process`: 全工艺前处理与 CAM/DXF 导出：`process`(`fdm`/`sla`/`sls`/`cnc`/`mold`/`sheet_metal`/`vacuum_cast`), `action`(`auto_orient`/`set_supports`/`nest_plates`/`auto_prep`/`nest_3d`/`afr`/`gcode`/`dfm_audit`/`add_ribs`/`unfold`/`make_bracket`/`analyze`), 可选 `part`/`parts`/`material`/`thickness_mm`/`export_dxf`/`assign`/`resin`/`batch_qty`/`post_processor`/`export_plate_index`。\n\
         - `studio_run_analysis`: `kind` = `fea_stress` | `wall_sizing` | `datum_lock` | `physical_fit` | `fdm_slice` | `sla_slice` | `mold_demold` | `mold_cooling` | `moldflow` | `optimize`; 可选 `part`, `scope`(`assembly`/`branch`/`part`), `load_kg`（单位 kg）, `scenario`(`cantilever_load`/`torque`/`fastener_clamp`/`drop_enclosure`), `force_axis`(`±x`/`±y`/`±z`), `fixed_face`(`auto`/`bottom`/`left`/`right`/...)。\n\
         - `studio_navigate`: `stage`(`import`/`allocate`/`adapt`/`ship`), `panel`(`goals`/`assets`/`zones`/`load`), `part`, `process`(`fdm`/`mold`/`cnc`/`sla`/`sls`/`sheet_metal`/`vacuum_cast`), `zoom_level`(`0`..`3`)。\n\
         - `studio_view_control`: `peel_percent`(0..100), `color_mode`(`process`/`progress`/`material`/`cost`/`stress`), `camera_view`(`front`/`top`/`home`/...)。\n\
         - `studio_modify_design`: `batch_qty`, `strategy`(`zero_mold`/`hybrid_optimal`/`all_steel`), `part`, `assign_process`(`fdm`/`mold`/`cnc`/`sla`/`sls`/`sheet_metal`/`vacuum_cast`), `open_quote`。\n\
         - `studio_export_deliverable`: 完整交付、解析 B-Rep STEP 与打印机直连：`kind`(`brep_step`/`drawing_gdt`/`cad_export`/`factory_pack`/`printer_probe`/`printer_send`), 可选 `part`/`format`(`glb`/`obj`/`igs`/`step`/`stl`/`dxf`)/`whole_assembly`/`section_axis`(`x`/`y`/`z`)/`surface_ra_um`/`general_tolerance`/`protocol`(`klipper`/`octoprint`/`bambu_lan`)/`host`/`port`/`api_key`/`access_code`/`file_path`/`start_print`。\n\
         - `studio_kinematics`: URDF 多关节实时联动、动态全行程碰撞扫描、姿态耦合受力 FEA 与参数化特征树：`action`(`inspect_joints`/`set_pose`/`reset_pose`/`sweep_collisions`/`pose_fea`/`inspect_features`/`suppress_feature`/`tweak_feature`/`delete_feature`), 可选 `joint`/`value`/`poses`/`steps`/`jump_to_worst`/`payload_kg`/`part`/`feature_id`/`suppressed`/`delta_mm`。\n\
         回答保持简洁、直接的中文，严禁编造上下文中不存在的数值。"
    )
}

/// Extracts optional ` ```studio-action\n{...}\n``` ` directives emitted by AGY/Octos
/// and returns `(cleaned_display_markdown, actions)` so raw JSON blocks stay hidden in chat.
pub fn extract_studio_actions(text: &str) -> (String, Vec<(String, Value)>) {
    let mut actions = Vec::new();
    let mut cleaned = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("```studio-action") {
        cleaned.push_str(&rest[..start]);
        let after_fence = &rest[start + "```studio-action".len()..];
        let body_start = after_fence.find('\n').map(|i| i + 1).unwrap_or(0);
        let after_nl = &after_fence[body_start..];
        let Some(end_rel) = after_nl.find("```") else {
            // Unclosed block: keep as text so we never drop partial content.
            cleaned.push_str(&rest[start..]);
            return (cleaned.trim().to_string(), actions);
        };
        let json_str = after_nl[..end_rel].trim();
        if let Ok(val) = serde_json::from_str::<Value>(json_str) {
            if let Some(tool) = val.get("tool").and_then(Value::as_str) {
                let args = val
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Default::default()));
                actions.push((tool.to_string(), args));
            }
        }
        rest = &after_nl[end_rel + 3..];
    }
    cleaned.push_str(rest);
    (cleaned.trim().to_string(), actions)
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
    Value::Array(vec![
        json!({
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
        }),
        json!({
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
                        "enum": ["fdm", "mold", "cnc", "sla", "sls", "sheet_metal", "vacuum_cast"],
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
        }),
        json!({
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
        }),
        json!({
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
                    "scenario": {
                        "type": "string",
                        "enum": ["cantilever_load", "torque", "fastener_clamp", "drop_enclosure", "internal_pressure", "custom"],
                        "description": "Optional FEA load scenario for fea_stress."
                    },
                    "force_axis": {
                        "type": "string",
                        "enum": ["+x", "-x", "+y", "-y", "+z", "-z"],
                        "description": "Optional FEA force/torque axis direction."
                    },
                    "fixed_face": {
                        "type": "string",
                        "enum": ["auto", "min_x", "max_x", "min_y", "max_y", "min_z", "max_z", "left", "right", "back", "front", "bottom", "top"],
                        "description": "Optional FEA fixed support face selector."
                    },
                    "loaded_face": {
                        "type": "string",
                        "enum": ["auto", "min_x", "max_x", "min_y", "max_y", "min_z", "max_z", "left", "right", "back", "front", "bottom", "top"],
                        "description": "Optional FEA loaded face selector."
                    },
                    "target_fos": {
                        "type": "number",
                        "minimum": 1.0,
                        "maximum": 10.0,
                        "description": "Optional target minimum safety factor."
                    },
                    "max_deflection_mm": {
                        "type": "number",
                        "minimum": 0.05,
                        "maximum": 25.0,
                        "description": "Optional allowable deflection limit in mm."
                    },
                    "fdm_orientation_deg": {
                        "type": "integer",
                        "enum": [0, 90],
                        "description": "Optional FDM build orientation angle (0 = flat, 90 = upright)."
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
        }),
        json!({
            "type": "function",
            "name": "studio_modify_design",
            "description": "Apply undoable engineering/manufacturing changes directly to the live project: batch quantity, global manufacturing strategy, per-part process assignment, mold resin/cooling type, undo/redo, or open the quote sheet. Returns a JSON object directly (structuredContent).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "subsystem_proposal": {"type":"object","description":"Suggest a subsystem for user review only. Use exact part IDs from inspection.","properties":{"path":{"type":"string"},"members":{"type":"array","items":{"type":"string"}}},"required":["path","members"]},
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
                        "enum": ["fdm", "mold", "cnc", "sla", "sls", "sheet_metal", "vacuum_cast"],
                        "description": "New process to assign to the target/selected part (including 'sheet_metal' and 'vacuum_cast')."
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
        }),
        json!({
            "type": "function",
            "name": "studio_repair_geometry",
            "description": "Undoable mesh repair. Precision stitches seams adaptively, reconstructs local defects and checks both directions of surface deviation. Only accepted solids update the project. Original STL files are preserved. Voxel remeshing requires explicit opt-in.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": {
                        "type": "string",
                        "enum": ["all_invalid", "part", "branch"],
                        "description": "Repair target scope: 'all_invalid' (default when part is omitted) repairs every non-watertight manufactured part; 'part' repairs one part; 'branch' repairs a part's manufacturing unit."
                    },
                    "part": {
                        "type": "string",
                        "description": "Target part_id or fuzzy name hint when scope is 'part' or 'branch'."
                    },
                    "strategy": {
                        "type": "string",
                        "enum": ["auto", "topology_only", "voxel_remesh", "precision"],
                        "default": "precision",
                        "description": "Precision and auto select repair plans per assigned process. Explicit topology_only, voxel_remesh or auto with voxel fallback use the legacy repair algorithms."
                    },
                    "max_deviation_mm": {
                        "type": "number",
                        "minimum": 0,
                        "description": "Maximum bidirectional surface deviation in mm. Defaults to 0.05 for precision. Optional for legacy strategies."
                    },
                    "sheet_thickness_mm": {
                        "type": "number",
                        "exclusiveMinimum": 0,
                        "description": "Optional design change. Only with explicit user choice of nominal thickness, reconstruct unclosed surfaces as sheets after precision attempts fail. Half thickness must not exceed the deviation limit. Report separately and review wall thickness and connectivity before manufacturing."
                    },
                    "allow_voxel_fallback": {
                        "type": "boolean",
                        "default": false,
                        "description": "Permit voxel fallback only in auto. Precision and topology_only never use it."
                    }
                },
                "additionalProperties": false
            },
            "outputSchema": { "type": "object" }
        }),
        json!({
            "type": "function",
            "name": "studio_measure",
            "description": "Native 3D CAD measurement, mesh defect diagnostics, part-pair clearance, and assembly-wide triangle-triangle interference/collision check. Returns a structuredContent JSON report directly.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": {
                        "type": "string",
                        "enum": ["part_dimensions", "point_to_point", "clear_ruler", "part_pair", "interference", "topology_defects"],
                        "description": "Measurement operation: 'part_dimensions' (bbox + live 3D X/Y/Z caliper + wall thickness), 'point_to_point' (live glowing 3D ruler line between two mm points or parts), 'clear_ruler' (clear 3D ruler overlay), 'part_pair' (clearance & collision between two parts), 'interference' (whole-assembly X-ray collision sweep), or 'topology_defects' (exact open/non-manifold/flipped/degenerate counts)."
                    },
                    "part": {
                        "type": "string",
                        "description": "Target part_id or fuzzy name hint (defaults to currently selected part)."
                    },
                    "part_b": {
                        "type": "string",
                        "description": "Second part_id or fuzzy name hint when kind is 'part_pair' or 'point_to_point'."
                    },
                    "point_a_mm": {
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 3,
                        "maxItems": 3,
                        "description": "Optional [x, y, z] start point in mm for 'point_to_point'."
                    },
                    "point_b_mm": {
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 3,
                        "maxItems": 3,
                        "description": "Optional [x, y, z] end point in mm for 'point_to_point'."
                    },
                    "tolerance_mm": {
                        "type": "number",
                        "minimum": 0.01,
                        "maximum": 5.0,
                        "description": "Optional collision clearance tolerance in mm (default 0.05 mm)."
                    }
                },
                "required": ["kind"],
                "additionalProperties": false
            },
            "outputSchema": { "type": "object" }
        }),
        json!({
            "type": "function",
            "name": "studio_edit_geometry",
            "description": "Native pure-Rust direct CAD modeling & CSG boolean engine (guaranteed watertight, atomic undoable, non-destructive to original STL/STEP files, live 3D viewport + TCO + slicer + FEA sync). Supports single op or multi-op batch `ops`: `trim_plane` (cut ears/overhangs by side+trim_mm or plane), `cut_box`, `add_plate` (e.g. +2mm top deck plate), `add_box`, `add_cylinder`, `drill_hole` (single or batch `centers_mm` M3/M4 holes with optional counterbore), `add_rib`, `split_half` (with optional dowel alignment pins), `hollow_shell` (uniform wall + drain hole), `translate`/`rotate`/`scale`, or `boolean_part` (union/subtract/intersect with another part). Always measure part bbox first via `studio_measure` when placing exact coordinates. Returns structuredContent JSON diff.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "part": {
                        "type": "string",
                        "description": "Target part_id or fuzzy name hint (defaults to selected part)."
                    },
                    "ops": {
                        "type": "array",
                        "description": "Atomic sequence of CAD feature operations to apply in order (e.g. [{\"op\":\"cut_box\",...}, {\"op\":\"add_plate\",\"face\":\"top\",\"thickness_mm\":2.0}, {\"op\":\"drill_hole\",\"centers_mm\":[[x1,y1,0],[x2,y2,0]],\"diameter_mm\":3.2}]).",
                        "items": {
                            "type": "object",
                            "properties": {
                                "op": {
                                    "type": "string",
                                    "enum": [
                                        "translate", "rotate", "scale", "trim_plane",
                                        "add_box", "add_plate", "cut_box", "add_cylinder",
                                        "drill_hole", "add_rib", "split_half", "hollow_shell"
                                    ]
                                }
                            },
                            "required": ["op"],
                            "additionalProperties": true
                        }
                    },
                    "op": {
                        "type": "string",
                        "enum": [
                            "translate", "rotate", "scale", "trim_plane",
                            "add_box", "add_plate", "cut_box", "add_cylinder",
                            "drill_hole", "add_rib", "split_half", "hollow_shell",
                            "boolean_part"
                        ],
                        "description": "Shorthand for a single CAD op (or `boolean_part` with `other_part` and `mode`)."
                    },
                    "other_part": {
                        "type": "string",
                        "description": "Second part_id or fuzzy name when `op == 'boolean_part'`."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["union", "subtract", "intersect"],
                        "description": "Boolean mode when `op == 'boolean_part'`."
                    }
                },
                "additionalProperties": true
            },
            "outputSchema": { "type": "object" }
        }),
        {
            let mut props = serde_json::Map::new();
            props.insert("process".into(), json!({
                "type": "string",
                "enum": ["fdm", "sla", "sls", "cnc", "mold", "sheet_metal", "vacuum_cast"],
                "description": "Target manufacturing process."
            }));
            props.insert("action".into(), json!({
                "type": "string",
                "enum": [
                    "auto_orient", "set_supports", "nest_plates",
                    "auto_prep", "nest_3d",
                    "afr", "gcode",
                    "dfm_audit", "add_ribs",
                    "unfold", "export_dxf", "make_bracket",
                    "analyze"
                ],
                "description": "Operation to execute."
            }));
            props.insert("part".into(), json!({ "type": "string", "description": "Target part_id or fuzzy name hint." }));
            props.insert("parts".into(), json!({ "type": "array", "items": { "type": "string" } }));
            props.insert("goal".into(), json!({ "type": "string", "enum": ["min_support", "fastest", "max_strength"] }));
            props.insert("apply".into(), json!({ "type": "boolean" }));
            props.insert("support_enabled".into(), json!({ "type": "boolean" }));
            props.insert("tree_support".into(), json!({ "type": "boolean" }));
            props.insert("margin_mm".into(), json!({ "type": "number", "minimum": 1.0, "maximum": 25.0 }));
            props.insert("export_plate_index".into(), json!({ "type": "integer", "minimum": 1 }));
            props.insert("tilt_deg".into(), json!({ "type": "number", "minimum": 0, "maximum": 60 }));
            props.insert("wall_mm".into(), json!({ "type": "number", "minimum": 0.8, "maximum": 8.0 }));
            props.insert("hollow".into(), json!({ "type": "boolean" }));
            props.insert("drain_holes".into(), json!({ "type": "boolean" }));
            props.insert("lattice".into(), json!({ "type": "boolean" }));
            props.insert("apply_geometry".into(), json!({ "type": "boolean" }));
            props.insert("grade".into(), json!({ "type": "string", "enum": ["PA12", "PA12-GF"] }));
            props.insert("material".into(), json!({ "type": "string", "description": "CNC alloy (`AL6061`, `AL7075`, `SUS304`, `POM`, `Brass`) or Sheet Metal grade (`AL5052`, `AL6061`, `SPCC`, `SUS304`)." }));
            props.insert("tool_diameter_mm".into(), json!({ "type": "number", "minimum": 1.0, "maximum": 25.0 }));
            props.insert("finish_tool_dia_mm".into(), json!({ "type": "number", "minimum": 1.0, "maximum": 20.0 }));
            props.insert("post_processor".into(), json!({ "type": "string", "enum": ["fanuc", "grbl"] }));
            props.insert("pull_axis".into(), json!({ "type": "string", "enum": ["x", "y", "z"] }));
            props.insert("min_draft_deg".into(), json!({ "type": "number", "minimum": 0.2, "maximum": 8.0 }));
            props.insert("rib_count".into(), json!({ "type": "integer", "minimum": 1, "maximum": 4 }));
            props.insert("rib_height_mm".into(), json!({ "type": "number", "minimum": 1.5, "maximum": 15.0 }));
            props.insert("thickness_mm".into(), json!({ "type": "number", "minimum": 0.4, "maximum": 8.0 }));
            props.insert("k_factor".into(), json!({ "type": "number", "minimum": 0.2, "maximum": 0.55 }));
            props.insert("flange_height_mm".into(), json!({ "type": "number", "minimum": 0.0, "maximum": 120.0 }));
            props.insert("add_pem_holes".into(), json!({ "type": "boolean" }));
            props.insert("export_dxf".into(), json!({ "type": "boolean" }));
            props.insert("assign".into(), json!({ "type": "boolean", "description": "Commit/assign part to Sheet Metal or Vacuum Casting." }));
            props.insert("resin".into(), json!({ "type": "string", "description": "Vacuum Casting PU resin (`PU-ABS`, `PU-PC`, `PU-PA`, `PU-60A`, `PU-V0`)." }));
            props.insert("batch_qty".into(), json!({ "type": "integer", "minimum": 1, "maximum": 5000 }));
            json!({
                "type": "function",
                "name": "studio_prep_process",
                "description": "Native multi-process CAD/CAM prep engine returning structuredContent JSON:\n- FDM (`process: 'fdm'`): `auto_orient`, `set_supports` (`tree_support: true`), `nest_plates` (`export_plate_index: 1` exports real `.gcode.3mf`).\n- SLA (`process: 'sla'`): `auto_prep` (hollow + drain holes + honeycomb + island & suction-cup audit).\n- SLS (`process: 'sls'`): `nest_3d` (3D powder-bed bin-packing + Ø3mm trapped-powder check).\n- CNC (`process: 'cnc'`): `afr` (3D Automatic Feature Recognition: cylindrical holes & L/D, pockets/slots, sharp internal corners, thin walls, 3-axis undercuts) or `gcode` (real multi-op Face + Z-Level Rough + Contour Finish + G83 Peck Drilling ISO Fanuc/GRBL `.nc` export & live 3D toolpath preview).\n- Mold (`process: 'mold'`): `dfm_audit` (raycast wall-thickness distribution & uniformity, sink-mark hotspots, optimal pull axis & 3D parting line, live weld-lines & air-traps) or `add_ribs` (undoable 55%-wall strengthening ribs).\n- Sheet Metal (`process: 'sheet_metal'`): `unfold` (bend recognition, K-factor BA/BD flat pattern, PEM fastener callouts, AutoCAD laser-cut `.dxf` export via `export_dxf: true`, optional `assign: true`) or `make_bracket` (convert a plate/deck into a 3D bent sheet-metal part with 90° flanges + PEM holes & export `.dxf`).\n- Vacuum Casting (`process: 'vacuum_cast'`): `analyze` (master pattern, silicone block, mold shot life & count, PU resin selection, 5–500 batch crossover table vs 3D printing/CNC/Mold, optional `assign: true`).",
                "inputSchema": {
                    "type": "object",
                    "properties": Value::Object(props),
                    "required": ["process"],
                    "additionalProperties": false
                },
                "outputSchema": { "type": "object" }
            })
        },
        {
            let mut props = serde_json::Map::new();
            props.insert("kind".into(), json!({
                "type": "string",
                "enum": ["drawing_gdt", "cad_export", "brep_step", "factory_pack", "printer_probe", "printer_send", "printer_telemetry", "printer_control"],
                "description": "Deliverable action: `drawing_gdt`, `brep_step`, `cad_export`, `factory_pack`, `printer_probe` / `printer_send`, `printer_telemetry` (`action`: poll/start/stop live temp & progress), `printer_control` (`action`: pause/resume/cancel/emergency_stop)."
            }));
            props.insert("action".into(), json!({ "type": "string", "description": "Action for `printer_telemetry` (poll/start/stop) or `printer_control` (pause/resume/cancel/emergency_stop)." }));
            props.insert("part".into(), json!({ "type": "string", "description": "Target part_id or fuzzy name hint." }));
            props.insert("format".into(), json!({ "type": "string", "enum": ["glb", "obj", "igs", "step", "stl", "dxf"] }));
            props.insert("whole_assembly".into(), json!({ "type": "boolean" }));
            props.insert("section_axis".into(), json!({ "type": "string", "enum": ["x", "y", "z"] }));
            props.insert("section_ratio".into(), json!({ "type": "number", "minimum": 0.1, "maximum": 0.9 }));
            props.insert("surface_ra_um".into(), json!({ "type": "number", "minimum": 0.4, "maximum": 25.0 }));
            props.insert("general_tolerance".into(), json!({ "type": "string" }));
            props.insert("gdt_callouts".into(), json!({ "type": "array", "items": { "type": "object", "additionalProperties": true } }));
            props.insert("pack_name".into(), json!({ "type": "string" }));
            props.insert("protocol".into(), json!({ "type": "string", "enum": ["klipper", "octoprint", "bambu_lan"] }));
            props.insert("host".into(), json!({ "type": "string", "description": "Printer LAN IP or host[:port]." }));
            props.insert("port".into(), json!({ "type": "integer", "minimum": 1, "maximum": 65535 }));
            props.insert("api_key".into(), json!({ "type": "string" }));
            props.insert("access_code".into(), json!({ "type": "string" }));
            props.insert("serial_number".into(), json!({ "type": "string" }));
            props.insert("file_path".into(), json!({ "type": "string", "description": "Optional explicit .gcode or .gcode.3mf path to upload." }));
            props.insert("start_print".into(), json!({ "type": "boolean" }));
            json!({
                "type": "function",
                "name": "studio_export_deliverable",
                "description": "Native Phase 5 delivery, 2D GD&T drawing, full-format CAD interop & real LAN printer client returning structuredContent JSON:\n- `drawing_gdt`: ISO A3 3-view + 45° hatched Section A-A + ISO 1101 GD&T & Ra PDF + DXF.\n- `cad_export`: single-part or assembled glTF 2.0 `.glb`, Wavefront `.obj`, IGES 5.3 `.igs`, AP242 `.step`, binary `.stl`, or `.dxf`.\n- `factory_pack`: complete factory-ready `.zip` bundle with clean repaired/edited URDF + watertight STLs + STEP + GD&T PDF/DXF + Sheet Metal DXF + CNC `.nc` G-Code + FDM `.gcode.3mf` + GLB/OBJ + BOM manifest.\n- `printer_probe` / `printer_send`: live TCP/HTTP/FTPS probe & print upload to Klipper/Moonraker, OctoPrint, or Bambu LAN.",
                "inputSchema": {
                    "type": "object",
                    "properties": Value::Object(props),
                    "required": ["kind"],
                    "additionalProperties": false
                },
                "outputSchema": { "type": "object" }
            })
        },
        {
            let mut props = serde_json::Map::new();
            props.insert("action".into(), json!({
                "type": "string",
                "enum": ["inspect_joints", "set_pose", "reset_pose", "sweep_collisions", "pose_fea", "inspect_features", "suppress_feature", "tweak_feature", "delete_feature", "twin_status", "twin_journal"],
                "description": "Phase 7/8/9 URDF kinematics, pose-coupled FEA, parametric feature tree & Agent Twin action (`inspect_joints`, `set_pose`, `reset_pose`, `sweep_collisions`, `pose_fea`, `inspect_features`, `suppress_feature`, `tweak_feature`, `delete_feature`, `twin_status`, `twin_journal`)."
            }));
            props.insert("joint".into(), json!({ "type": "string", "description": "Optional single joint name to sweep or pose." }));
            props.insert("value".into(), json!({ "type": "number", "description": "Single joint angle in deg (revolute) or mm (prismatic)." }));
            props.insert("poses".into(), json!({ "type": "object", "description": "Map of { joint_name: deg_or_mm } for simultaneous multi-joint FK articulation." }));
            props.insert("steps".into(), json!({ "type": "integer", "minimum": 5, "maximum": 36 }));
            props.insert("jump_to_worst".into(), json!({ "type": "boolean" }));
            props.insert("payload_kg".into(), json!({ "type": "number", "minimum": 0.0, "maximum": 20.0, "description": "End-effector payload in kg for `pose_fea`." }));
            props.insert("part".into(), json!({ "type": "string", "description": "Target part_id for feature tree inspection/editing." }));
            props.insert("feature_id".into(), json!({ "type": "integer", "minimum": 1 }));
            props.insert("suppressed".into(), json!({ "type": "boolean" }));
            props.insert("delta_mm".into(), json!({ "type": "number", "minimum": -50.0, "maximum": 50.0, "description": "Parametric dimension delta in mm for `tweak_feature`." }));
            json!({
                "type": "function",
                "name": "studio_kinematics",
                "description": "Native Phase 7 URDF Multi-Joint Forward Kinematics, Dynamic Swept Collision Audit & Parametric Feature Tree tool returning structuredContent JSON and live-articulating the 3D Metal viewport.",
                "inputSchema": {
                    "type": "object",
                    "properties": Value::Object(props),
                    "required": ["action"],
                    "additionalProperties": false
                },
                "outputSchema": { "type": "object" }
            })
        },
        json!({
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
        }),
    ])
}

fn friendly_tool_label(tool: &str) -> String {
    match tool {
        "studio_inspect_model" => "读取模型数据".into(),
        "studio_repair_geometry" => "原生修复水密实体".into(),
        "studio_measure" => "3D 测量与干涉检查".into(),
        "studio_edit_geometry" => "直接建模与布尔修改".into(),
        "studio_prep_process" => "全工艺前处理与 CAM/DXF 导出".into(),
        "studio_export_deliverable" => "导出工程图 / B-Rep STEP / 工厂包 / 直连打印机".into(),
        "studio_kinematics" => "URDF 运动学联动与动态碰撞扫描".into(),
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
        model: String,
        effort: String,
        octos_profile: String,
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
    pub runtime: AgentRuntime,
    pub model: String,
    pub effort: String,
    pub octos_profile: String,
    pub mode: CodexMode,
    pub connected: bool,
    pub thread_id: Option<String>,
    pub active_turn_id: Option<String>,
    pub thinking: bool,
    pub activity: String,
    pub last_error: String,
    pub pending_approvals: VecDeque<PendingApproval>,
    pub turn_epoch: u64,
    pub screen_sync: bool,
}

impl Default for CodexBridge {
    fn default() -> Self {
        let profile = AgentProfile::load_saved();
        Self::from_profile(&profile)
    }
}

impl CodexBridge {
    pub fn from_profile(profile: &AgentProfile) -> Self {
        let mut b = Self::new_with_runtime(profile.runtime, profile.runtime.resolve_binary());
        b.model = profile.model.clone();
        b.effort = profile.effort.clone();
        b.octos_profile = if profile.octos_profile.trim().is_empty() {
            "local".into()
        } else {
            profile.octos_profile.clone()
        };
        b.mode = profile.mode();
        b
    }

    pub fn new(bin: Option<PathBuf>) -> Self {
        Self::new_with_runtime(AgentRuntime::Codex, bin)
    }

    pub fn new_with_runtime(runtime: AgentRuntime, bin: Option<PathBuf>) -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        Self {
            bin,
            cmd_tx: None,
            event_rx,
            event_tx,
            worker: None,
            runtime,
            model: String::new(),
            effort: "medium".into(),
            octos_profile: "local".into(),
            mode: CodexMode::ReadOnly,
            connected: false,
            thread_id: None,
            active_turn_id: None,
            thinking: false,
            activity: String::new(),
            last_error: String::new(),
            pending_approvals: VecDeque::new(),
            turn_epoch: 1,
            screen_sync: true,
        }
    }

    pub fn current_approval(&self) -> Option<&PendingApproval> {
        self.pending_approvals.front()
    }

    pub fn has_pending_approval(&self) -> bool {
        !self.pending_approvals.is_empty()
    }

    fn decline_all_pending_approvals(&mut self) {
        if let Some(tx) = &self.cmd_tx {
            while let Some(pending) = self.pending_approvals.pop_front() {
                let _ = tx.send(WorkerCmd::RespondApproval {
                    rpc_id: pending.rpc_id,
                    decision: "decline",
                });
            }
        } else {
            self.pending_approvals.clear();
        }
    }

    pub fn active_runtime_name(&self) -> &'static str {
        self.runtime.short_name()
    }

    pub fn active_model_label(&self) -> String {
        if self.model.trim().is_empty() {
            "默认模型".into()
        } else {
            let short: String = self.model.trim().chars().take(18).collect();
            if self.model.trim().chars().count() > 18 {
                format!("{short}…")
            } else {
                short
            }
        }
    }

    pub fn apply_profile(&mut self, profile: &AgentProfile) {
        let runtime_changed = self.runtime != profile.runtime;
        let model_changed = self.model != profile.model;
        let mode_changed = self.mode != profile.mode();
        let next_octos_profile = if profile.octos_profile.trim().is_empty() {
            "local".to_string()
        } else {
            profile.octos_profile.trim().to_string()
        };
        let octos_prof_changed = self.octos_profile != next_octos_profile;
        self.runtime = profile.runtime;
        self.model = profile.model.clone();
        self.effort = profile.effort.clone();
        self.octos_profile = next_octos_profile;
        self.mode = profile.mode();
        self.bin = profile.runtime.resolve_binary();
        self.last_error.clear();
        if runtime_changed || self.bin.is_none() {
            self.shutdown();
        } else if model_changed || mode_changed || octos_prof_changed {
            self.reset_thread();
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
                return Err(format!(
                    "未检测到本机 `{}` 命令，请先安装或点击右上角 ⚙ 切换可用 Agent。",
                    self.runtime.default_binary()
                ));
            };
            let runtime = self.runtime;
            let (cmd_tx, cmd_rx) = mpsc::channel();
            let ev_tx = self.event_tx.clone();
            let handle = std::thread::Builder::new()
                .name(format!("solid-agent-{}", runtime.default_binary()))
                .spawn(move || match runtime {
                    AgentRuntime::Codex => run_codex_worker(bin, cmd_rx, ev_tx),
                    AgentRuntime::Antigravity => run_agy_worker(bin, cmd_rx, ev_tx),
                    AgentRuntime::Octos => run_octos_worker(bin, cmd_rx, ev_tx),
                })
                .map_err(|e| format!("无法创建 {} 后台线程：{e}", runtime.short_name()))?;
            self.worker = Some(handle);
            self.cmd_tx = Some(cmd_tx);
        }
        self.cmd_tx
            .as_ref()
            .ok_or_else(|| format!("{} 通信通道不可用", self.runtime.short_name()))
    }

    pub fn send_turn(&mut self, req: CodexTurnRequest, cwd: PathBuf) -> u64 {
        self.turn_epoch = self.turn_epoch.wrapping_add(1).max(1);
        let epoch = self.turn_epoch;
        let rt_name = self.runtime.short_name();
        self.thinking = true;
        self.activity = format!("连接 {rt_name}…");
        self.last_error.clear();
        self.decline_all_pending_approvals();
        self.active_turn_id = None;
        let mode = self.mode;
        let model = self.model.clone();
        let effort = self.effort.clone();
        let octos_profile = self.octos_profile.clone();
        match self.ensure_worker() {
            Ok(tx) => {
                if tx
                    .send(WorkerCmd::SendTurn {
                        turn_epoch: epoch,
                        req,
                        mode,
                        model,
                        effort,
                        octos_profile,
                        cwd,
                    })
                    .is_err()
                {
                    self.thinking = false;
                    self.activity.clear();
                    self.last_error = format!("{rt_name} 会话已断开，请重试。");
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
        let Some(pending) = self.pending_approvals.pop_front() else {
            return;
        };
        let decision = if accept { "accept" } else { "decline" };
        self.activity = if !self.pending_approvals.is_empty() {
            format!("还有 {} 项权限待确认…", self.pending_approvals.len())
        } else if accept {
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

    pub fn respond_all_approvals(&mut self, accept: bool) {
        if self.pending_approvals.is_empty() {
            return;
        }
        let decision = if accept { "accept" } else { "decline" };
        let count = self.pending_approvals.len();
        if let Some(tx) = &self.cmd_tx {
            while let Some(pending) = self.pending_approvals.pop_front() {
                let _ = tx.send(WorkerCmd::RespondApproval {
                    rpc_id: pending.rpc_id,
                    decision,
                });
            }
        } else {
            self.pending_approvals.clear();
        }
        self.activity = if accept {
            format!("已批量允许 {count} 项操作，继续执行…")
        } else {
            format!("已拒绝 {count} 项操作，继续…")
        };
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
        self.decline_all_pending_approvals();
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
        self.decline_all_pending_approvals();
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
                        if let Some(tx) = &self.cmd_tx {
                            let _ = tx.send(WorkerCmd::RespondApproval {
                                rpc_id: approval.rpc_id.clone(),
                                decision: "decline",
                            });
                        }
                        continue;
                    }
                    self.pending_approvals.push_back(approval.clone());
                    self.activity = if self.pending_approvals.len() > 1 {
                        format!("等待确认 {} 项工具权限…", self.pending_approvals.len())
                    } else {
                        "等待你确认工具权限…".into()
                    };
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
                    self.pending_approvals.clear();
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
        let rt = self.runtime.short_name();
        if !self.available() {
            return format!("未装 {rt}");
        }
        if self.has_pending_approval() {
            return "待确认权限".into();
        }
        if self.thinking {
            if self.activity.is_empty() {
                return "思考中…".into();
            }
            return self.activity.clone();
        }
        if self.thread_id.is_some() {
            return format!("{rt} · {}", self.mode.badge_label());
        }
        format!("{rt} 就绪 · {}", self.mode.badge_label())
    }

    pub fn shutdown(&mut self) {
        self.turn_epoch = self.turn_epoch.wrapping_add(1).max(1);
        self.thinking = false;
        self.pending_approvals.clear();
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
    thread_model: String,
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
        apply_runtime_env(&mut cmd, AgentRuntime::Codex);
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
            thread_model: String::new(),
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

    fn ensure_thread(&mut self, mode: CodexMode, model: &str, cwd: &Path) -> Result<String, String> {
        if let Some(tid) = &self.thread_id {
            if self.thread_mode == Some(mode)
                && self.thread_model == model
                && self.thread_cwd.as_deref() == Some(cwd)
            {
                return Ok(tid.clone());
            }
        }
        let id = self.next_rpc_id();
        let mut params = json!({
            "cwd": cwd.display().to_string(),
            "sandbox": mode.sandbox_str(),
            "approvalPolicy": mode.approval_policy_str(),
            "developerInstructions": instructions_for_mode(mode),
            "config": thread_config_for_mode(mode),
            "dynamicTools": studio_dynamic_tools_schema(),
        });
        if !model.trim().is_empty() {
            params["model"] = json!(model.trim());
        }
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "thread/start",
            "params": params,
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
        self.thread_model = model.to_string();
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
            let single_line: String = cmd
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(40)
                .collect();
            Some(PendingApproval {
                rpc_id,
                method: method.into(),
                summary: format!("命令审批: {single_line}"),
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
                model,
                effort,
                cwd,
                ..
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
                let tid = match srv.ensure_thread(mode, &model, &cwd) {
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
                let mut turn_params = json!({
                    "threadId": tid,
                    "input": input,
                });
                if !effort.trim().is_empty() {
                    turn_params["effort"] = json!(effort.trim());
                }
                if let Err(err) = srv.send_json(&json!({
                    "jsonrpc": "2.0",
                    "id": rpc_id,
                    "method": "turn/start",
                    "params": turn_params,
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

fn kill_child_group(child: &mut Child) {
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

// =============================================================================
// Persistent AGY / Antigravity ACP v1 Transport (`agy acp --stdio`)
// =============================================================================

struct LiveAgyServer {
    child: Child,
    stdin: std::process::ChildStdin,
    stdout_rx: Receiver<Option<String>>,
    next_id: u64,
    mode: CodexMode,
    session_id: Option<String>,
    session_cwd: Option<PathBuf>,
    applied_model: String,
    applied_effort: String,
    first_turn: bool,
    pending_permissions: HashMap<String, (Option<String>, Option<String>)>,
}

impl LiveAgyServer {
    fn spawn(bin: &Path, mode: CodexMode, cwd: &Path) -> Result<Self, String> {
        let mut cmd = Command::new(bin);
        cmd.arg("acp").arg("--stdio");
        if mode == CodexMode::ReadOnly {
            cmd.arg("--sandbox");
        }
        cmd.arg("--disable-telemetry")
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        apply_runtime_env(&mut cmd, AgentRuntime::Antigravity);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("无法启动 agy acp（{e}）"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "agy acp stdin 不可用".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "agy acp stdout 不可用".to_string())?;
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("solid-agy-stdout".into())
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
                            let t = line.trim().to_string();
                            if !t.is_empty() && tx.send(Some(t)).is_err() {
                                break;
                            }
                        }
                    }
                }
            });
        let mut srv = Self {
            child,
            stdin,
            stdout_rx: rx,
            next_id: 2_000,
            mode,
            session_id: None,
            session_cwd: None,
            applied_model: String::new(),
            applied_effort: String::new(),
            first_turn: true,
            pending_permissions: HashMap::new(),
        };
        srv.initialize()?;
        Ok(srv)
    }

    fn next_rpc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn send_json(&mut self, value: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(value).map_err(|e| e.to_string())?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("写入 AGY 通道失败：{e}"))
    }

    fn wait_for_id(&mut self, expected_id: u64, timeout: Duration) -> Result<Value, String> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            if rem.is_zero() {
                return Err("等待 AGY ACP 响应超时".into());
            }
            match self.stdout_rx.recv_timeout(rem.min(Duration::from_millis(160))) {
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
                Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("AGY 进程意外退出".into());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
            }
        }
    }

    fn initialize(&mut self) -> Result<(), String> {
        let id = self.next_rpc_id();
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientInfo": { "name": "solid-studio", "version": "3.0.0" }
            }
        }))?;
        let resp = self.wait_for_id(id, Duration::from_secs(20))?;
        if let Some(err) = resp.get("error") {
            return Err(format!("AGY ACP 握手失败：{err}"));
        }
        Ok(())
    }

    fn ensure_session(&mut self, cwd: &Path, model: &str, effort: &str) -> Result<String, String> {
        if self.session_id.is_none() || self.session_cwd.as_deref() != Some(cwd) {
            let id = self.next_rpc_id();
            self.send_json(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "session/new",
                "params": {
                    "cwd": cwd.display().to_string(),
                    "mcpServers": []
                }
            }))?;
            let resp = self.wait_for_id(id, Duration::from_secs(25))?;
            if let Some(err) = resp.get("error") {
                return Err(format!("创建 AGY 会话失败（请确认已执行 agy login）：{err}"));
            }
            let sid = resp["result"]["sessionId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "AGY 未返回有效 sessionId".to_string())?
                .to_string();
            self.session_id = Some(sid);
            self.session_cwd = Some(cwd.to_path_buf());
            self.applied_model.clear();
            self.applied_effort.clear();
            self.first_turn = true;
        }
        let sid = self.session_id.clone().unwrap();
        if !model.trim().is_empty() && self.applied_model != model.trim() {
            let id = self.next_rpc_id();
            let _ = self.send_json(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "session/set_config_option",
                "params": {
                    "sessionId": sid,
                    "configId": "model",
                    "value": model.trim(),
                }
            }));
            let _ = self.wait_for_id(id, Duration::from_secs(8));
            self.applied_model = model.trim().to_string();
        }
        if !effort.trim().is_empty() && self.applied_effort != effort.trim() {
            let id = self.next_rpc_id();
            let _ = self.send_json(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "session/set_config_option",
                "params": {
                    "sessionId": sid,
                    "configId": "thought_level",
                    "value": effort.trim(),
                }
            }));
            let _ = self.wait_for_id(id, Duration::from_secs(8));
            self.applied_effort = effort.trim().to_string();
        }
        Ok(sid)
    }

    fn send_cancel(&mut self) {
        if let Some(sid) = self.session_id.clone() {
            let _ = self.send_json(&json!({
                "jsonrpc": "2.0",
                "method": "session/cancel",
                "params": { "sessionId": sid }
            }));
        }
    }

    fn reply_permission(&mut self, rpc_id: Value, accept: bool) {
        let key = rpc_id.to_string();
        let outcome = if let Some((allow_opt, reject_opt)) = self.pending_permissions.remove(&key) {
            let chosen = if accept { allow_opt } else { reject_opt };
            if let Some(opt_id) = chosen {
                json!({ "outcome": "selected", "optionId": opt_id })
            } else {
                json!({ "outcome": "cancelled" })
            }
        } else {
            json!({ "outcome": "cancelled" })
        };
        let _ = self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "result": { "outcome": outcome }
        }));
    }
}

impl Drop for LiveAgyServer {
    fn drop(&mut self) {
        kill_child_group(&mut self.child);
    }
}

fn format_agy_prompt(req: &CodexTurnRequest, mode: CodexMode, include_system: bool) -> Value {
    let mut blocks = Vec::new();
    for path in &req.images {
        if let Ok(bytes) = std::fs::read(path) {
            if !bytes.is_empty() {
                blocks.push(json!({
                    "type": "image",
                    "data": encode_base64(&bytes),
                    "mimeType": "image/png",
                }));
            }
        }
    }
    let mut text = String::new();
    if include_system {
        text.push_str(&portable_agent_instructions(AgentRuntime::Antigravity, mode));
        text.push_str("\n\n");
    }
    if let Some(ctx) = &req.screen_context_json {
        text.push_str("[Solid Studio 实时屏幕与控件上下文 JSON]\n```json\n");
        text.push_str(ctx);
        text.push_str("\n```\n\n");
    }
    text.push_str("[用户消息]\n");
    text.push_str(req.prompt.trim());
    blocks.push(json!({
        "type": "text",
        "text": text,
    }));
    Value::Array(blocks)
}

fn parse_agy_permission_request(
    msg: &Value,
) -> Option<(PendingApproval, Option<String>, Option<String>)> {
    let rpc_id = msg.get("id")?.clone();
    if rpc_id.is_null() {
        return None;
    }
    if msg.get("method").and_then(Value::as_str) != Some("session/request_permission") {
        return None;
    }
    let params = msg.get("params")?;
    let title = params["toolCall"]["title"]
        .as_str()
        .or_else(|| params["title"].as_str())
        .unwrap_or("AGY 请求执行工具");
    let kind = params["toolCall"]["kind"].as_str().unwrap_or("tool");
    let mut allow_opt = None;
    let mut reject_opt = None;
    if let Some(opts) = params.get("options").and_then(Value::as_array) {
        for o in opts {
            let oid = o.get("optionId").and_then(Value::as_str).map(str::to_string);
            let k = o.get("kind").and_then(Value::as_str).unwrap_or("");
            if k == "allow_once" || (allow_opt.is_none() && k.starts_with("allow")) {
                allow_opt = oid;
            } else if k == "reject_once" || (reject_opt.is_none() && k.starts_with("reject")) {
                reject_opt = oid;
            }
        }
    }
    let one_line: String = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(36)
        .collect();
    let approval = PendingApproval {
        rpc_id,
        method: "session/request_permission".into(),
        summary: format!("AGY 权限确认: {one_line}"),
        detail: format!("{title}\n({kind})"),
    };
    Some((approval, allow_opt, reject_opt))
}

fn run_agy_worker(bin: PathBuf, cmd_rx: Receiver<WorkerCmd>, ev_tx: Sender<CodexEvent>) {
    let mut server: Option<LiveAgyServer> = None;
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
                    srv.send_cancel();
                    srv.session_id = None;
                    srv.first_turn = true;
                }
            }
            WorkerCmd::Interrupt => {
                if let Some(srv) = server.as_mut() {
                    srv.send_cancel();
                }
            }
            WorkerCmd::RespondApproval { rpc_id, decision } => {
                if let Some(srv) = server.as_mut() {
                    srv.reply_permission(rpc_id, decision == "accept");
                }
            }
            WorkerCmd::RespondToolCall { .. } => {}
            WorkerCmd::SendTurn {
                turn_epoch,
                req,
                mode,
                model,
                effort,
                cwd,
                ..
            } => {
                if server.as_ref().is_some_and(|s| s.mode != mode) {
                    server = None;
                }
                if server.is_none() {
                    match LiveAgyServer::spawn(&bin, mode, &cwd) {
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
                let sid = match srv.ensure_session(&cwd, &model, &effort) {
                    Ok(s) => {
                        emit(
                            &ev_tx,
                            CodexEvent::Status {
                                connected: true,
                                thread_id: Some(s.clone()),
                                note: String::new(),
                            },
                        );
                        s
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
                let prompt = format_agy_prompt(&req, mode, srv.first_turn);
                if let Err(err) = srv.send_json(&json!({
                    "jsonrpc": "2.0",
                    "id": rpc_id,
                    "method": "session/prompt",
                    "params": {
                        "sessionId": sid,
                        "prompt": prompt,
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
                emit(
                    &ev_tx,
                    CodexEvent::TurnStarted {
                        turn_epoch,
                        turn_id: format!("agy-{rpc_id}"),
                    },
                );

                let mut accumulated = String::new();
                let mut turn_error: Option<String> = None;
                let mut server_broken = false;
                let mut superseded = false;

                loop {
                    let mut exit_turn = false;
                    let mut shutdown = false;
                    while let Ok(ctl) = cmd_rx.try_recv() {
                        match ctl {
                            WorkerCmd::RespondApproval { rpc_id, decision } => {
                                srv.reply_permission(rpc_id, decision == "accept");
                            }
                            WorkerCmd::RespondToolCall { .. } => {}
                            WorkerCmd::Interrupt => srv.send_cancel(),
                            WorkerCmd::ResetThread => {
                                srv.send_cancel();
                                srv.session_id = None;
                                srv.first_turn = true;
                                exit_turn = true;
                            }
                            WorkerCmd::Shutdown => {
                                srv.send_cancel();
                                exit_turn = true;
                                shutdown = true;
                            }
                            next @ WorkerCmd::SendTurn { .. } => {
                                srv.send_cancel();
                                pending_cmd = Some(next);
                                superseded = true;
                                exit_turn = true;
                            }
                        }
                    }
                    if shutdown {
                        drop(server.take());
                        return;
                    }
                    if exit_turn {
                        break;
                    }

                    match srv.stdout_rx.recv_timeout(Duration::from_millis(60)) {
                        Ok(Some(line)) => {
                            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                                continue;
                            };
                            if msg.get("method").is_none()
                                && msg.get("id").and_then(Value::as_u64) == Some(rpc_id)
                            {
                                if let Some(err) = msg.get("error") {
                                    turn_error = Some(format!("AGY 请求失败：{err}"));
                                }
                                break;
                            }
                            if let Some((approval, allow_o, reject_o)) =
                                parse_agy_permission_request(&msg)
                            {
                                srv.pending_permissions
                                    .insert(approval.rpc_id.to_string(), (allow_o, reject_o));
                                if mode == CodexMode::ReadOnly {
                                    // In UI-control-only mode, immediately reject external shell/file
                                    // tool requests so AGY never blocks on permission popups and instead
                                    // answers directly using Studio's screen context & `studio-action`.
                                    srv.reply_permission(approval.rpc_id, false);
                                    emit(
                                        &ev_tx,
                                        CodexEvent::Activity {
                                            turn_epoch,
                                            label: "仅控界面：已跳过外部工具，生成界面指令…".into(),
                                        },
                                    );
                                } else {
                                    emit(
                                        &ev_tx,
                                        CodexEvent::ApprovalRequested {
                                            turn_epoch,
                                            approval,
                                        },
                                    );
                                }
                                continue;
                            }
                            if msg.get("method").and_then(Value::as_str) == Some("session/update") {
                                let update = &msg["params"]["update"];
                                match update.get("sessionUpdate").and_then(Value::as_str) {
                                    Some("agent_message_chunk") => {
                                        if let Some(txt) = update["content"]["text"].as_str() {
                                            if !txt.is_empty() {
                                                accumulated.push_str(txt);
                                                emit(
                                                    &ev_tx,
                                                    CodexEvent::Delta {
                                                        turn_epoch,
                                                        text: txt.to_string(),
                                                    },
                                                );
                                            }
                                        }
                                    }
                                    Some("agent_thought_chunk") => {
                                        emit(
                                            &ev_tx,
                                            CodexEvent::Activity {
                                                turn_epoch,
                                                label: "推理分析中…".into(),
                                            },
                                        );
                                    }
                                    Some("tool_call") | Some("tool_call_update") => {
                                        let title = update["title"]
                                            .as_str()
                                            .or_else(|| update["kind"].as_str())
                                            .unwrap_or("执行工具");
                                        let short: String = title.chars().take(28).collect();
                                        emit(
                                            &ev_tx,
                                            CodexEvent::Activity {
                                                turn_epoch,
                                                label: format!("执行: {short}"),
                                            },
                                        );
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            server_broken = true;
                            turn_error = Some("AGY ACP 服务进程意外退出".into());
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
                            note: "AGY 服务已断开".into(),
                        },
                    );
                } else if turn_error.is_none() && !superseded {
                    if let Some(srv) = server.as_mut() {
                        srv.first_turn = false;
                    }
                }

                if !superseded {
                    let final_text = (!accumulated.trim().is_empty()).then_some(accumulated);
                    emit(
                        &ev_tx,
                        CodexEvent::TurnCompleted {
                            turn_epoch,
                            final_text,
                            error: turn_error,
                        },
                    );
                }
            }
        }
    }
}

// =============================================================================
// Persistent Octos OUP 3.0 Transport (`octos serve --stdio --solo`)
// =============================================================================

struct LiveOctosServer {
    child: Child,
    stdin: std::process::ChildStdin,
    stdout_rx: Receiver<Option<String>>,
    next_id: u64,
    session_seq: u64,
    session_id: Option<String>,
    session_profile: String,
    session_cwd: Option<PathBuf>,
    active_turn_id: Option<String>,
    first_turn: bool,
}

impl LiveOctosServer {
    fn spawn(bin: &Path, cwd: &Path) -> Result<Self, String> {
        let cwd_str = cwd.display().to_string();
        let mut cmd = Command::new(bin);
        cmd.args(["serve", "--stdio", "--solo", "-w", &cwd_str])
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        apply_runtime_env(&mut cmd, AgentRuntime::Octos);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("无法启动 octos serve（{e}）"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "octos serve stdin 不可用".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "octos serve stdout 不可用".to_string())?;
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("solid-octos-stdout".into())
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
                            let t = line.trim().to_string();
                            if !t.is_empty() && tx.send(Some(t)).is_err() {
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
            next_id: 3_000,
            session_seq: 1,
            session_id: None,
            session_profile: String::new(),
            session_cwd: None,
            active_turn_id: None,
            first_turn: true,
        })
    }

    fn next_rpc_id(&mut self) -> Value {
        let id = self.next_id;
        self.next_id += 1;
        json!(format!("r-{id}"))
    }

    fn send_json(&mut self, value: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(value).map_err(|e| e.to_string())?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("写入 Octos 通道失败：{e}"))
    }

    fn wait_for_id(&mut self, expected_id: &Value, timeout: Duration) -> Result<Value, String> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            if rem.is_zero() {
                return Err("等待 Octos OUP 响应超时".into());
            }
            match self.stdout_rx.recv_timeout(rem.min(Duration::from_millis(160))) {
                Ok(Some(line)) => {
                    let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if msg.get("method").is_none() && msg.get("id") == Some(expected_id) {
                        return Ok(msg);
                    }
                }
                Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("Octos 进程意外退出".into());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
            }
        }
    }

    fn ensure_session(&mut self, cwd: &Path, profile_id: &str) -> Result<String, String> {
        let pid = if profile_id.trim().is_empty() {
            "local"
        } else {
            profile_id.trim()
        };
        if let Some(sid) = &self.session_id {
            if self.session_cwd.as_deref() == Some(cwd) && self.session_profile == pid {
                return Ok(sid.clone());
            }
        }
        let sid = format!("solid-studio-{}-{}", std::process::id(), self.session_seq);
        self.session_seq += 1;
        let id = self.next_rpc_id();
        self.send_json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/open",
            "params": {
                "session_id": sid,
                "profile_id": pid,
                "cwd": cwd.display().to_string(),
            }
        }))?;
        let resp = self.wait_for_id(&id, Duration::from_secs(20))?;
        if let Some(err) = resp.get("error") {
            return Err(format!("创建 Octos 会话失败（profile={pid}）：{err}"));
        }
        self.session_id = Some(sid.clone());
        self.session_profile = pid.to_string();
        self.session_cwd = Some(cwd.to_path_buf());
        self.first_turn = true;
        Ok(sid)
    }

    fn send_interrupt(&mut self) {
        if let (Some(sid), Some(tid)) = (self.session_id.clone(), self.active_turn_id.clone()) {
            let id = self.next_rpc_id();
            let _ = self.send_json(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "turn/interrupt",
                "params": {
                    "session_id": sid,
                    "turn_id": tid,
                }
            }));
        }
    }
}

impl Drop for LiveOctosServer {
    fn drop(&mut self) {
        kill_child_group(&mut self.child);
    }
}

fn format_octos_input(req: &CodexTurnRequest, mode: CodexMode, include_system: bool) -> String {
    let mut text = String::new();
    if include_system {
        text.push_str(&portable_agent_instructions(AgentRuntime::Octos, mode));
        text.push_str("\n\n");
    }
    if let Some(ctx) = &req.screen_context_json {
        text.push_str("[Solid Studio 实时屏幕与控件上下文 JSON]\n```json\n");
        text.push_str(ctx);
        text.push_str("\n```\n\n");
    }
    if !req.images.is_empty() {
        let paths: Vec<String> = req
            .images
            .iter()
            .filter(|p| p.is_file())
            .map(|p| p.display().to_string())
            .collect();
        if !paths.is_empty() {
            text.push_str(&format!("[当前窗口截图文件] {}\n\n", paths.join(", ")));
        }
    }
    text.push_str("[用户消息]\n");
    text.push_str(req.prompt.trim());
    text
}

fn run_octos_worker(bin: PathBuf, cmd_rx: Receiver<WorkerCmd>, ev_tx: Sender<CodexEvent>) {
    let mut server: Option<LiveOctosServer> = None;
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
                    srv.session_id = None;
                    srv.active_turn_id = None;
                    srv.first_turn = true;
                }
            }
            WorkerCmd::Interrupt => {
                if let Some(srv) = server.as_mut() {
                    srv.send_interrupt();
                }
            }
            WorkerCmd::RespondApproval { .. } | WorkerCmd::RespondToolCall { .. } => {}
            WorkerCmd::SendTurn {
                turn_epoch,
                req,
                mode,
                model,
                effort,
                octos_profile,
                cwd,
            } => {
                if server.is_none() {
                    match LiveOctosServer::spawn(&bin, &cwd) {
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
                let sid = match srv.ensure_session(&cwd, &octos_profile) {
                    Ok(s) => {
                        emit(
                            &ev_tx,
                            CodexEvent::Status {
                                connected: true,
                                thread_id: Some(s.clone()),
                                note: String::new(),
                            },
                        );
                        s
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
                let turn_id = format!("turn-{turn_epoch}-{}", srv.next_id);
                let input_text = format_octos_input(&req, mode, srv.first_turn);
                let mut params = json!({
                    "session_id": sid,
                    "turn_id": turn_id,
                    "input": input_text,
                });
                if !model.trim().is_empty() {
                    params["model"] = json!(model.trim());
                }
                if !effort.trim().is_empty() {
                    params["effort"] = json!(effort.trim());
                }
                srv.active_turn_id = Some(turn_id.clone());
                if let Err(err) = srv.send_json(&json!({
                    "jsonrpc": "2.0",
                    "id": rpc_id,
                    "method": "turn/start",
                    "params": params,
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

                let mut accumulated = String::new();
                let mut fallback_text: Option<String> = None;
                let mut turn_error: Option<String> = None;
                let mut server_broken = false;
                let mut superseded = false;

                loop {
                    let mut exit_turn = false;
                    let mut shutdown = false;
                    while let Ok(ctl) = cmd_rx.try_recv() {
                        match ctl {
                            WorkerCmd::Interrupt => srv.send_interrupt(),
                            WorkerCmd::ResetThread => {
                                srv.send_interrupt();
                                srv.session_id = None;
                                srv.active_turn_id = None;
                                srv.first_turn = true;
                                exit_turn = true;
                            }
                            WorkerCmd::Shutdown => {
                                srv.send_interrupt();
                                exit_turn = true;
                                shutdown = true;
                            }
                            next @ WorkerCmd::SendTurn { .. } => {
                                srv.send_interrupt();
                                pending_cmd = Some(next);
                                superseded = true;
                                exit_turn = true;
                            }
                            WorkerCmd::RespondApproval { .. }
                            | WorkerCmd::RespondToolCall { .. } => {}
                        }
                    }
                    if shutdown {
                        drop(server.take());
                        return;
                    }
                    if exit_turn {
                        break;
                    }

                    match srv.stdout_rx.recv_timeout(Duration::from_millis(60)) {
                        Ok(Some(line)) => {
                            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                                continue;
                            };
                            if msg.get("method").is_none() && msg.get("id") == Some(&rpc_id) {
                                if let Some(err) = msg.get("error") {
                                    turn_error = Some(format!("Octos 拒绝请求：{err}"));
                                    break;
                                }
                                emit(
                                    &ev_tx,
                                    CodexEvent::TurnStarted {
                                        turn_epoch,
                                        turn_id: turn_id.clone(),
                                    },
                                );
                                continue;
                            }
                            let Some(method) = msg.get("method").and_then(Value::as_str) else {
                                continue;
                            };
                            let params = msg.get("params").unwrap_or(&Value::Null);
                            let payload = params.get("payload").unwrap_or(params);
                            match method {
                                "turn/started" => {
                                    emit(
                                        &ev_tx,
                                        CodexEvent::TurnStarted {
                                            turn_epoch,
                                            turn_id: turn_id.clone(),
                                        },
                                    );
                                }
                                "message/reasoning_delta" => {
                                    emit(
                                        &ev_tx,
                                        CodexEvent::Activity {
                                            turn_epoch,
                                            label: "推理分析中…".into(),
                                        },
                                    );
                                }
                                "message/delta" => {
                                    if let Some(delta) = payload
                                        .get("delta")
                                        .or_else(|| payload.get("text"))
                                        .and_then(Value::as_str)
                                    {
                                        if !delta.is_empty() {
                                            accumulated.push_str(delta);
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
                                "tool/started" | "tool/call" => {
                                    let name = payload
                                        .get("tool")
                                        .or_else(|| payload.get("name"))
                                        .and_then(Value::as_str)
                                        .unwrap_or("本地工具");
                                    emit(
                                        &ev_tx,
                                        CodexEvent::Activity {
                                            turn_epoch,
                                            label: format!("执行: {name}"),
                                        },
                                    );
                                }
                                "model/response" => {
                                    if let Some(txt) = payload
                                        .get("content")
                                        .or_else(|| payload.get("text"))
                                        .and_then(Value::as_str)
                                        .filter(|s| !s.trim().is_empty())
                                    {
                                        fallback_text = Some(txt.to_string());
                                    }
                                }
                                "turn/error" | "error" => {
                                    let err = payload
                                        .get("message")
                                        .or_else(|| payload.get("error"))
                                        .and_then(Value::as_str)
                                        .map(str::to_string)
                                        .unwrap_or_else(|| format!("{payload}"));
                                    turn_error = Some(err);
                                    break;
                                }
                                "turn/completed" => {
                                    srv.active_turn_id = None;
                                    if let Some(txt) = payload
                                        .get("content")
                                        .or_else(|| payload.get("text"))
                                        .and_then(Value::as_str)
                                        .filter(|s| !s.trim().is_empty())
                                    {
                                        fallback_text = Some(txt.to_string());
                                    }
                                    break;
                                }
                                _ => {}
                            }
                        }
                        Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            server_broken = true;
                            turn_error = Some("Octos 服务进程意外退出".into());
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
                            note: "Octos 服务已断开".into(),
                        },
                    );
                } else if turn_error.is_none() && !superseded {
                    if let Some(srv) = server.as_mut() {
                        srv.first_turn = false;
                    }
                }

                if !superseded {
                    let final_text = if !accumulated.trim().is_empty() {
                        Some(accumulated)
                    } else {
                        fallback_text
                    };
                    emit(
                        &ev_tx,
                        CodexEvent::TurnCompleted {
                            turn_epoch,
                            final_text,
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

    #[test]
    fn mock_agy_acp_streams_multimodal_sets_model_and_handles_permission() {
        let dir = std::env::temp_dir().join(format!("solid-agy-acp-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let img = dir.join("frame.png");
        std::fs::write(&img, b"\x89PNG\r\n\x1a\n").unwrap();
        let script = dir.join("fake-agy.sh");
        let body = r#"#!/usr/bin/env python3
import sys, json
for line in sys.stdin:
    line = line.strip()
    if not line: continue
    msg = json.loads(line)
    m = msg.get("method")
    mid = msg.get("id")
    if m == "initialize":
        print(json.dumps({"id": mid, "result": {"protocolVersion": 1}}), flush=True)
    elif m == "session/new":
        print(json.dumps({"id": mid, "result": {"sessionId": "agy-sess-1"}}), flush=True)
    elif m == "session/set_config_option":
        print(json.dumps({"id": mid, "result": {"ok": True}}), flush=True)
    elif m == "session/prompt":
        blocks = msg["params"]["prompt"]
        has_img = any(b.get("type") == "image" for b in blocks)
        print(json.dumps({"id": 77, "method": "session/request_permission", "params": {"toolCall": {"title": "Inspect CAD", "kind": "read"}, "options": [{"optionId": "allow_once", "kind": "allow_once"}, {"optionId": "reject_once", "kind": "reject_once"}]}}), flush=True)
        verdict = json.loads(sys.stdin.readline())
        opt = verdict["result"]["outcome"]["optionId"]
        print(json.dumps({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"AGY图={has_img},许可={opt}"}}}}), flush=True)
        print(json.dumps({"id": mid, "result": {"stopReason": "end_turn"}}), flush=True)
"#;
        std::fs::write(&script, body).unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();

        let mut bridge = CodexBridge::new_with_runtime(AgentRuntime::Antigravity, Some(script));
        bridge.mode = CodexMode::WorkspaceWrite;
        bridge.model = "gemini-4-neon".into();
        bridge.effort = "high".into();
        bridge.send_turn(
            CodexTurnRequest {
                prompt: "检查当前界面".into(),
                screen_context_json: Some("{}".into()),
                images: vec![img],
            },
            dir.clone(),
        );
        let mut saw_perm = false;
        let mut streamed = String::new();
        let mut done = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline && done.is_none() {
            for ev in bridge.poll_events() {
                match ev {
                    CodexEvent::ApprovalRequested { .. } => {
                        saw_perm = true;
                        bridge.respond_approval(true);
                    }
                    CodexEvent::Delta { text, .. } => streamed.push_str(&text),
                    CodexEvent::TurnCompleted { final_text, error, .. } => {
                        assert!(error.is_none(), "agy err: {error:?}");
                        done = final_text;
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(saw_perm);
        assert_eq!(streamed, "AGY图=True,许可=allow_once");
        assert_eq!(done.as_deref(), Some("AGY图=True,许可=allow_once"));
        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mock_octos_oup3_opens_session_and_streams_string_input() {
        let dir = std::env::temp_dir().join(format!("solid-octos-oup-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("fake-octos.sh");
        let body = r#"#!/usr/bin/env python3
import sys, json
for line in sys.stdin:
    line = line.strip()
    if not line: continue
    msg = json.loads(line)
    m = msg.get("method")
    mid = msg.get("id")
    if m == "session/open":
        assert msg["params"]["profile_id"] == "oasp-ms001-qwen4"
        print(json.dumps({"id": mid, "result": {"created": True}}), flush=True)
    elif m == "turn/start":
        assert isinstance(msg["params"]["input"], str)
        print(json.dumps({"id": mid, "result": {"accepted": True}}), flush=True)
        print(json.dumps({"method": "message/reasoning_delta", "params": {"payload": {"delta": "think"}}}), flush=True)
        print(json.dumps({"method": "message/delta", "params": {"payload": {"delta": "Octos流式回复"}}}), flush=True)
        print(json.dumps({"method": "turn/completed", "params": {"payload": {"status": "ok"}}}), flush=True)
"#;
        std::fs::write(&script, body).unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();

        let mut bridge = CodexBridge::new_with_runtime(AgentRuntime::Octos, Some(script));
        bridge.octos_profile = "oasp-ms001-qwen4".into();
        bridge.model = "DeepSeek-V4.1".into();
        bridge.send_turn(
            CodexTurnRequest {
                prompt: "你好 Octos".into(),
                screen_context_json: None,
                images: vec![],
            },
            dir.clone(),
        );
        let mut streamed = String::new();
        let mut done = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline && done.is_none() {
            for ev in bridge.poll_events() {
                match ev {
                    CodexEvent::Delta { text, .. } => streamed.push_str(&text),
                    CodexEvent::TurnCompleted { final_text, error, .. } => {
                        assert!(error.is_none(), "octos err: {error:?}");
                        done = final_text;
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(streamed, "Octos流式回复");
        assert_eq!(done.as_deref(), Some("Octos流式回复"));
        bridge.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mock_agy_parallel_permissions_never_deadlock_and_readonly_auto_rejects() {
        let dir = std::env::temp_dir().join(format!("solid-agy-par-perm-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("fake-agy-par.sh");
        let body = r#"#!/usr/bin/env python3
import sys, json
for line in sys.stdin:
    line = line.strip()
    if not line: continue
    msg = json.loads(line)
    m = msg.get("method")
    mid = msg.get("id")
    if m == "initialize":
        print(json.dumps({"id": mid, "result": {"protocolVersion": 1}}), flush=True)
    elif m == "session/new":
        print(json.dumps({"id": mid, "result": {"sessionId": "agy-par-1"}}), flush=True)
    elif m == "session/set_config_option":
        print(json.dumps({"id": mid, "result": {"ok": True}}), flush=True)
    elif m == "session/prompt":
        # Emit TWO parallel permission requests before waiting for responses!
        print(json.dumps({"id": 101, "method": "session/request_permission", "params": {"toolCall": {"title": "read_file", "kind": "read"}, "options": [{"optionId": "allow_once", "kind": "allow_once"}, {"optionId": "reject_once", "kind": "reject_once"}]}}), flush=True)
        print(json.dumps({"id": 102, "method": "session/request_permission", "params": {"toolCall": {"title": "run_command", "kind": "execute"}, "options": [{"optionId": "allow_once", "kind": "allow_once"}, {"optionId": "reject_once", "kind": "reject_once"}]}}), flush=True)
        r1 = json.loads(sys.stdin.readline())
        r2 = json.loads(sys.stdin.readline())
        o1 = r1["result"]["outcome"]["optionId"]
        o2 = r2["result"]["outcome"]["optionId"]
        print(json.dumps({"method": "session/update", "params": {"update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"r1={r1['id']}:{o1},r2={r2['id']}:{o2}"}}}}), flush=True)
        print(json.dumps({"id": mid, "result": {"stopReason": "end_turn"}}), flush=True)
"#;
        std::fs::write(&script, body).unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();

        // 1) WorkspaceWrite: both parallel requests queued and answered in FIFO order without deadlock
        let mut bridge = CodexBridge::new_with_runtime(AgentRuntime::Antigravity, Some(script.clone()));
        bridge.mode = CodexMode::WorkspaceWrite;
        bridge.send_turn(
            CodexTurnRequest { prompt: "two tools".into(), screen_context_json: None, images: vec![] },
            dir.clone(),
        );
        let mut done = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline && done.is_none() {
            for ev in bridge.poll_events() {
                if let CodexEvent::TurnCompleted { final_text, error, .. } = ev {
                    assert!(error.is_none(), "err: {error:?}");
                    done = final_text;
                }
            }
            if bridge.has_pending_approval() {
                bridge.respond_approval(true);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(done.as_deref(), Some("r1=101:allow_once,r2=102:allow_once"));
        bridge.shutdown();

        // 2) ReadOnly (仅控界面): both external tool permissions auto-rejected immediately without user block
        let mut bridge_ro = CodexBridge::new_with_runtime(AgentRuntime::Antigravity, Some(script));
        bridge_ro.mode = CodexMode::ReadOnly;
        bridge_ro.send_turn(
            CodexTurnRequest { prompt: "analyze".into(), screen_context_json: None, images: vec![] },
            dir.clone(),
        );
        let mut done_ro = None;
        let deadline2 = std::time::Instant::now() + Duration::from_secs(8);
        while std::time::Instant::now() < deadline2 && done_ro.is_none() {
            for ev in bridge_ro.poll_events() {
                assert!(!matches!(ev, CodexEvent::ApprovalRequested { .. }), "ReadOnly must not stall on external tool approval");
                if let CodexEvent::TurnCompleted { final_text, error, .. } = ev {
                    assert!(error.is_none(), "err: {error:?}");
                    done_ro = final_text;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(done_ro.as_deref(), Some("r1=101:reject_once,r2=102:reject_once"));
        bridge_ro.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extracts_studio_action_blocks_cleanly() {
        let raw = "已切换到受力热图。\n```studio-action\n{\"tool\":\"studio_run_analysis\",\"arguments\":{\"kind\":\"fea_stress\",\"load_kg\":1}}\n```\n请查看 3D 视口。";
        let (clean, acts) = extract_studio_actions(raw);
        assert_eq!(acts.len(), 1);
        assert_eq!(acts[0].0, "studio_run_analysis");
        assert_eq!(acts[0].1["load_kg"], 1);
        assert!(clean.contains("已切换到受力热图"));
        assert!(!clean.contains("studio-action"));
    }
}
