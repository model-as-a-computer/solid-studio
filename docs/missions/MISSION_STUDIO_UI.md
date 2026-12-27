# Mission C.2 — Native Makepad Fab Studio Desktop App (`sw-ui`)

You are running directly on **M3 Max (`mb-m3-pro`)** inside `~/devhub/tree`. Execute end-to-end autonomously without asking questions.

## Hard Guardrails & 5-Machine Makepad DevHub Acceleration
1. **GPU & GUI testing strictly on M3 Max (`mb-m3-pro`)**: NEVER run GUI/Metal tests on `ms001`–`ms004`.
2. **Use Makepad DevHub (`ms001`–`ms004`) for CPU-only checks/tests (`devhub test --live` / `devhub job submit --batch`)** with strict caps (`--cores 6 --ram-gb 10` on `ms001`–`ms003`, `--cores 4 --ram-gb 6` on `ms004`, `CARGO_PROFILE_RELEASE_LTO=false`, `slots.gpu=0`) while M3 runs Metal UI builds and live desktop screenshot verification in parallel!
3. **Strict UX Fidelity**: Read `~/solidworks/docs/product/PRD_AND_ADR.md`, `~/solidworks/docs/ux/HD_DESIGN_SPEC.md`, and inspect the approved real-Adora-Nano LD designs (`~/solidworks/docs/ux/ld/LD-01_shell_architecture.png` through `LD-08_signoff_deliver_pack.png`).
3. **Reuse Makepad & Fab's native lightweight app pattern**: Inspect `~/devhub/tree/apps/settings/Cargo.toml`, `~/devhub/tree/apps/settings/src/`, and `~/devhub/tree/apps/apps/fab/controls/` first. Keep dependencies lean (`makepad-widgets`, `fab-controls`, `serde`, `serde_json` — do NOT pull in `fab/elec/*`!) so builds stay fast.
4. **CJK Font Hygiene (CRITICAL)**: Test CJK rendering early! If Makepad's default font lacks Chinese glyphs, configure macOS system CJK font (`PingFang SC` / `Hiragino Sans GB` / bundled CJK fallback) OR verify exact glyph rendering in a real screenshot on M3 so **ZERO tofu boxes** appear anywhere!

## Build Target: `~/devhub/tree/apps/solid_studio/` (registered in `~/devhub/tree/Cargo.toml`)
Build a **REAL, COMPILING, INTERACTIVE NATIVE MAKEPAD DESKTOP APPLICATION (`solid-studio`)** matching `LD-01` ~ `LD-08` & `HD_DESIGN_SPEC.md`:

1. **Resources**:
   - Copy the 5 real Adora Nano Metal WebGL2 renders from `~/solidworks/docs/ux/ld/assets/` (`adora_real_hero.png`, `adora_real_zones.png`, `adora_real_explore_ghost.png`, `adora_real_shoulder_closeup.png`, `adora_real_dfm_m02.png`) into `~/devhub/tree/apps/solid_studio/resources/` and load via `crate_resource("self://resources/...")`.
2. **Exact Makepad Fab Warm-Graphite Aesthetic**:
   - Container `#242427`, Panel `#2b2b2f`, TopBar/StatusBar `#303035`, Seamless 3D Stage `#303135`, Floating glass `#36363c`, Inset `#202024`, WCAG AA text (`#f3f4f6` / `#b5b8c4` / `#969aa8`), mechanical `5px`/`7px` radii, restrained semantic colors (`#559aff`, `#50c885`, `#e8af45`, `#ef6363`, `#b18cfa`, `#57c9d8`).
