# Solid Studio 假期自主研发与验收总计划（v2.2 → v2.5）

> 本页保留旧版计划。其中 `$DEST_HOME` 指当时目标机的主目录。当前开发和本地验证方式见[项目说明](../../README.md)。

> **编制时间**：2026-12-24  
> **当前基线**：`solid-studio v2.1.4`（Makepad Metal 3D 原生桌面端，零硬编码，含真逐层双模式 SLA、5 轴 CNC、注塑倒模/改模、FDM 挤丝真切片、TCO 全局成本分配、原生 Finder 文件/工程选择） + `solid-mcp v0.7.0`（45 工具，Rust 便携 arm64）  
> **硬件算力编排**：主控与全量集成/真机录屏在 **M3 Max**（`w4:p1` 引擎 + `w4:p2` Studio UI），分布式编译与并发仿真在 **5 机 DevHub**（`mb-m3-pro` + `ms001–ms004`，严格遵守 `ms001–003 <= 6c/10GB`、`ms004 <= 4c/6GB`、`NI=19`、`LTO=false`、`GPU=0`，零 Docker，零重型本地编译）  
> **用户核心约束**：Agent-First（Octos 联动）、消费级产品设计师 UX ≥ 95/100、零硬编码任何特定机型、零破坏 `.solidproj/project.json`

---

## 一、全产品 Gap 盘点（对照原始产品愿景）

| 优先级 | Gap 领域 | 当前基线现状 | 真实差距（Gap） | 目标版本 |
|---|---|---|---|---|
| **P0** | **1. 注塑物理深度（保压/冷却/翘曲/材料库）** | 2.5D 充模波前 + 倒模/改模动画 + 基础树脂 | 缺真实保压缩痕、OpenFOAM 3D 随形冷却温度场、CalculiX 5× 热力翘曲、BVH 双射线倒扣/顶白应力、50 种标准材料 PVT/Cross-WLF 库（`ADR-19`） | **v2.2** |
| **P0** | **2. 原生 STEP/B-Rep 载入与真几何改模** | Hub 仅直开 `.urdf`/`.stl`；改模以视觉动画与估算为主 | 无法直接点开 `.stp/.step`（如用户实盘底座/外罩 STEP）；改模未调用 M3 已装的 **OCCT** 真改 B-Rep 拔模/圆角/抽壳/缩水并回写可开模 `.step` | **v2.3** |
| **P0** | **3. 结构力学 FEA 与负载强度对比** | 仅有解析强度倍数估算 | 3D 视口缺真实 Von Mises 应力/位移云图与断裂红区，无法在同一末端负载（如 1 kg）下直观对比 PLA / PA66+GF30 / 6061-T6 铝 CNC（解决 SO-100 易折断痛点） | **v2.3** |
| **P1** | **4. 完整下游标准件导出与交付闭环** | FDM 可出 `SBD1`/`.gcode`，其余以汇总包为主 | 缺：① 开模厂可直接对账的 DFM+模流+冷却翘曲中文报告 & 改模 `.step`；② 5 轴/3 轴 CNC `.nc` 刀路+工艺卡；③ SLA 带真实树状支撑合体 `.stl`+切片参数单；④ 不可分制造单元 Excel/CSV 采购 BOM；⑤ 打印机直连/虚拟队列回显 | **v2.4** |
| **P1** | **5. Octos 多步自主生成式设计闭环** | 单步工具调用 + 快捷指令回执 | 缺目标约束驱动的多步自主寻优（如「200 台压到 ¥1 万内且末端 1 kg 不断裂」→ 自动跑 FEA+TCO+改模并出 3 套对比方案）、镜头联动飞跃、以及多轮对话持久化（`chat_history.json`） | **v2.4** |
| **P1** | **6. 桌面端 UX 细节与工程全生命周期** | 左栏部件仅 4 槽；缺新建/另存为/关闭按钮；日志有 `widgets` 路径告警 | ① 左栏可滚动+搜索支持 130+ 部件装配体；② 顶栏/Hub 补齐「新建工程 / 另存为 / 关闭工程」；③ 嵌入全部 Makepad 静态资源消除路径报错；④ `3 Adapt` 支持「单件 / 不可分整组」切换 | **v2.2 / v2.4** |
| **P2** | **7. 全链路真机验收与 ≥5 分钟中文演示视频** | 已有多张单点截图 | 缺覆盖全流程的 **≥5 分钟真机实拍中文配音 Walkthrough 视频**，及全自动黑盒回归套件（含多款非 Adora 模型零硬编码回归） | **v2.5** |

---

## 二、分阶段自主执行计划（M3 + 5 机 DevHub 并行推进）

