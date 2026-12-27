# Mission D.2 — `sw-ui` v1.1: Native Makepad Semantic Zoom + Per-Level Full-Screen (ADR-09) & L3 Interactive Moldflow (ADR-10)

> **Execution Topology**: Runs natively on M3 Max (`mb-m3-pro`, `/Users/yuechen/devhub/tree/apps/solid_studio/`), using M3 Metal GPU for real desktop screenshots & E2E verification, and **all 4 Mac Studios (`ms001`–`ms004`)** via `devhub job submit --batch` for parallel CPU tests / clippy / release checks (`NI=19`, `LTO=false`, `slots.gpu=0`, `ms004 <= 4 cores / 6 GB RAM`).
> **Authoritative Approved Visual Targets (already synced on M3)**:
> - [LD-09_semantic_zoom_explore.png](/Users/yuechen/solidworks/docs/ux/ld/LD-09_semantic_zoom_explore.png) (**98/100 PASS**)
> - [LD-09B_zoom_l0_to_l3_flow.png](/Users/yuechen/solidworks/docs/ux/ld/LD-09B_zoom_l0_to_l3_flow.png) (**97/100 PASS**)
> - [LD-10_moldflow_l3_analysis.png](/Users/yuechen/solidworks/docs/ux/ld/LD-10_moldflow_l3_analysis.png) (**99/100 PASS**)
> - [PRD_AND_ADR.md](/Users/yuechen/solidworks/docs/product/PRD_AND_ADR.md) (`R9.1–R9.4`, `ADR-09`, `R10.1–R10.3`, `ADR-10`)
> - [HD_DESIGN_SPEC.md](/Users/yuechen/solidworks/docs/ux/HD_DESIGN_SPEC.md) (Section III & IV v1.1)

---

## Assets Already Copied to `apps/solid_studio/resources/`
Verify & embed via `crate_resource("self://resources/...")`:
- `adora_real_zoom_l1_arm.png` (L1 Left Arm Module w/ 2-pass silky frosted Adora Nano ghost)
- `adora_real_zoom_l2_shoulder.png` (L2 Left Shoulder Sub-assembly w/ Z-masked Emerald flange)
- `adora_real_zoom_l3_part.png` (L3 Isolated CNC 6061 Upper Arm w/ dual Emerald bearing seats)
- `adora_real_moldflow_m02_fill.png` (L3 Pure M02 Shell `617×381×194 mm` 4-gate fill-front contours)

---

## Deliverable 1: ADR-09 Multi-Level Semantic Zoom (`L0 → L1 → L2 → L3`) + Per-Level Full-Screen (`R9.4`)
1. **Multi-Level Zoom Overview (`LD-09B` · 97/100 target)**:
   - Accessible in `2 Explore · 权衡` via a clean sub-tab (`多方案权衡` | `多层级缩放总览`).
   - 4 strictly horizontally aligned columns (`L0 整机` / `L1 左机械臂组件` / `L2 左肩关节总成 [聚焦]` / `L3 肩部强化大臂连杆`), each rendering its real Adora Nano image, 3 clickable option rows, green frozen-interface bar, and upward roll-up metric.
   - Exact single-source arithmetic bridge at bottom (`L3 ¥74 → +肩座 ¥74 → L2 单肩 ¥148 → ×2+肘腕 ¥164 → L1 金属组 ¥460 → +大壳/打印/螺母 ¥1,220 → L0 整机 ¥1,680 · 1.9 mm`).
   - Single emerald Primary CTA in top-right: **`进入 L2 部件实操 →`** (and clicking ANY of the 4 cards jumps straight into that level!).
