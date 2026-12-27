# Maker Generative Design Studio — Low-Fi UX Mockup & Component Spec (v0.1 PM Review)

**定位**：面向创客与产品经理的 **Agent-First Generative Design 工作台**（Octos 主导生成与自愈迭代，Makepad 呈现 3D 导演台）。  
**1 号锚点案例**：**Adora Nano 双臂机器人升级**（原底座 460 mm 安装位不可改 + **保持现有工业外观不重做造型** + 换 STS3250 舵机 + 保持加长臂长 + 移植 SO-ARM102 强化结构达 ≥300 g 负载 + **首批 200 台 / 放量 1k–5k 台** 多工艺混搭降本：3D打印 / CNC / 铝模 / 钢模）。

---

## 1. 设计原则（严格对齐 Makepad Fab 现有大组件，不另造冲突控件）

1. **沿用 Makepad Fab 原生骨架**（零异构 Ribbon 堆砌，保持 ≥65%~75% 有效视口与清晰 Dock 层次）：
   - 顶栏：**`FabTopBar`**（原生窗口标题栏集成菜单 + 文档状态 + **Gates 胶囊** + **`FabJobStrip`** 后台进度 + **`FabWorkspaceTabs`** 工作区切换 + **Octos AI 栏开关** + 主操作按钮 **`Deliver`**）。
   - 主体：**`AreaTree` + `FabPanelTab` (`28px`) + `FabAreaNotches`（分屏角标）** 组成的多区 Dock，支持 Octos 通过 `workspace_edit` 弹出**临时检视布局**（`TempTab`，看完一键 `Back ×` 复原）。
   - 3D 核心：**`Stage`**（顶部悬浮 **`FabSegmentTab` 渲染模式切换**：`Model | Zones | Force | DFM | Slice` + 左侧 `32×32` 极简 `StripAct` 工具条 + 底部左下 ViewCube + 3D 点击悬浮 **`ai_prompt`** 气泡 + 方案对比悬浮 **`ReviewStrip`**）。
   - 右栏：**`Editor::Ai`**（内置 **Octos Copilot**，对话流 + 结构化方案/降本对比卡 + 带 3D 语义拾取 `@shoulder_root` 的输入框）。
   - 底栏：**`FabStatusBar` (`24px`)**（左侧提示/告警 + 中间实时任务 + 右侧当前批量 `N=200台` 与整机 TCO 汇总）。
2. **融合 Adobe HMIx + Autodesk Dream Lens / Generative UX 精髓，但全部装进 Fab 控件里**：
   - **空间三色约束（Setup）**：用 🟩 `Preserve`（死守不可改，如原底座 460 mm 孔位）/ 🟥 `Obstacle`（避让区，如前壳+云台）/ 🟦 `Design Space`（生成区）替代传统 CAD 草图菜单。
   - **Pareto 散点 + 变体画廊（Explore）**：用 X=单台综合成本、Y=满伸展挠度/安全系数 的交互散点 + 批量滑块 + 变体卡（支持 `Ghost Diff` 与 `Generate Similar`）替代手工改参数试错。
   - **白话 DFM 与一键自愈（Process & TCO）**：点击红区直接由 Octos 给出“改模省费 vs 保留外观”的商业取舍卡片，不让创客背诵注塑/CNC 专业术语。

---

## 2. 4 个核心工作区（Low-Fi Wireframes）

| 序号 | 工作区（`FabWorkspaceTabs`） | 核心任务 | Low-Fi 线框图 |
|---|---|---|---|
| **W1** | **`Setup`（约束与移植界定）** | 导入旧臂/底座/SO-102、标三色空间、锁硬 Spec 与目标工艺池 | [01_setup_constraints.png](lowfi/01_setup_constraints.png) |
| **W2** | **`Explore`（多方案 Pareto 探索）** | 拖动批量滑块，在 Pareto 散点与方案卡中对比刚度/成本/外观，Ghost 对比 | [02_explore_tradeoff.png](lowfi/02_explore_tradeoff.png) |
| **W3** | **`Process & DFM`（受力 + 4 工艺 + 排模降本）** | 看应力/拔模/行位/CNC盲区热力图，点红区由 Octos 自动修复，混搭调整整机 BOM 工艺（打印/CNC/铝模/钢模） | [03_process_dfm_tco.png](lowfi/03_process_dfm_tco.png) |
| **W4** | **`Deliver`（下游制造交付包）** | 校验 8-Gate 签核，按 4 大工艺一键导出工厂可直接下单的标准文件包 + BOM/排模表 + URDF | [04_deliver_pack.png](lowfi/04_deliver_pack.png) |