### Phase 1：`v2.2` — 注塑物理深度引擎与「冷却翘曲」第 4 舞台（`ADR-19 / LD-19`）
- **引擎侧（`w4:p1` · `solid-mcp v0.8.0`：45 → 49 工具）**：
  1. 在 M3 Max 原生安装 `gmsh` + `calculix-ccx`（仅 M3，不碰 `ms001–ms004`），复用 M3 已装 `openfoam`；
  2. 新增 4 个 MCP 工具：
     - `mold_material_library`：50 种真实工程塑料（ABS / PC / PC-ABS / PA66+GF30 / POM / PP / TPU / PEEK / 韧性光敏树脂等）完整 Cross-WLF 黏度 + Tait PVT + 热导率/收缩率/模温/料温参数；
     - `mold_simulate_packing_cooling`：双层物理——前台纯 Rust 1–2s 实时估算保压缩痕 + 冷却时间，后台异步封装原生 **OpenFOAM `chtMultiRegionFoam`** 计算 3D 随形水路 vs 直钻水路真实模壁温度场（°C）；
     - `mold_simulate_warpage_fea`：封装原生 **CalculiX `ccx`**（零 Docker，无解算器时自动平滑降级纯 Rust 热弹性 FEM）输出 5× 放大翘曲位移场（mm）、平面度超差告警与建议反变形补偿；
     - `mold_verify_undercut_ejector`：纯 Rust BVH 双向开模射线精确计算倒扣投影面积 + 顶针排布与顶白应力（MPa）核验；
  3. 全量 `cargo test` + 多模型黑盒 JSON-RPC 验收。
- **桌面端（`w4:p2` · `solid-studio v2.2`）**：
  1. `3 Adapt · 注塑` 新增第 4 个子舞台 **`冷却翘曲`**（严格按已过 99/100 审稿的 `LD-19`：透明模仁内嵌蓝→红随形水路管道、5× 翘曲位移对比原件幽灵、顶针顶白告警、50 种材料一键切换器）；
  2. 左栏部件列表升级为**可滚动容器 + 快速过滤**（彻底解决 28 件 / 131 件装配体只显示 4 件的问题）；
  3. 消除 `makepad_widgets` 残余资源路径错误日志。
- **验收门禁**：单测全过、`0` clippy、`0` 硬编码、Retina 实拍 `冷却翘曲` 舞台 + 50 材料切换 + 131 件滚动列表全部目视通过。

---

### Phase 2：`v2.3` — 原生 STEP 载入、OCCT 真 B-Rep 改模 & 结构受力 FEA 舞台
- **引擎侧（`w4:p1` · `solid-mcp v0.9.0`：49 → 53 工具）**：
  1. 接入 M3 已装 **OpenCASCADE（OCCT）** 原生 C++/CLI 桥接（纯本地 arm64，零 Docker）：
     - `cad_import_step`：把任意 `.stp/.step` 真实 B-Rep 装配体直接解析为多部件 `AssemblyGraph` + 高质量 `.meshbin`（支持用户微信目录里的 `机械臂底座塑胶3D-1202.stp`、`dz-gdb_2026-12-4.stp`、`jxbdz-wk-a_2026-12-4.stp`）；
     - `cad_apply_dfm_brep`：对真实 STEP/B-Rep 执行**可开模改模**（拔模斜度、圆角 R2.5、薄壁抽壳、缩水率补偿、CNC 内角扩角 R3.0），导出真实改模后 `.step` + `.stl` 并返回几何差异报告；
  2. 结构受力 FEA（`fea_analyze_load` + `fea_compare_materials`）：
     - 基于原生 `gmsh` + `CalculiX`（并带纯 Rust 四面体/壳体快速 FEA 秒级预估），在用户指定末端负载（如 `500g / 1kg / 2kg`）下输出 Von Mises 应力云图、最大位移（mm）与安全系数 FoS，对比 PLA / PA66+GF30 / 6061-T6 铝 CNC。
- **桌面端（`w4:p2` · `solid-studio v2.3`）**：
  1. Hub 与原生 Finder 选择器全面支持 **`.stp / .step` 一键直开**（后台异步 OCCT 网格化，UI 零阻塞）；
  2. `1 Import` 与 `3 Adapt` 新增 **「受力热图」视图模式**（在 3D 视口直接看红色应力集中断裂风险区 + 安全系数标注 + 一键「强化为 6061 铝 CNC / PA66+GF30」）；
  3. `3 Adapt · 改模仿真` 接通真 OCCT 改模导出，点击「✓ 定型并回写整机」时真实落盘改模后 `.step` / `.stl` 到工程目录 `03_adapt/`。
- **验收门禁**：拿用户真实 `.stp` 文件 + `adora_nano.urdf` + `so101_new_calib.urdf` 三套模型做端到端真机验收，验证导出 `.step` 可被 OCCT 重新无损读回（实体闭合、体积偏差合理）。

---