2. **Live Drill-Down Exploration (`LD-09` · 98/100 target)**:
   - Inside `Explore`, clicking any zoom level (`L0` / `L1` / `L2` / `L3`) dynamically switches:
     - Top-left floating **Semantic Zoom Breadcrumb** (`L0 整机 › L1 左机械臂 › L2 左肩关节总成 › L3 下钻单零件`)
     - Top-right quiet HUD pills: `幽灵上下文 15%` toggle, distinct `↖ 返回上一级 (Esc)`, and **`⛶ 全屏 (F)`**
     - Bottom-left sleek **4-Tier Visual Zoom Filmstrip** (`L0`, `L1`, `L2`, `L3` live clickable thumbnails!)
     - Left panel content dynamically adapts per level! At `L2`: unified borderless scope header (`左肩关节总成 (STS3250)` + `双臂对称联动` + `已锁死底座 4 孔法兰`), custom 2D **Local Pareto Chart** (`安全达标线 ≥ 2.0×`), and 3 clickable variant cards (`V1 ¥148/侧 3.1× → ¥1,680`, `V2 ¥265/侧 3.6× → ¥1,914 (+¥234)`, `V3 ¥54/侧 1.6× 未达安全线 → ¥1,492 (-¥188)`). At `L1` & `L3`: switches to L1 arm variants (`¥460 / ¥1,230 / ¥310`) and L3 single-part CNC variants (`P1 ¥74 / P2 ¥98 / P3 ¥62`).
     - Stage `ReviewStrip` with `↘ 下钻 L3 单零件` + single Emerald CTA `✓ 采纳并向上汇算` (applying V1/V2/V3 live updates the whole-robot TCO across Explore/BOM/Ship!).
3. **Per-Level Full-Screen Immersion (`R9.4` — User Explicitly Approved & Requested!)**:
   - **Every level (`L0`, `L1`, `L2`, `L3`, AND `Moldflow`) supports full-screen focused presentation!**
   - Pressing keyboard **`F`** OR clicking **`⛶ 全屏 (F)`** hides both left & right dock panels so the 3D stage expands to **100% full window width**, while preserving the floating Semantic Zoom Breadcrumb (`L0 › L1 › L2 › L3`), `退出全屏 (F)` pill, bottom zoom filmstrip (or moldflow playback bar), and compact `ReviewStrip`.
   - Clicking `L0` / `L1` / `L2` / `L3` inside Full-Screen mode switches levels directly in Full-Screen without exiting!

---

## Deliverable 2: ADR-10 L3 Interactive Injection Moldflow Workspace (`LD-10` · 99/100 target)
Add a 3rd sub-tab **`模流分析`** inside `3 Tune · 工艺` (`DFM 体检` | `工艺与成本 BOM` | `模流分析`):
1. **Left Panel (`382px`, calm airy Makepad Fab panel)**:
   - Unified part + resin header: `M02 主体底壳` + `奇美 PC+ABS PC-345K` pill + `🔒 外观零改动 · 617×381×194 mm · OCCT + 双层模流后端`.
   - Custom Retina 2D **`ClampingForceChart`** (`DrawVector` + `DrawText` in `src/charts.rs`):
     - Strict linear Y-axis `0 / 210T / 420T`, X-axis `0s / 1.8s / 3.6s` (WCAG AA `≥ 5.5:1`)
     - Warm champagne dashed line **`7075 铝模安全上限 ≤ 320T`**
     - Dashed coral-red baseline **`原厂 3 点冷流道 402T`**
     - Solid emerald hero curve **`G1 4 点热流道 285T`** sitting cleanly below `320T` (highlights dynamically when switching `G1 / G2 / G0`!)
   - 3 clickable Gate Variant cards matching `LD-10`:
     - **`G1 · 4 点平衡热流道` (`推荐`)**: `285T` / `周期 38s` / `242°C 零降解 · 铝模 3.5k 次 · -¥14`
     - **`G2 · 2 点热流道顺序阀`**: `318T` / `周期 44s` / `248°C 达标 · 铝模 3.1k 次 · -¥9`
     - **`G0 · 原厂 3 点冷流道` (`3 项红灯`)**: `402T` / `周期 105s` / `312°C 降解 · 需 650T 机台 · 冷却慢 2.8×`
   - Bottom hint: `4 节点并发精算 (Cross-WLF + Tait PVT) · M02 件费 ¥68 → ¥54（整机 ¥1,680 → ¥1,666）`