---

## 3. 与 `makepad/apps/fab` 大组件 1-to-1 复用映射

| 本产品区域 / 面板 | 直接复用的 `makepad/apps/fab` 大组件 | 改造/新增内容（最小增量） |
|---|---|---|
| 顶部标题栏 + 门禁胶囊 + 任务条 | `FabTopBar` + `FabJobStrip` + `FabWorkspaceTabs` + `requirements_panel` 胶囊 | 把 `Print` 按钮替换为 `Deliver`；Requirements 胶囊显示 `7/8 Gates` |
| 主体分屏与临时检视布局 | `AreaTree` + `FabPanelTab` + `FabAreaNotches` + `TempTab` | 预设 4 个默认工作区：`Setup` / `Explore` / `Process` / `Deliver` |
| 3D 视口 + 悬浮工具条 + 悬浮提问 | `Stage` + `StripAct` + `FabSegmentTab` + `view_pie` + `tools/ai_prompt` | 裁剪传统草图/涂装工具，只留 7 个创客工具；Mode 增加 `Zones` 与 `DFM` |
| 方案对比条 & Ghost 叠层 | `ReviewStrip` + `GhostBody`（`fab/shell` 已有） | 绑定多方案切换、对比原 10-31 臂、`Branch / Generate Similar` |
| 右侧 Octos 协作栏 | `Editor::Ai` (`ai_panel.rs`) | 底层对话引擎替换为 **Octos**；卡片扩展“成本/刚度 Delta + 一键应用” |
| 约束与受力分析折叠栏 | `AnalysisPanel` (`PropSection` 折叠) + `Force` + `Strength` + `ChecksPanel` | `ChecksPanel` 从电子 ERC/DRC 改为 **4 工艺 DFM 列表**（点击聚焦 3D 红区） |
| 整机混搭工艺 BOM 与排模表 | `BomPanel` (`bom_panel.rs`) | 扩展工艺下拉列（`FDM/SLA/CNC/铝模/钢模`）、热熔螺母列、模具套数/寿命/单台 TCO 汇总 |
| **新增 Editor 1：`Editor::Explore`** | 基于 Fab Dock `Editor` 模板 + `fab.color_*` 令牌 | Pareto 散点图 + 目标批量滑块 `N` + Filter Chips + Variant 缩略图网格 |
| **新增 Editor 2：`Editor::Deliver`** | 基于 Fab Dock `Editor` 模板 | 4 工艺交付桶（FDM/SLA, CNC, 铝模/钢模, BOM+URDF）+ 文件预览 + 一键打包 |
| 底栏 | `FabStatusBar` (`24px`) | 右侧固定展示 `N=200台 · 单台TCO · 开模套数 · 零件数` |

---

## 4. PM 评审确认点（通过后再进入 HD 细节设计）

请在查看 4 张 Low-Fi 线框图后确认以下 4 点：
1. **整体骨架**：用 **Fab 原生顶栏 + Dock 分屏 + 4 个工作区切换**（而非大块 Office Ribbon）是否符合你想要的“贴合 Makepad Fab 大组件风格 + 像 ROM Studio 一样视口优先”？
2. **4 个工作区拆分**：`Setup → Explore → Process & DFM → Deliver` 是否需要合并（例如把 `Setup` 和 `Process` 合并）或拆出独立的 `Assembly/URDF` 工作区？
3. **Explore 页主次**：左侧“Pareto 散点 + 方案卡”与中间“3D Ghost 对比”的比例（约 38% : 40% : 22% Octos）是否舒服，还是希望散点图放底部横条、把 3D 视口留更大？
4. **BOM/排模降本视图**：在 `Process & DFM` 里把 **BOM 混搭工艺与铝模/钢模成本表** 放在底部分屏随时联动调整批量 `N`，是否直观够用？