### Phase 3：`v2.4` — 完整标准交付件引擎、Octos 多步自主寻优 & 工程全生命周期
- **引擎侧（`w4:p1` · `solid-mcp v1.0.0`）**：
  1. **四工艺标准交付包全打通**（全部按不可分制造单元归档至 `<proj>.solidproj/04_ship/`）：
     - 🟠 **FDM**：实机 `.gcode` + `SBD1` 切片 + 打印机下发任务队列（支持 Bambu/Klipper/虚拟打印机状态回显）；
     - 🟢 **注塑开模**：改模后 `.step` + 中文 DFM/模流/冷却翘曲报告（`.md` + `.html` 可打印 PDF，含图与分模线/滑块清单）；
     - 🔵 **CNC 机加**：改模扩角 `.step` + 标准 ISO G-code `.nc` 刀路 + 5 轴/3 轴加工工艺卡与公差表；
     - 🟣 **光敏 SLA**：带真实网格贴合树状支撑的合体 `.stl` + 排液孔标注 + 逐层切片曝光参数表（MSLA / 激光双规格）；
     - 📊 **整机采购账本**：按不可分单元汇总的 `.csv` / `.xlsx` 采购 BOM 与多批量（50/200/1k/5k）分工艺报价表；
  2. **Octos 多步目标驱动寻优引擎**：支持复杂自然语言目标（成本上限 + 负载安全系数 + 锁定底座不改），自主编排 FEA → TCO → 改模工具链，产出 3 套带定量依据的候选总成方案。
- **桌面端（`w4:p2` · `solid-studio v2.4`）**：
  1. 顶栏与 Hub 补齐工程生命周期：**新建工程（任意 URDF/STEP/STL） / 保存 / 另存为 / 关闭工程**，以及多轮对话持久化 `chat_history.json`（绝不修改 `project.json`）；
  2. `3 Adapt` 支持 **单件 / 不可分整组** 视角切换；
  3. `4 Ship · 交付` 升级为完整交付验收台：一键生成全套标准件、逐件预览导出清单、内置模拟/真实 3D 打印机发送进度面板；
  4. Octos 对话触发镜头平滑聚焦到对应问题部件 + 方案卡片一键应用。
- **验收门禁**：所有导出文件（`.step` / `.stl` / `.gcode` / `.nc` / `.csv` / DFM HTML 报告）逐一用独立脚本校验语法与非空内容；`AdoraNano_SO102.solidproj/project.json` SHA-256 全程零改动。

---

### Phase 4：`v2.5` — 全量回归 QA & ≥5 分钟真机中文配音 Walkthrough 演示视频
- **黑盒自动化回归**：
  - 分别在 `adora_nano.urdf`、`so101_new_calib.urdf`、`open_duck_mini_v2.urdf`、以及真实 `.stp` 底座文件上跑完整 `1 Import → 2 Allocate → 3 Adapt (FDM/Mold/CNC/SLA/FEA) → 4 Ship` 全链路自动化交互测试；
  - 零硬编码扫描、零 `clippy` 警告、零日志 Error、全便携 `otool -L` 校验。
- **真机实拍 ≥5 分钟中文配音 Walkthrough 视频**：
  - 在 M3 Max 原生 Retina 窗口通过 `makepad-remote` 真实点击驱动全流程（非 PPT、非假动画），录制 H.264 高清视频并合成自然中文旁白（时长 ≥ 5 分钟），保存到 `out/walkthrough/solid_studio_v2_5_walkthrough_zh.mp4` 并同步到本机；
  - **严格修复原则**：录屏与逐帧回放中发现的任何卡顿、裁切、重叠、计算偏差或按钮异常，全部原地修复、重编并重录，直至 100% 流畅无瑕。
- **同步与交付**：
  - 所有便携二进制（`solid-studio`、`solid-mcp`、`solid-gen`）、Octos Skill、验收报告、截图与最终中文视频全部 `rsync` 同步到 `$DEST_HOME/home/solidworks/`，并在 `out/VACATION_DELIVERY_REPORT.md` 留下清晰汇总供度假归来一键检阅。

---

## 三、每阶段固定验收门禁（绝不跳步）

1. **零硬编码门禁**：`apps/solid_studio/src/` 内禁止出现任何特定产品名或硬编码物理常量；
2. **代码质量门禁**：`cargo test` 100% 通过 + `cargo clippy -- -D warnings` 0 警告；
3. **跨机便携门禁**：`otool -L` 仅依赖 macOS 系统框架，在 `$DEST_HOME` 本机路径直接免编译运行；
4. **工程无损门禁**：绝不覆盖或破坏任何已有 `.solidproj/project.json`；
5. **真机目视门禁**：每个新增舞台/交互必须在真实 Metal 窗口截屏并逐帧目视核验；
6. **算力红线门禁**：`ms001–ms003 <= 6c/10GB`、`ms004 <= 4c/6GB`、`NI=19`、`LTO=false`、`GPU=0`，绝不干扰线上推理服务。