2. **Right 3D Stage (`≥ 64%` width, or `100%` in Full-Screen!)**:
   - Real `adora_real_moldflow_m02_fill.png` background
   - Top-left 4-level breadcrumb (`L0 整机 › L1 外观壳组 › L2 底壳总成 › L3 M02 主体底壳`)
   - Top-right Moldflow Field Switcher (`充填时间 | 压力 | 熔接线 | 困气`) + **`⛶ 全屏 (F)`**
   - Custom vector overlay (`StageOverlay` in `src/charts.rs`):
     - 4 high-contrast **obsidian (`#16161a`) + `2px` white ring numbered Gate Pins `1` `2` `3` `4`**
     - 2 dark-halo precision callout cards (`翼舱与格栅 · 14 处排气已标定` & `前脸外观面 · 零熔接线（内进胶）` anchored cleanly on the A-class front pillar far from Gate `1`!)
   - Bottom-left sleek vertical `充填 (s)` gradient legend (`2.4 → 0.0`) with integrated `① 4 进胶点` key
   - Bottom-center interactive **`▶ 充填动画`** playback scrubber (`0.0s → 2.4s · 100%`, clicking toggles live scrub animation or steps progress!)
   - Bottom `ReviewStrip`: **`导出模厂浇口卡`** (invokes `solid-gen moldflow` / writes report) + single Emerald Primary CTA **`✓ 采纳并回写铝模账本`** (live updates BOM M02 piece cost `¥68 → ¥54` and whole-robot TCO `¥1,680 → ¥1,666` across `Tune BOM`, `Ship`, and `StatusBar`!).

---

## Deliverable 3: CLI Presets, Tests, 4-Node DevHub Check & Live M3 GPU Screenshots
1. Add deterministic CLI flags: `--stage zoom_overview|zoom_l2|zoom_l2_fs|zoom_l3|moldflow|moldflow_fs` (keeping all existing v1.0 presets working!).
2. Expand Rust unit tests in `src/state.rs` (verifying L0–L3 zoom transitions, per-level fullscreen toggle at all 4 levels, L2 double-arm bubble-up math `¥1,680 / ¥1,914 / ¥1,492`, and Moldflow `G1` live write-back `¥68 → ¥54` / `¥1,680 → ¥1,666`).
3. Run 4-node Makepad DevHub parallel batch across **`ms001–ms004`** (`test`, `clippy --no-deps --all-targets -- -D warnings`, `check --release`, `test --nocapture`) with exact RAM/CPU/0-GPU guardrails.
4. Render & visually inspect **6 new live M3 Metal GPU Retina 2x screenshots** via `./target/release/solid-studio --remote` + `makepad-remote grab`:
   - `~/solidworks/out/screenshots/07_zoom_overview.png` (`LD-09B`)
   - `~/solidworks/out/screenshots/08_zoom_l2.png` (`LD-09`)
   - `~/solidworks/out/screenshots/09_zoom_l2_fullscreen.png` (`R9.4` Full-Screen L2!)
   - `~/solidworks/out/screenshots/10_zoom_l3.png` (`L3` Isolated CNC Part!)
   - `~/solidworks/out/screenshots/11_moldflow_m02.png` (`LD-10`)
   - `~/solidworks/out/screenshots/12_moldflow_fullscreen.png` (`R9.4` Full-Screen L3 Moldflow + live G1 adoption `¥1,666`!)
   Visually inspect EVERY screenshot via `read_file` to verify **ZERO CJK tofu, ZERO clipping, ZERO layout defects**.
5. Sync updated source cleanly to `~/solidworks/studio/` (excluding `target/`) and write your final verified report to **`/Users/yuechen/solidworks/out/UI_V1_1_REPORT.md`**.
