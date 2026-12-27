# Maker Generative Design Studio — HD 细节设计与交互规范（Phase B · v1.0）

> **上游基线**：已通过消费者产品设计师 96–99/100 终审与用户签核的 [PRD_AND_ADR.md](file:///Users/ychen/home/solidworks/docs/product/PRD_AND_ADR.md) 及 8 张真机 Adora Nano LD 设计稿（`LD-01` ~ `LD-08`，[LD_UX_SCORECARD.md](file:///Users/ychen/home/solidworks/docs/ux/LD_UX_SCORECARD.md)）。  
> **目标**：为 Makepad `apps/fab` 桌面客户端（`solid-studio`）与 Octos Agent 工具链（`solid-mcp`）提供像素级零歧义的 **HD 视觉令牌、组件交互状态机、3D 舞台动效协议与前后端数据契约**。

---

## 一、Makepad Fab 原生设计令牌映射表（严格绑定 `fab/controls/src/theme.rs`）

| 语义层级 | HD 规范值（Dark Graphite Host） | Makepad `fab.*` 令牌 | 对比度 / 用途约束 |
|---|---|---|---|
| 应用容器底 | `#242427` | `fab.color_area` / `theme.color_surface_container` | 主窗体最底层 |
| 停靠面板底 | `#2b2b2f` | `fab.color_panel` / `fab.color_editor` | 左/右 Dock、`BomPanel`、`Deliver` 卡片底 |
| 顶栏 / 底栏 / 标签栏 | `#303035` / `#2d2d32` | `fab.color_topbar` / `fab.color_statusbar` / `fab.color_header` | 顶栏固定 `38px`，Tab 栏 `32px`，底栏 `24px` |
| 凹陷输入槽 / 曲线底 | `#202024` | `fab.color_input` / `fab.color_panel_sub` | 搜索框、Octos 输入框、Pareto/TCO 图表底 |
| 悬浮玻璃浮层 | `rgba(44,44,49,0.90)` + `1px rgba(255,255,255,0.11)` | `fab.color_popover` / `fab.color_float` + `fab.color_float_border` | `Stage` 模式条、工具条、`ai_prompt`、`ReviewStrip`、`FabProgressCard` |
| 3D 舞台背景 | `#303135`（无接缝纯中性暖灰） | `fab.color_vp_bg_top` / `bottom` 调谐为 `#333438 → #2d2e32` | 与 3D 泥模/真实金属无接缝融合，禁止硬裁剪边界 |
| 一级正文 | `#f3f4f6` | `fab.color_text` | ≥ 11.5:1，标题、主数值（`font_variant: tabular-nums`） |
| 二级正文 | `#b5b8c4` | `fab.color_text_dim` | ≥ 6.4:1，描述文案、表头、次要标签 |
| 三级辅助字 | `#969aa8` | `fab.color_text_muted`（提升至 WCAG AA 地板） | ≥ 4.8:1，底栏状态、时间戳、轴刻度，**严禁低于 4.5:1** |
| 主交互蓝（Accent） | `#559aff`（柔底 `14%` / 框 `38%`） | `fab.color_accent` | 焦点态、选中态、Grow 空间、阶段一主 CTA |
| 通过 / 推荐（OK） | `#50c885`（柔底 `13%` / 框 `34%`） | `fab.color_ok` | 8-Gate 绿灯、Preserve 空间、推荐方案 B、交付导出主 CTA |
| 决策告警（Warn） | `#e8af45` | `fab.color_warning` | 待拍板提示、断裂高危环、铝模+钢镶件标记 |
| 红线冲突（Err） | `#ef6363` | `fab.color_error` | Avoid 空间、M02 四面行位磨损热区 |
| 对比幽灵（Ghost） | `#b18cfa`（柔底 `16%` / 框 `42%`） | `fab.color_ghost`（新增令牌） | 3D 运动学下垂 Ghost、ReviewStrip 激活态按钮 |
| 机械圆角 | 控制件 `5px` / 面板与卡片 `7px–10px` | `fab.radius` / `fab.radius_lg` | 保持精密机械美学，禁用过度圆润卡通大圆角 |

---

## 二、全组件微交互状态机（8 大核心部件）

### 1. 顶栏 4 阶段主轴（`FabTopBar` · `Brief → Explore → Tune → Ship`）
- **状态**：`Completed`（绿点 `5px` + `#b5b8c4`）| `Active`（抬升 `#313136` + 顶部 `1px` 内高光 + 蓝序号）| `Upcoming`（透明底 + `#969aa8`）。
- **快捷键**：`Cmd+1` Brief、`Cmd+2` Explore、`Cmd+3` Tune、`Cmd+4` Ship、`Cmd+/` 切换 Octos 侧栏。
- **Deliver 按钮克制规则**：阶段 1–3 保持中性描边（`rgba(255,255,255,0.14)`），仅当 `8/8 Gates PASS` 或处于阶段 4 时转为柔和绿描边（不与底部主导出键抢焦点）。

### 2. 3D 舞台（`Stage`）与 `Follow AI` / `TempTab` 联动
- **模式切换（`FabSegmentTab`）**：`Model`（真机 PBR）| `Zones`（3D Shader 三色空间）| `Force`（满载应力/位移）| `DFM`（拔模/行位/CNC 可达热力图）。切换动效 `140ms ease-out` 平滑混色，零闪烁。
- **单线精密引线规范**：所有 3D 标注重叠在金属高光面上时，引线自带 `1px rgba(20,20,24,0.85)` 深色投影描边；端点白环 `6px` 精准锚定真实 3D 投影坐标；引线与气泡边框 `0px` 齐平相接（严禁悬空断点）。
- **`TempTab` 临时检视**：Octos 触发局部特写（如左肩强化提案 #4）时，顶部居中淡入 `← 返回全局 | 临时检视 · ...` 胶囊，`Esc` 或点击即平滑插值恢复原相机机位。

### 3. 3D 原地语义气泡（`tools/ai_prompt`）
- **唤起**：点击任意 3D 部件表面（如左肩基座）即按法线方向在空白视口侧弹出，自动注入 `@shoulder_mount` 等语义锚点。
- **单主按钮纪律**：输入框内 `↑` 在未输入时为静默灰，输入或选择范围（`应用到双臂` / `仅单臂` / `锁死此安装面`）后仅保留 1 枚主色确认动作。

### 4. 可逆提案评审条（`ReviewStrip`）
- **生命周期**：`ProposalPending` → 用户点击 `Ghost`（按钮切为淡紫激活态 `ghost-on` 并实时开关 3D 半透明下垂模型）→ 点击 `退回`（零成本回滚快照）或 `采纳此改动`（提交快照并刷新 8-Gate 计数与 TCO）。

### 5. 批量阶梯与 Pareto 探索台（`Editor::Explore`）
- **交互联动**：点击顶部批量分段器（`首批 200 | 1,000 | 2,000 | 5,000`），实时调用 `solid-dfm-tco` 重算所有候选方案的模具摊销与单台 TCO：
  - `200 台`：方案 B（`¥1,680`）自动获得绿色「推荐」光环；
  - `≥ 2,400 台`：系统高亮提示「已越过 2,400 台铝/钢模切换拐点，M01/M02 自动切换 718H 永久钢模」，5,000 台降至 `¥590 / 台`。
- **点选同步**：悬停/点击 Pareto 散点或左侧方案卡，双向高亮并同步更新 3D 视口材料与 Ghost 位移标尺。

### 6. 白话 DFM 体检与原地二选一决策卡（`ChecksPanel`）
- **渐进披露**：默认顶部仅展示 `需你拍板（N 项）`，其余已通过项折叠在 `静默通过校验（16 项 PASS）` 绿色摘要卡中，点击 `展开全部 16 项校验明细 ⌄` 展开完整表格。
- **就近操作（Gestalt Proximity）**：可自动修复项（如 `M04 云台壳内壁拔模 0.8° → 2.0°`）将 `✦ 一键微调至 2.0°` 按钮内嵌于卡片内部，点击即原地变绿并计入 `静默通过`。
- **商业拍板项（M02 底壳）**：点击卡片相机平滑拉近真实 `base_body.stl` M02 散热格栅热区，单线直连右侧二选一决策卡（`7075 铝模仁+钢制行位镶件` vs `718H 永久钢模`），切换选项即刻更新 BOM 与 200→5k 曲线。

### 7. 分组混搭工艺 BOM 与线性成本曲线（`BomPanel` 扩展）
- **三分组结构**：`一、外观大壳` / `二、高受力金属件` / `三、内部免模支架与标准紧固件`，每组带实时小计，6 项精确汇总等于顶栏 Hero 单台成本（`¥937 + ¥460 + ¥283 = ¥1,680`）。
- **单件工艺切换胶囊**：点击任意行的工艺胶囊（`FDM PET-CF` / `SLA` / `CNC 6061` / `7075 铝模` / `铝模+钢镶件` / `718H 钢模`）即时弹出下拉，切换后 **< 16ms** 重算单台 TCO、开模套数、前期模费节省额、线性成本曲线及 8-Gate 状态。
- **双行右对齐价格脊线**：主单台成本加粗右对齐（`¥478`），下方小字右对齐拆解（`模摊 ¥410 + 件 ¥68`），全局采用 `tabular-nums`。

### 8. 8-Gate 签核墙与 4 工艺直发交付台（`Editor::Deliver`）
- **强门禁规则**：G1–G8 任一项未通过时，顶部签核条对应胶囊标红并可点击直跳修复页，底部主按钮降级为禁用态并提示缺口；全绿时亮起唯一翡翠绿主按钮 **`一键导出下游制造包 (.zip)`**。
- **缩略图联动**：点击左侧 `01 3D 打印` / `02 CNC 金属` / `03 注塑铝钢模` / `04 采购 BOM 与 URDF` 桶时，右侧同步切换排模卡/公差清单/排盘预览，并在 3D 核验缩略图中高亮对应工艺部件。

---

## 三、Octos Agent ↔ Engine ↔ UI 统一工具契约（`solid-mcp` JSON-RPC 2.0）

| MCP Tool 名称 | 对应 ADR / 阶段 | 输入参数摘要 | 返回结构化载荷（驱动 UI 实时刷新） |
|---|---|---|---|
| `brief_ingest` | ADR-02 / Brief | `adora_dir`, `so102_dir`, `intent_text` | 解析的 4 份资产校验结果、薄弱断裂区定位、默认硬约束与 4 工艺池 |
| `zones_update` | ADR-03 / Brief | `zone_kind (preserve/avoid/grow)`, `part_ids[]`, `anchor`, `rule_text` | 更新后的空间边界掩码与受保护安装面锁状态 |
| `explore_pareto` | ADR-05 / Explore | `batch_volume (50..10000)`, `payload_g`, `max_deflection_mm` | 4 套候选方案（A/B/C/D）、Pareto 坐标、3D 挠度对比数据、推荐方案与拐点台数 |
| `proposal_review` | ADR-04 / Explore | `proposal_id`, `action (preview_ghost/accept/decline)` | 快照版本、指标 Delta、相机 Follow 目标与 TempTab 状态 |
| `dfm_inspect` | ADR-06 / Tune | `plan_id`, `batch_volume` | `action_required[]`（需拍板项）+ `passed[]`（静默通过项）+ 3D 热区世界坐标 |
| `dfm_apply_decision` | ADR-06 / Tune | `finding_id`, `option_id`（如 `m02_alu_steel_insert` / `m04_auto_draft_2deg`） | 修复后 DFM 状态、更新的模具寿命/模费与 8-Gate 变化 |
| `bom_switch_process` | ADR-07 / Tune | `part_group_id`, `process`, `batch_volume` | 精确核对的 6 项单台 TCO 账本、3 分组小计、96 颗热熔螺母汇总与 200→5k 曲线点集 |
| `deliver_export_pack` | ADR-08 / Ship | `output_dir`, `sync_urdf_path` | 8-Gate 签核证书、4 工艺目录与真实下游文件清单（`.3mf` / `.step` / `.xlsx` / `.urdf` / `.zip`） |
| `zoom_navigate` | ADR-09 / Explore | `level (L0..L3)`, `target_id`, `fullscreen (bool)` | 切换语义缩放层级、全屏聚焦开关、15% 霜化幽灵掩码、自动锁死接口清单及四层向上冒泡 Delta |
| `occt_apply_dfm_edit` | ADR-10 / Tune (L3) | `step_path`, `op (draft/fillet/coring/shrinkage)`, `params` | 通过开源 **OCCT** 真实 B-Rep 内核修改实体并导出开模级 `STEP AP242` 与拓扑校验结果 |
| `moldflow_run_fast` | ADR-10 / Tune (L3) | `part_id`, `resin_id`, `gates[]`, `runner_kind` | **前台纯 Rust（1–2s）** 快行法 / 2.5D 薄壳 Hele-Shaw 求解：0→100% 充填波前、熔接线、困气、锁模力估算与实时 TCO 联动 |
| `moldflow_verify_3d_batch` | ADR-10 / Tune (L3) | `part_id`, `resin_id`, `gate_candidates[4]` | **后台 3D 精算（`openInjMoldSim` / OpenFOAM）** 在 `ms001–ms004` 4 节点并发验证 Cross-WLF + Tait PVT，输出模厂对账级物理报告与浇口/排气卡 |
| `project_new` | ADR-11 / Project | `name`, `root_dir`, `template (blank/adora_nano)` | 创建规范 `<Name>.solidproj/` 目录包、初始化 `project.json` 与 4 阶段子目录并设为当前激活项目 |
| `project_load` | ADR-11 / Project | `project_path`, `force_discard_dirty (bool)` | 校验 `project.json` 与全量文件 SHA-256、恢复上次 Stage/Zoom/全屏态与全部 BOM/DFM/模流状态 |
| `project_save` | ADR-11 / Project | `snapshot_label (opt)` | 原子写盘（temp→rename）更新 `project.json` 与各阶段数据、清除 `dirty` 标志、可选落盘命名快照 |
| `project_save_as` | ADR-11 / Project | `dest_path`, `new_name` | 完整克隆当前 `.solidproj/` 全部 4 阶段关联资产与状态为独立分支项目并切换激活上下文 |
| `project_close` | ADR-11 / Project | `save_before_close (bool)`, `force_discard (bool)` | 若存在未保存改动则强制按参数保存或拦截返回 `dirty_guard_required`，关闭后清空当前上下文回到 Project Hub |
| `project_status` | ADR-11 / Project | *(none)* | 返回当前打开项目路径、是否 `dirty`、改动摘要、4 阶段文件计数（`4+4+49+4=61`）与过期交付告警 |
| `fs_list` | ADR-11 / File-Ops | `stage (all/brief/explore/tune/ship/snapshots)`, `rel_dir` | 列出当前项目沙箱内文件清单、大小、SHA-256、关联阶段与修改状态 |
| `fs_read` | ADR-11 / File-Ops | `rel_path`, `max_bytes` | 安全读取当前项目内文本/JSON/URDF/Markdown/CSV 或返回二进制 CAD（`.stp/.3mf/.xlsx/.pptx`）结构化元信息 |
| `fs_write` | ADR-11 / File-Ops | `rel_path`, `content`, `stage` | 原子写入/更新当前项目内文件、自动登记 `project.json` 索引、标记 `dirty=true` 并写入 `agent_log/audit.jsonl` |
| `fs_import_asset` | ADR-11 / File-Ops | `source_abs_path`, `stage`, `copy_mode (copy/link)` | 将外部 `.stp/.stl/.urdf/.xls/.pptx` 安全纳入对应阶段目录、计算 SHA-256 并登记入账 |
| `fs_move_or_copy` | ADR-11 / File-Ops | `src_rel_path`, `dst_rel_path`, `mode (move/copy)` | 项目沙箱内安全重命名/移动/复制，自动同步更新 `project.json` 中的阶段文件引用 |
| `fs_delete` | ADR-11 / File-Ops | `rel_path`, `restore_from_trash (opt)` | 默认安全移入 `.solidproj/.trash/`（支持按需恢复，严禁不可逆硬删），并记录审计日志 |
| `viewport_control` | ADR-12 / 3D Stage | `camera_preset (iso/front/side/top)`, `section_axis (none/x/y/z)`, `section_ratio (0..1)`, `field_mode` | 同步驱动原生 Metal 3D 视口相机角度、实时剖切平面位置与表面热力/实体渲染模式 |
| `moldflow_drag_gate` | ADR-12 / Tune (L3) | `part_id`, `gate_index (1..4)`, `pos_mm[3]` | 将浇口点投影贴合 M02 3D 网格曲面并触发 `< 50 ms` 前台重算，返回更新后的顶点充填标量场、锁模力与整机 TCO |
| `moldflow_solve_native_3d` | ADR-13 / Tune (L3) | `part_id`, `resin_id`, `candidates[] (G0..G3)`, `mesh_level (fast/standard)` | 调用 M3 原生 ARM64 `OpenFOAM.app`（零 Docker）+ 自编 `CrossWLF/Tait` 插件执行三维 `snappyHexMesh` + `compressibleInterFoam` 求解，输出时间步 3D 顶点场文件与三方对账物理结果 |
| `printer_list_devices` | ADR-14 / Ship | `include_virtual (bool)` | 通过 `fab/printer_link` 扫描局域网 Bambu Lab / Klipper-Moonraker 与虚拟演示机，返回在线状态、喷嘴/热床温、AMS 料盘材料与余量 |
| `printer_slice_plate` | ADR-14 / Ship | `part_ids[]`, `printer_id`, `material (PETG/PLA-CF)`, `layer_height_mm` | 调用 `fab/{slicer,toolpath,gcode}` 执行 `256×256` 自动排盘切片，返回总层数、耗材克重、预计时长、可打印性体检与 `.gcode.3mf` 路径 |
| `printer_send_and_start` | ADR-14 / Ship | `printer_id`, `plate_job_path`, `ams_tray_index`, `confirmed (bool)` | 强制校验 `8-Gate` + 可打印安全门禁与用户显式确认后，经 FTPS/Moonraker 上传并启动打印任务 |
| `printer_control_status` | ADR-14 / Ship | `printer_id`, `action (status/pause/resume/stop)` | 返回实时喷嘴/热床温度、当前打印层、完成百分比、剩余时间与摄像头快照，或执行暂停/恢复/安全终止 |
| `cad_load_assembly` | ADR-15 / v2.0 | `source_path (.urdf/.stp/.stl)`, `project_name` | 通用解析任意外部 CAD 装配体为真实 `AssemblyNode` 树（含最小垫片/紧固件）、几何体量特征与实时 `.meshbin` |
| `assembly_peel_explode` | ADR-15 / v2.0 | `mode (assembled/peel/explode/interior)`, `ratio (0..1)`, `peeled_node_ids[]` | 驱动外壳平滑动感掀开或爆炸展开露出内部部件，并返回更新的节点位移变换矩阵 |
| `assembly_group_atomic` | ADR-15 / v2.0 | `unit_name`, `node_ids[]`, `action (group/ungroup)`, `locked_process (opt)` | 将选定部件编组/解组为「不可分制造整体（Atomic Unit）」，锁定工艺与下游输出边界，同时保留内部单件检视能力 |
| `assembly_set_color_code` | ADR-15 / v2.0 | `scheme (process/progress/material)` | 切换整机 3D 视图染色模式（🟠FDM / 🟣SLA / 🔵CNC / 🟢开模 / ⚪外购标准件 或 未定/权衡/定型）并返回实时进展汇总 |
| `node_explore_options` | ADR-15 / v2.0 | `target_id (node_or_unit_id)`, `batch_volume` | 基于目标真实网格体积/壁厚/悬垂/拔模动态生成多工艺候选与成本/交期权衡（自动识别标准垫片推荐外购） |
| `node_commit_decision` | ADR-15 / v2.0 | `target_id`, `process`, `status (exploring/ready)` | 提交该节点/不可分单元的工艺与定型决策，实时向上冒泡刷新整机 Color Code、进度条与 TCO |
| `fab_slice_beads` | ADR-15 / v2.0 | `unit_id_or_node_id`, `layer_height_mm`, `infill_pattern (gyroid/grid)` | 调用 `makepad-fab-slicer/toolpath/gcode` 生成真实逐层 `MoveRecord` 与 3D 挤出丝 `.beads` 缓存供逐笔可视化 |
| `deliver_by_atomic_units` | ADR-15 / v2.0 | `output_dir`, `unit_ids[]` | 严格按「不可分制造单元」分桶打包下游标准件（开模 STEP+模流 / CNC STEP / FDM 真切片包 / SLA 排盘 / 外购 BOM） |

---

## 四、v1.1 增量规范补充（ADR-09 全层级全屏缩放 + ADR-10 OCCT 与双层模流架构）

1. **全层级全屏沉浸呈现（`ADR-09` · `R9.4`）**：
   - `L0 整机`、`L1 组件`、`L2 部件`、`L3 单零件` 任一层级按下 **`F`** 或点击视口右上 **`⛶ 全屏 (F)`**，平滑收起左侧 Explore/DFM 栏与右侧 Octos 栏，进入 **100% 全屏 3D 舞台**；
   - 全屏态保留悬浮顶部四级面包屑（`L0 › L1 › L2 › L3`）、右上场切换/退出全屏按钮、左下缩略图缩放轨（或色标）及底部轻盈 `ReviewStrip`，支持在全屏状态下双击钻入 / `Esc` 逐级拉远，无需退出全屏。
2. **「OCCT 真实几何 + 双层模流后端」技术分层（`ADR-10` · 绝不从零重写 Moldex3D）**：
   - **真实 B-Rep 层（OCCT）**：调用开源 Open CASCADE（C++/FFI 或 CLI 桥接）执行真几何拔模（`BRepOffsetAPI_DraftAngle`）、清根圆角（`BRepFilletAPI_MakeFillet`）、防缩痕减胶（Coring）与 PC+ABS 缩水率缩放，确保交付的 `.step` 直接通过模厂 CNC/EDM 审图；
   - **前台秒级交互层（纯 Rust，1–2 秒）**：在 `solid-moldflow` crate 内实现网格测地快行法（Fast Marching）与 2.5D 薄壳 Hele-Shaw 近似求解，支撑 Makepad 3D 视口内拖动 `①–④` 进胶点即时刷新波前动画、熔接线、困气与锁模力估算；
   - **后台 3D 精算层（`openInjMoldSim` / OpenFOAM，4 节点并发）**：通过 `devhub job submit --batch` 在 `ms001–ms004` 4 台工作节点并发跑 4 套浇口方案（Cross-WLF 粘度 + Tait PVT，严守每节点 CPU/RAM 护栏、`0` GPU），跑完自动回填精准锁模力/压力/冷却/降解数据与模厂对账报告。

---

## 五、v1.2 增量规范补充（ADR-11 `.solidproj` 项目生命周期与 Agent 沙箱文件操作）

1. **`.solidproj/` 目录包结构与原子持久化**：
   - 目录规范：`project.json`（含 `schema_version = "1.2"`, `project_id`, `name`, `active_stage`, `zoom_level`, `fullscreen`, `dirty`, `unsaved_summary[]`, `manifest_entries[]`, `delivery_stale`）、`01_brief/`、`02_explore/`、`03_tune/`、`04_ship/`、`snapshots/`、`agent_log/audit.jsonl`、`.trash/`。
   - **安全沙箱硬约束**：所有 `fs_*` 工具必须将相对路径规范化并验证严格位于当前已打开的 `<Project>.solidproj/` 根目录内，拒绝 `..` 路径逃逸、符号链接越界或无打开项目时的盲写；所有写入均经 `.tmp` + `rename` 原子提交。
2. **Makepad 桌面端交互状态机**：
   - **Project Hub (`LD-11`)**：无打开项目或执行 `Close` 后自动呈现，展示 `~/solidworks/projects/` 下全部 `.solidproj` 卡片（3D 预览、4 阶段进度点、成本与关联文件数）、过滤/搜索与单虚线拖入槽；快捷键 `Cmd+N` 新建、`Cmd+O` 打开。
   - **工作区顶栏项目菜单 & 资产抽屉 (`LD-11B`)**：点击顶栏项目标题胶囊呼出 `新建 / 打开 / 最近打开 / 保存 (Cmd+S) / 另存为 (Cmd+Shift+S) / 创建快照 / 关闭项目 (Cmd+W)`；标题旁琥珀圆点 `●` 与右栏 `项目文件 (61)` 抽屉实时同步未保存状态与下游交付包 `待同步重打包` 告警；存在未保存改动时触发 `Close` 或 `Load` 必须先经居中防丢确认弹窗（`取消` / `放弃改动` / **`✓ 保存并关闭`**）。

---

## 六、v1.3 增量规范补充（ADR-12 原生 Metal 交互 3D 视口 + ADR-13 零 Docker 原生 OpenFOAM 3D 模流）

1. **Makepad 原生 Metal 3D 交互视口（`ADR-12`）**：
   - **渲染管线**：复用 Makepad `Geometry` + 自定义 `DrawLitMesh`（含 3 点工作室 PBR 漫反射/菲涅尔高光、每顶点 `scalar_field` 颜色映射、实时 `section_plane` `vec4` 剖切与剖面背板高亮、2-Pass 霜化幽灵半透）+ 硬件 Z-Buffer。
   - **交互手势、悬浮控制与常驻 Octos 对话直驱**：左键拖曳 Orbit（阻尼平滑）、右键/Shift+左键 Pan、滚轮 Zoom、双击实体触发 `ADR-09` 下钻；右上极简 `ViewCube`（含 `透视 / 正交`）；左下轻盈悬浮剖切/浇口控制卡；底部居中悬浮单行 **视图与复位胶囊**；右侧默认常驻 **`Octos · 联动中` 对话面板（`FabAiPanel` + `Follow`）**，所有视口旋转、X/Y/Z 剖切、曲面浇口拖动、3D 精算发起、时间轴跳转与方案采纳均支持通过对话自然语言 1:1 替代手动 UX 操作，并与 3D 舞台双向实时同步。
   - **离线资产与实时联动**：直接读取项目内真实 `.stl` 与 `.bin` 顶点场缓存（`03_tune/moldflow_3d_fields/*.mfield`），确保全屏模式（`F`）与窗口缩放均保持原生 60fps 清晰渲染。
2. **零 Docker 原生 ARM64 OpenFOAM 3D 精算后端（`ADR-13`）**：
   - **运行环境**：M3 Max 本机原生 `OpenFOAM.app`（`brew install --cask gerlero/openfoam/openfoam`），零 Docker / 零 Linux VM；在 `$FOAM_USER_LIBBIN` 下通过 `wmake` 编译挂载轻量 `libsolidCrossWLFTait.so`（奇美 `PC-345K` Cross-WLF + 2-Domain Tait PVT）。
   - **三维求解与回传**：对 `G0–G3` 4 套浇口方案执行 `blockMesh → snappyHexMesh → compressibleInterFoam`，逐时间步提取三维相分数 `alpha.polymer`、温度 `T`、压力 `p_rgh` 并投影为轻量顶点场（供 Makepad 时间轴 `0.00 s → 2.80 s` 丝滑回放），同时更新三方对账 JSON（原厂 33 页报告 vs 秒级预演 vs 本机原生 3D 精算）与 `solid-mcp`（总计 **27 个工具**）。

---

## 七、v1.4 增量规范补充（ADR-14 复用 Makepad Fab 纯 Rust 切片与局域网直连 3D 打印机）

1. **零重写纯 Rust 复用架构（`fab/{slicer,toolpath,gcode,printer_link}`）**：
   - 在 `solid-studio` 与 `solid-deliver` 中直接集成同工作区 `makepad/apps/fab` 的 4 个纯 Rust crate：完成自动排盘（`256×256×256 mm`）、支撑/填充路径生成、G-code 打包（`.gcode.3mf`）、Bambu LAN（FTPS+MQTT+AMS+Camera）、Klipper/Moonraker 与 `VirtualLink` 虚拟打印仿真。
2. **直连打印仓交互与安全门禁（`LD-14`）**：
   - 入口位于 `4 Ship · 交付` 阶段的 `01 3D 打印（14 件）` 交付桶（一键进入「直连打印仓」）；主 3D 舞台展示实体纹理 PEI 热床、14 件真实内部支架排盘、实时层路径滑块（`Layer 84 / 142`，已切片层彩色路径 + 上方霜化实体预览）；
   - 右侧常驻 **`Octos · 联动中` 对话面板** 内嵌实时机台卡（在线机台切换、喷嘴/热床实时温控、AMS #1 `PETG 深灰` 自动配对、耗材 `118 g` / 时长 `3h 48m`）与底部聊天框，支持对话直驱切片/选料盘/发送打印；物理开打强制要求 `8-Gate 全绿 + 显式确认`，`solid-mcp` 扩展至 **31 个工具**。

---

## 八、v2.0 通用零硬编码架构规范（ADR-15 `AssemblyGraph` + 动感展开 + 不可分单元 + 真 Fab `Bead` 丝路）

1. **零硬编码单源驱动原则（Zero-Hardcoding Mandate）**：
   - `solid-studio` 彻底清除一切写死产品常量与静态场景图，统一由 `AssemblyGraph`（动态节点树 + 真实几何统计）与 `AtomicUnit[]`（用户自定义不可分制造整体）驱动；
   - 桌面端 UI 写回 `.solidproj/project.json` 必须执行 **无损合并（保留引擎 `manifest_entries` 与 `name` 等全部字段）**，且所有 `Octos` 聊天指令通过 `solid-mcp`（39 工具）真实执行并消费返回 JSON 刷新 UI。
2. **整机 3D 工艺/进展着色与动感展开（`LD-15`）**：
   - 5 色制造工艺编码：`FDM` `#eb8a34`（暖橙）、`SLA 光敏` `#a478f2`（紫罗兰）、`CNC` `#559aff`（钢蓝）、`注塑开模` `#50c885`（翡翠绿）、`外购标准件/沿用` `#8d94a6`（冷缎灰）；
   - 动感展开控制条支持点击外壳平滑掀开/退场并拖动展开比例（`0%–100%`），确保小至 M3 垫片均可点选打开。
3. **节点权衡、真 `fab` 挤出丝切片与按不可分单元输出（`LD-15B`）**：
   - 3D 视口渲染 `fab` 真 `Bead` 挤出丝管状几何（外墙暖橙 / 内墙琥珀 / Gyroid 填充青蓝 / 支撑淡紫 / 空驶天蓝 + 实时黄铜喷头位置），配纵向层滑块（`Layer 42 / 78`）与底部横向单层逐笔滑块（`Move 184 / 312`）；
   - 交付输出按不可分单元严格归档，避免把整体开模壳组拆碎或把标准外购垫片误送机加。

---

## 九、v2.1 物理三栏解耦规范（ADR-16 方案 B：左置设计探索台 + 中央纯净 3D + 右侧纯粹 Octos）

1. **三栏宽度与折叠契约（1440 px 基准 / 1544 px LD 画布）**：
   - **左栏（专属设计探索台 · `296–308 px`，可独立折叠 `◀`）**：按当前阶段动态切换结构化工作区——`1 Brief` 为装配树、不可分单元锁定与整机单元汇总；`2 Explore / 3 Tune` 为单件实测参数、2×2 多工艺对比卡、切片快捷微调与 5 组单元归档状态；`4 Ship` 为原子交付核验台。
   - **中栏（纯净 3D 金属舞台 · `Fill`，三栏同开占 ~57–59% 且 0 悬浮大面板遮挡）**：仅保留顶部轻面包屑/着色胶囊、底部动感展开或单层逐笔回放胶囊、左下极简图例与底栏 `ReviewStrip`。
   - **右栏（100% 纯粹 `Octos · 联动中` 对话区 · `324–336 px`，可独立收起）**：禁止钉死静态表格或工艺比价卡；全程仅承载多轮自然语言气泡、白话联动回执胶囊（如 `✓ 已同步至左侧设计探索台`）与底部快捷指令输入框，实现与左栏、中栏的 1:1 双向实时驱动。

---

## 十、v2.1 四大制造工艺独立专属 3D 物理动画舞台 + 注塑改模仿真规范（ADR-17）

1. **1 工艺 = 1 独立全画幅舞台**：在左栏「设计探索台」点击 4 工艺选项（`FDM / 注塑开模 / CNC 机加 / 光敏 SLA`）时，中央纯净 3D 舞台独占全画幅切换为该工艺的专属物理模拟渲染器与底部动画时间轴（**绝不将 CNC 与光敏 SLA 拼挤在同一页**），并支持通过右栏 `Octos` 对话一键切换。
2. **注塑开模专属舞台 · 双模式无缝切换（`LD-17` 倒模动画 ↔ `LD-17A` 改模仿真 ↔ 充模模流）**：
   - **倒模动画（`LD-17`）**：4 阶段连续时间轴 `01 合模 → 02 充模 → 03 抽芯倒模 → 04 顶针顶出`；半透上下模仁分离 + 发光分型线 + 紫罗兰侧滑块抽芯 + 顶针上推 + 拔模斜度热图（`≥ 1.5°` 翡翠绿 / `0.1–1.4°` 暖琥珀 / `< 0°` 珊瑚红倒扣）；
   - **开模改模仿真动画（`LD-17A`）**：在同一个零件上叠加半透 **「原设计轮廓 Ghost」**，通过 4 步连续改模时间轴（`01 原设计体检 → 02 自动倒圆角 R2.5 → 03 加拔模 1.5° + 去倒扣 → 04 满足开模`）动态演示锐利内角长出 `R2.5 mm` 圆角、侧壁加 `+1.5°` 拔模斜度（外观偏移 `≤ 0.8 mm`）、侧耳倒扣变为插穿直通位令 2 组侧滑块淡出消失（模费 `¥10.6 万 → ¥8.2 万`）及厚壁均厚防缩水，支持单点勾选逐项开关并由 OCCT B-Rep 真实落盘。
3. **独立 CNC 机加专属舞台（`LD-17B`）与独立光敏 SLA 专属舞台（`LD-17C`）**：
   - **CNC 五轴联动独立舞台（`LD-17B`）**：全画幅 5 轴 A/C 摇篮转台（实时演示 A 轴倾摆 `+26.0°`、C 轴圆盘旋转 `142.0°`）+ HSK-63A 热缩纤细刀柄与 φ6 球头刀冷却喷淋 + 贴合侧腔的三维曲面五轴联动刀路 + 半透 6061 铝毛坯 + `R1.2` 尖内角红警；支持一键切换 `5 轴联动仿真 | 3 轴翻面对比 | 尖角与干涉体检`，联动对比 `5 轴一次成型 (¥115)` vs `3 轴 2 次装夹 + 扩角 R3.0 (¥68 ★, 200 台省 ¥9,400)` vs `3 轴保留 R1.2 (¥82)`；
   - **光敏 SLA 独立舞台（`LD-17C`）**：全画幅倒挂铝平台从紫光液态树脂槽逐层拉升（`2,808 / 3,900 层 · 72%`）+ 18 根细针树状支撑 + 2 处防真空排液孔 + `35° 抽壳省料 42% (¥26 ★)` vs `0° 贴底实心 (¥45)` vs `45° 极致光洁 (¥31)` 独立配置台。
4. **通用 MCP 接口扩展（39 → 43 工具）**：新增 `mold_analyze_demold`、`mold_simulate_dfm_morph`、`cnc_analyze_toolpath`、`sla_analyze_orientation`，全部基于任意载入零件的真实三角网格 / OCCT B-Rep 零硬编码实时计算。

---

## 十一、v2.1 全局成本驱动工艺分配与四阶段主线闭环规范（ADR-18）

1. **四阶段顶栏主线统一**：全应用主导航统一收敛为 **`1 Import · 装配 → 2 Allocate · 成本分配 → 3 Adapt · 工艺改模 → 4 Ship · 交付`**，彻底消除原 `Explore / Tune` 职责重叠。
2. **全局成本与工艺分配驾驶舱（`LD-18` · 严格遵循方案 B 三栏解耦）**：
   - **左栏（设计探索台 · 全局成本分配）**：顶部 `50 / 200 / 1,000 / 5,000 台` 批量切换与「目标单台成本 + 负载安全系数」双红线指示；3 档一键全局最优策略（`零开模试产` / `当前批量最优 ★` / `放量全钢模`）；按成本占比 80/20 降序排列的 5 组制造单元（含原地工艺切换与「改设计可再省」徽章）。
   - **中栏（上 62% 纯净 5 色 3D 整机 + 下 30% 零遮挡放量拐点驾驶舱 + 底栏 `ReviewStrip`）**：上方 3D 整机实时响应批量/工艺变更按 5 色或成本热力重染；下方内嵌 `50 → 5,000 台` 三路线 TCO 拐点曲线（标出 `135 台` 与 `2,400 台` 拐点）与 3 项核心经营指标，0 遮挡 3D 主角。
   - **右栏（100% 纯粹 `Octos · 联动中` 对话）**：自然语言试算批量、预算与工艺切换，双向同步左栏分配表与中栏 3D/曲线。
3. **全局优化 MCP 接口扩展（43 → 45 工具）**：新增 `assembly_optimize_process_mix` 与 `assembly_evaluate_dfm_delta`，100% 基于任意载入装配体真实几何、定价与受力安全系数零硬编码实时计算。

---

## 十二、v2.2 全周期物理注塑与脱模力学仿真规范（ADR-19）

1. **注塑舞台 4 视图无缝整合（`LD-19` · 严格沿用方案 B 三栏解耦）**：`3 Adapt · 工艺改模` 下 `🟢 注塑` 顶栏模式切换升级为 **`倒模动画 | 改模仿真 | 充模与保压 | 冷却与翘曲`**，界面零暴露求解器术语（如 `chtMultiRegionFoam` / `CalculiX` / `BVH` 均译为「冷却水路与热节」「出模翘曲变形」「精确射线脱模与顶针防顶白」）。
2. **三项物理仿真核心视觉元素（`LD-19`）**：
   - **左栏（设计探索台 · 物理模流与脱模）**：内置 **50 种标准硬件塑料物性库选择器**（快速对比 `PC+ABS 345K / ABS 757 / PA66+30GF / PC 2407` 并展示缩水率、80°C 顶出屈服强度与料价）；三柱物理体检卡（保压与冷却周期 `42.0s → 31.0s`、出模翘曲 `0.82mm → 0.38mm`、射线零卡死 + 2 根顶针 `35 MPa → Ø8 20 MPa`）；5 项物理图层开关；
   - **中栏（纯净 3D 冷却水路 + 5× 翘曲热图 + 顶针应力舞台）**：真实 3D 冷却水路管（蓝进 `48°C` → 橙出 `56°C`）、5× 放大翘曲热图叠加紫色原廓虚线、8 根顶针绿/琥珀应力环、底部真实秒级完整周期时间轴（`01 充模 2.8s → 02 保压 8.5s → 03 冷却 26.2s → 04 顶出翘曲`，合计 `42.0 s`）与底栏唯一翡翠绿主 CTA；
   - **右栏（100% 纯粹 `Octos · 联动中` 对话）**：白话拆解热节、翘曲与顶白原因，支持一句话切换 50 种塑料牌号对比（如换 `PA66+30%GF` 预警浮纤与各向异性翘曲）。
3. **物理仿真 MCP 接口扩展（45 → 49 工具）**：新增 `mold_material_library`（50 牌号标准库）、`mold_bvh_undercut_ejection`（纯 Rust BVH 双向射线倒扣 + 包紧力/顶针应力）、`mold_openfoam_pack_cool`（原生 OpenFOAM 保压与三维冷却水路）、`mold_calculix_warpage`（原生 `CalculiX` 热-结构出模翘曲有限元）。

---

## 十三、v3.0 小白 4 问 6 维 MDO 工艺决策与第 5 工艺 `SLS/MJF` 规范（ADR-20 · `LD-20`）

1. **6 色制造工艺色标扩展**：在既有 5 色基础上新增 **`🩵 SLS/MJF 尼龙烧结` `#26d0ce`（青金松石色）**，与 🟢 注塑 (`#50c885`)、🔵 CNC (`#559aff`)、🟠 FDM (`#eb8a34`)、🟣 SLA (`#a478f2`)、⚪ 标准件 (`#8d94a6`) 保持 WCAG AA ≥ 4.8:1 高辨识区分。
2. **三栏布局（`LD-20` · 全行业通用，零机型硬编码）**：
   - **左栏（智能工艺决策台）**：顶部极简 **4 通用业务输入卡**（批量、通用工况模板：`承重悬臂 / 防摔外壳 / 旋转扭矩 / 精密固定`、外观等级、预算上限 + 可选锁定旧件 [全新默认 0 件]，`LD-20` 样例以 Adora Nano `200→2,000 台 / 1.0 kg / ≤¥1,750` 展示）→ 中部 **6 维多学科评分条与硬淘汰提示**（明示 FDM Z 轴折减与普通光敏树脂蠕变淘汰）→ 下部 6 色制造单元汇总（动态汇总导入装配体全量零件）；
   - **中栏**：Adora Nano 真实 28 件 6 色工艺整机渲染，青金松石色高亮新迁入 SLS/MJF PA12 的 6 件双臂与腕壳 + 极简气泡说明省费与防断收益；
   - **右栏**：100% 纯粹 `Octos · 联动中` 对话流，白话解释 6 维淘汰逻辑。

---

## 十四、v3.0 各向异性/抗蠕变受力 FEA 与反向壁厚求解规范（ADR-21 · `LD-21`）

1. **三栏布局（`LD-21`）**：
   - **左栏（力学与壁厚反算台）**：目标指标（`负载 1.0 kg`、`FoS ≥ 2.5×`、`末端下垂 ≤ 1.0 mm`）+ **4 工艺+材料反向壁厚结果卡**（🔵 CNC 6061 `1.8 mm · 38g · FoS 4.2× · ¥87 ✓` | 🩵 SLS PA12-GF `2.6 mm + 双筋 · 31g · FoS 2.8× · ¥36 ★ ✓` | 🟠 FDM PA12-CF `3.6 mm 卧放 · 44g · FoS 2.6× · ¥19 ✓` | 🟣 SLA `>5.0 mm 蠕变超标 1.85 mm ✗ 淘汰`），配底栏主 CTA「✓ 应用最优壁厚与加强筋」；
   - **中栏**：真实 `left_upper_arm` 3D 剖视对比舞台——半透红警示原 `1.6 mm` 薄壁断裂区，实心安全蓝/青实体展示反算后的 `2.6 mm` 外壁 + 2 条 `1.5 mm` 内部防缩痕加强筋，右上角配套同源物理模型驱动的**机械千分表下垂指针读数（`0.62 mm / 1.00 mm`）**与 FDM 卧放层向对比提示；
   - **右栏**：纯粹 `Octos` 对话拆解为何 FDM 竖放折减 58%、为何普通光敏树脂被长期蠕变一票否决。

---

## 十五、v3.0 装配基准锁（Datum Lock）与跨工艺公差自动偏置规范（ADR-22 · `LD-22`）

1. **三栏布局（`LD-22`）**：
   - **左栏（配合基准与公差偏置台）**：纯几何拓扑优先（从任意 `.stp/.stl` 自动提取同轴孔/止口/螺柱/卡扣，`.urdf` 仅作可选提示）生成的锁定装配基准 + 4 行跨工艺配对偏置表（`CNC↔注塑 +0.12 mm`、`CNC↔SLS +0.15 mm`、`FDM 内孔预扩 +0.20 mm`、`SLA 去攻丝→预埋螺母`）；
   - **中栏**：真实 Adora Nano 左肩多工艺交汇节点特写 3D 舞台——发光金环锁死 `D1/D2` 不可拔模基准面，发光青色双向尺寸箭头标注 `+0.15 mm` 装配间隙与铜螺母预埋座；
   - **右栏**：纯粹 `Octos` 对话，支持自然语言新增基准锁或调整紧配/滑配等级。

---

## 十六、v3.0 真实制造变形体 3D 物理试装仿真规范（ADR-23 · `LD-23`）

1. **三栏布局（`LD-23`）**：
   - **左栏（物理试装与良率体检台）**：3 层物理指标卡——① **变形体 3D 干涉审计**（`2 处装不进 -0.22mm/-0.14mm` + `1 处晃动 +0.62mm` → 一键修正 `0 干涉 ✓`）、② **1,000 次蒙特卡洛批量良率**（内嵌双峰正态对比曲线 `89.2% → 99.6% ✓ · Cpk 1.62`）、③ **真物理接触仿真**（卡扣插拔力 `18.4 N ✓`、全行程扫掠最小余量 `1.4 mm 零刮擦 ✓`、末端定位漂移 `0.31 mm ✓`）；
   - **中栏**：真实 Adora Nano 带 5× 翘曲注塑壳与公差变形臂的 3D 物理试装舞台——红光闪烁标记肩舱 `-0.22 mm` 干涉热区、绿色回转包络弧展示双臂极限角与拆装全路径逐帧零穿模校验、底部 4 步试装时间轴（`01 变形加载 → 02 静态干涉 → 03 卡扣压装 → 04 拆装扫掠`）；
   - **右栏**：纯粹 `Octos` 对话一键执行公差自动补偿并复跑 1,000 次良率验证。

---

## 十七、v3.0 真正可直发工厂的 5 工艺标准件与 2D 公差工程图交付规范（ADR-24 · `LD-24`）

1. **三栏布局（`LD-24`）**：
   - **左栏（工厂直发标准件签核台）**：顶部双徽章（`批量装配良率 99.6% ✓` · `5 类工厂直发就绪 ✓`）+ 5 工艺直发包清单（🟢 注塑 OCCT B-Rep `.step` + 中文模流 PDF；🔵 CNC `.step` + **自动 ISO 2D 工程公差图 PDF**；🩵 SLS PA12 整箱 `.3mf`；🟠 FDM 实机 `.gcode.3mf`；🟣 SLA `.ctb` / `.sl1s` + 支撑 `.stl`）+ 整机单台 `¥1,646` 终版采购账本；
   - **中栏（双联 3D + 2D 工程蓝图核验舞台）**：左半为最终定型 Adora Nano 6 色实装 3D，右半高清呈现**纸面印刷级 CNC 肩座 ISO 2D 三视图工程图（正视/俯视/A-A 剖视 + `Ø22.00 +0.021/-0.000`、`M3×0.5-6H ×4`、`Ra 1.6`、`6061-T6 喷砂阳极氧化` + 标准工程标题栏）**，顶部一键切换 **「A4 装配图册（含 4× 节点特写）」**，底栏唯一主 CTA「✓ 签核导出直发包」；
   - **右栏**：纯粹 `Octos` 对话一键校验全部 8 项出厂门禁并生成外发询价邮件/压缩包。
2. **生产级闭环 MCP 扩展（58 → 65 工具）与三类异构硬件盲测门禁**：新增 `mdo_recommend_process_mix`、`fea_size_wall_anisotropic`、`datum_lock_and_offset`、`assembly_verify_deformed_fit`、`assembly_monte_carlo_yield`、`assembly_simulate_contact_fit`、`drawing_export_iso_2d_pdf`；验收强制通过 ① Adora Nano 机器人 + ② 纯 `.step` 消费电子卡扣外壳（无 `.urdf`）+ ③ 纯机械多工艺轴承支架装配体（无 `.urdf`）三盲测闭环。