3. **Interactive UI Covering All 8 ADRs**:
   - **`FabTopBar` (`38px`)**: Brand + `Adora Nano / SO-102 强化升级` | Centered 4-Stage Switcher (`1 Brief · 意图`, `2 Explore · 权衡`, `3 Tune · 工艺`, `4 Ship · 交付`) with `Cmd+1..4` | Reactive Gates pill + Undo/Redo + Octos AI panel toggle + quiet `Deliver` button (neutral in stages 1–3, subtle emerald when 8/8 PASS).
   - **Stage 1 · `Brief` (`LD-01..03`)**:
     - Left dock tabs: `设计意图` (3 cards + 4 selectable process pills + primary `生成 4 套多工艺候选方案` CTA jumping to Explore) & `空间约束 Zones` (Preserve/Avoid/Grow switching Stage image to `adora_real_zones.png` + inline `@shoulder_mount` prompt popover!).
     - High-floating `FabProgressCard` (`旧机资产解析完成 · 4 / 4 已校验`, dismissible).
   - **Stage 2 · `Explore` (`LD-04..05`)**:
     - Left dock: **LIVE Batch Volume Switcher (`首批 200 | 1,000 | 2,000 | 5,000`)** dynamically recalculating all 4 candidate plans' TCO/stiffness/recommendation badge (`200 → ¥1,680`, `1k → ¥1,020`, `2k → ¥890`, `5k → ¥590`), live custom Makepad 2D Pareto scatter plot, and 4 clickable Variant cards.
     - Center Stage: `adora_real_explore_ghost.png` / `adora_real_hero.png` controlled by bottom **`ReviewStrip`** (`Ghost 已开启` toggle in lavender active styling, `退回`, `采纳此改动`) + **`TempTab`** toggle to `adora_real_shoulder_closeup.png` (`← 返回全局 | 临时检视 · 左肩强化提案 #4`).
   - **Stage 3 · `Tune` (`LD-06..07`)**:
     - Dual sub-tab: **`DFM 体检`** vs **`工艺与成本 BOM`**:
       - `DFM 体检`: `ChecksPanel` showing `需你拍板 (2 项)` (M02 底壳 + M04 云台壳 with **live inline `一键微调至 2.0°`** resolving M04 immediately!) + collapsible `静默通过校验 (16 项 PASS)`. Right Stage shows `adora_real_dfm_m02.png` + **live floating M02 Decision Card** toggling `7075 铝模仁 + 钢制行位镶件` (`省模费 ¥4.5 万`) vs `718H 永久钢模` and updating BOM live!
       - `工艺与成本 BOM`: 3 live Hero KPI tiles (`¥1,680 / 台`, `3 套 · ¥15.9 万`, `96 颗热熔螺母`), live custom Makepad 2D `200 → 5,000` cost ramp curve, and 3-grouped 6-column BOM table (`外观大壳 ¥937` / `高受力金属件 ¥460` / `内部免模支架与标准件 ¥283` = exact `¥1,680`) with clickable process dropdown pills that live-recalculate TCO & mold count!
   - **Stage 4 · `Ship` (`LD-08`)**:
     - Top 8-Gate Sign-off Ribbon (`G1..G8` live synced with M02/M04/BOM state).
     - Left 4 clickable Delivery Buckets (`01 3D 打印`, `02 CNC 金属`, `03 注塑铝钢模`, `04 采购 BOM 与 URDF`) updating Right Preview + 3D thumbnail.
     - Bottom **`一键导出下游制造包 (.zip)`** invoking `~/solidworks/engine/target/release/solid-gen deliver --out ~/solidworks/out/adora_nano_delivery_pack` (with clean built-in fallback if engine isn't built yet) and displaying real verified export confirmation in UI & status bar!
   - **Docked `Octos` AI Side Panel (`FabAiPanel`)**:
     - `Follow` toggle, conversation transcript + embedded KPI cards, actionable quick chips (`进入意图确认`, `切换到 2000 台`, `一键修复 M04`, `导出交付包`), and live `TextInput` composer!
   - **CLI Screenshot / Stage Flag**:
     - Support `--stage brief|zones|explore|closeup|tune_dfm|tune_bom|ship` and `--ai open|closed` so each screen can be launched deterministically for real visual verification!

## Build, Test & Real Screenshot Verification on M3
1. Compile cleanly on M3 (`CARGO_PROFILE_RELEASE_LTO=false cargo build -p solid-studio -j 10`).
2. Write and run `cargo test -p solid-studio` verifying state transitions (batch `200 → 5000`, M04 auto-fix → `8/8 Gates PASS`, M02 toggle, BOM process cycling & exact `¥1,680` reconciliation).
3. Launch the **real native Makepad macOS app on M3 GPU**, capture real window screenshots of all key stages (`01_brief.png`, `02_zones.png`, `03_explore.png`, `04_tune_dfm.png`, `05_tune_bom.png`, `06_ship.png`) into `~/solidworks/out/screenshots/`, and **visually inspect EVERY screenshot with `read_file`** to confirm zero CJK tofu, zero overlap, and authentic Makepad Fab dark-graphite craft! Fix any visual defect found before finishing.
4. Sync source (`~/devhub/tree/apps/solid_studio/` excluding `target/`) to `~/solidworks/studio/` and write a crisp verified report to `~/solidworks/out/UI_REPORT.md`.
