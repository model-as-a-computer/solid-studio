# Mission F.2 — `sw-ui` v1.3: Native Makepad Metal Interactive 3D Viewport, Real 3D VOF Playback & Always-On Agent-First Octos Chat Panel (ADR-12 & ADR-13)

> **Execution Topology**: Runs in `/Users/yuechen/devhub/tree/apps/solid_studio/` on **M3 Max (`mb-m3-pro`)** for Metal GPU rendering/live E2E, with 4-node CPU parallel tests/clippy/check fanned out across **`ms001`–`ms004`** via `devhub job submit --batch`.
> **Authoritative Specs & Pixel-Exact Visual References (synced on M3)**:
> - `/Users/yuechen/solidworks/docs/product/PRD_AND_ADR.md` (`R12.1–R12.4`, `R13.1–R13.3`, `ADR-12`, `ADR-13`)
> - `/Users/yuechen/solidworks/docs/ux/HD_DESIGN_SPEC.md` (Section VI v1.3)
> - `/Users/yuechen/solidworks/docs/ux/ld/LD-12_interactive_3d_viewport.png` (**98/100** — Agent-First 3D Viewport + Always-On Octos Chat!)
> - `/Users/yuechen/solidworks/docs/ux/ld/LD-13_native_3d_moldflow_playback.png` (**99/100** — Native 3D VOF Playback + Embedded 3-Way Reconciliation in Octos Chat!)

---

## Mandatory Guardrails (5-Machine DevHub Fleet)
- **`ms001`–`ms003`**: `--cores 6 --ram-gb 10`, `nice -n 19`, `CARGO_PROFILE_RELEASE_LTO=false`, `slots.gpu=0`.
- **`ms004` (elastic Qwen4 co-host)**: `--cores 4 --ram-gb 6`, `nice -n 19`, `CARGO_PROFILE_RELEASE_LTO=false`, `slots.gpu=0`.
- All Metal GPU launches, `makepad-remote` interactions, and Retina screenshot captures run **exclusively on M3 Max**.
- Keep zero external crate additions (pure Rust + existing Makepad workspace crates only!).

---

## Deliverable 1: Real Native Makepad Metal 3D Viewport Widget (`src/viewport3d.rs`)
Study `/Users/yuechen/devhub/tree/examples/hello_3d/src/main.rs` and implement a genuine, smooth 60fps native Makepad Metal 3D CAD/Moldflow viewport (`SolidViewport3D`) inside `apps/solid_studio/`:

1. **Real 30,082-Triangle Pure M02 Shell Loading (No Fake Cubes/Quads!)**:
   - Load `/Users/yuechen/solidworks/out/moldflow_3d/m02_pure_shell.meshbin` (or directly parse `/Users/yuechen/solidworks/refs/adora-nano/adora_nano/meshes/visual/base_body.stl` and extract the `30,082`-tri M02 shell connected component if `.meshbin` isn't ready yet — support BOTH seamlessly so you never block on `sw-engine`!).
   - Also load `/Users/yuechen/solidworks/out/moldflow_3d/m02_g{0,1,2,3}_field.mfield` + `reconciliation_3d.json` when present on disk, with a deterministic pure-Rust real-geometry fallback computation on the exact 30,082-tri M02 mesh (`solve_fast_flow_vertices`) so dragging gates works live in `< 50 ms`!
2. **Custom Metal PBR + Section-Cut + VOF Wavefront Shader (`DrawSolidMesh`)**:
   - Per-vertex attributes: `pos (vec3)`, `normal (vec3)`, `fill_t (float)`, `temp_norm (float)`.
   - Real hardware `Depth` pass + `Mat4f` Orbit/Pan/Zoom camera supporting BOTH **Perspective (`透视`)** and **Orthographic (`正交`)** projection matrices!
   - **3-Light Studio PBR + Warm Graphite `#2f3034` Seamless Backdrop**.
   - **Real X/Y/Z Section Plane Cut (`u_cut_axis`, `u_cut_pos`)**:
     - Kept half: solid PBR + subtle interior warm-slate shading + **luminous warm-amber cutaway rim (`#f2c464`)** right along the slice plane exposing the real hollow M02 interior ribs & bosses!
     - Cut-away half: subtle translucent frosted-glass silhouette so the user keeps full 3D spatial context!
   - **4 Live Surface Display & Moldflow Field Modes**:
     - `实体模型` (architectural pearl-clay PBR)
     - `剖切 + 充模` (cutaway + live 4-gate iso-contour fill-time heatmap + glowing emerald ripple ring around actively moved Gate `②`)
     - `充模波前` (real 3D VOF mid-fill wave-front at `u_fill_progress: 0.0..1.0`: glossy molten polymer `242°C → 218°C` with luminous cyan-white advancing meniscus for `fill_t <= u_fill_progress`, translucent frosted-glass empty cavity for `fill_t > u_fill_progress`!)
     - `三维温度` / `模腔压力` / `熔接线` modes!
3. **Full Real Interactive Mouse Gestures & 3D Gate Dragging**:
   - **Left-drag**: smooth 3D Orbit (`yaw`, `pitch`); **Right-drag / Shift+drag**: Pan; **Scroll wheel**: Zoom.
   - **3D → 2D Projected Gate Pins (`①–④`)**: high-contrast obsidian `#16161a` + 2px white ring badges projected live via `P * V * gate_world_pos` so they track the 3D shell accurately as you rotate/zoom!
   - **Interactive Gate Dragging**: dragging pin `②` moves Gate `②` along the M02 rear inner wall (ray-plane/mesh projection), immediately recalculates vertex `fill_t` & clamping force (`292T → 285T (-7T)`) & TCO (`M02 ¥68 → ¥54`, `整机 ¥1,680 → ¥1,666`) in `< 50 ms`, re-uploads the Metal vertex buffer, and marks the active `.solidproj` dirty!

---

## Deliverable 2: Pixel-Faithful `LD-12` & `LD-13` Screens + Always-On Agent-First `Octos` Chat Panel!
**CRITICAL USER MANDATE**: Users must be able to use the **always-visible right-dock `Octos · 联动中` Agent Chat Panel (`FabAiPanel` + `Follow`)** at ANY time to replace direct UX manipulation!

1. **`LD-12` Mode (`--stage viewport_3d`) — Match `LD-12_interactive_3d_viewport.png` (98/100)**:
   - **Main 3D Interactive Stage (~75% width)**:
     - Top-left: 4-level semantic breadcrumb (`L0 整机 › L1 外观壳组 › L2 底壳总成 › L3 M02 主体底壳`).
     - Upper-left clear air: compact translucent floating **`实时三维剖切`** HUD (`52% · +12 mm`, `关 | X 纵剖 | Y 横剖 | Z 水平`, interactive slider, `最小壁厚 2.6 mm ✓ | 行位 14.5 mm ✓`, 4 compact gate status pills `① 幽灵 | ② 拖动 | ③ 平衡 | ④ 平衡`).
     - Top-right: `⛶ 全屏 (F)` + interactive **`ViewCubeHud` (`顶 / 前 / 右`)** + **`透视 | 正交`** toggle pill!
     - Bottom-center: Display & View Capsule (`实体模型 | 剖切 + 充模 | 纯热力图` · `↔ X 纵剖 52%` · `↺ 复位视角`).
     - Bottom `ReviewStrip`: `Octos 已联动 · X 纵剖 52% + 浇口 ② 右移 18 mm · 锁模力 292T → 285T` + secondary `发起本机 3D 精算` + single primary emerald CTA **`✓ 保存浇口并更新方案`**.
   - **Right Dock (`384px`, OPEN BY DEFAULT)**: **`Octos · 联动中` Chat Panel (`FabAiPanel` + `Follow`)**:
     - TopBar `✦` spark button lit active blue!
     - Shows real conversation proving chat replaces direct 3D manipulation (*"沿 X 轴从中间剖开 M02 底壳检查内部壁厚，再把后壁 2 号浇口往右挪 18 mm…"* → Octos live execution summary + 2×2 KPI strip `285T (-7T)` / `2.6 mm ✓` / `¥68 → ¥54` / `¥1,680 → ¥1,666`).
     - Interactive quick-action chips (`@M02_gate2` / `关闭剖切看整壳` / `发起本机 3D 精算`) + live **`TextInput`** composer + send `↑` button!
2. **`LD-13` Mode (`--stage moldflow_3d`) — Match `LD-13_native_3d_moldflow_playback.png` (99/100)**:
   - **Main 3D VOF Playback Stage (~72% width)**:
     - Top-left: 4-level breadcrumb + emerald badge `本机原生三维物理精算 · 零虚拟机直出`.
     - Top-right: 4-field switcher (`充模波前 [active] | 三维温度 | 模腔压力 | 熔接线`) + `⛶ 全屏 (F)`.
     - Bottom-left: sleek thermal & empty-cavity legend (`波前熔温 (°C)` `242° → 218°`, `未充填空腔`, `①–④ 进胶点`).
     - Bottom-center: interactive **3D Playback Timeline Scrubber** (`⏸` Play/Pause, **`2.07s`** `/ 2.80s · 74%`, clickable/draggable progress track, `0.5×` speed toggle — live animated when playing!).
     - Bottom `ReviewStrip`: `3D 精算通过 · G1 4 点热流道 · 281T · 241°C · 37.6s` + secondary `导出模厂对账单` + single primary emerald CTA **`✓ 采纳精算并锁定规格`**.
   - **Right Dock (`428px`, OPEN BY DEFAULT)**: **`Octos · 联动中` Chat Panel with Embedded Live 3-Way Reconciliation Card**:
     - User prompt (*"不用装虚拟机，直接在本机跑 4 套浇口方案的真实 3D 模流精算，把波前停在 74% 处，并和原厂 33 页报告做三方对账。"*).
     - Octos response embedding:
       1. Crisp 3-column **「三方物理对账（奇美 PC-345K）」** table (`秒级/3D 吻合 98.6%`, `峰值锁模力 402T / 285T / 281T ✓`, `最高熔温 312°C / 242°C / 241°C ✓`, `成型周期 105.4s / 38.0s / 37.6s ✓`, `前脸熔接线 有风险 / 已消除 / 已消除 ✓`, `7075 铝模寿命 2.2k / 3.5k / 3.6k 次 ✓`, single-source footer `450T 机台安全 · M02 ¥68→¥54 · 整机 ¥1,680→¥1,666` — populated dynamically from `reconciliation_3d.json` when available!).
       2. Interactive **2×2 `G0–G3` candidate switcher cards** (`G1 281T` / `G2 314T` / `G3 269T` / `G0 402T`) clicking which immediately swaps the 3D Metal field!
     - Bottom interactive quick-action chips (`切到三维温度场` / `对比 G0 原厂波前` / `生成发厂对账单`) + live **`TextInput`** composer!
3. **Real Natural-Language Chat Command Dispatcher (1:1 Parity with Direct UX!)**:
   - Wire the live `Octos` chat `TextInput` + `send_btn` + quick-action chips to a real command parser in `state.rs` so typing Chinese/English commands directly drives the 3D viewport & appends a real Octos reply + updates the 3D Metal render immediately:
     - Section commands: `剖开 X 52%`, `Y 横剖`, `Z 水平`, `关闭剖切`
     - Camera commands: `顶视图`, `正视图`, `剖面正视`, `正交`, `透视`, `复位视角`, `全屏`
     - Gate commands: `2 号浇口右移 18`, `重置浇口`
     - Moldflow/Playback commands: `发起本机 3D 精算`, `三维温度`, `模腔压力`, `熔接线`, `充模波前`, `跳到 50%` / `停在 74%` / `100%`, `对比 G0`, `切回 G1`, `采纳 G1`
     - Project commands: `保存项目`, `另存为`, `关闭项目`
4. **Bonus Clean Fix**: In `15_project_close_guard.png` (`close_guard_pending.is_some()`), hide floating viewport callout pills behind the dimmed backdrop so the modal has a 100% spotless dimmed background!

---

## Deliverable 3: Verification, Live Metal GPU E2E & Report
1. Unit tests (`cargo test -p solid-studio`), `cargo clippy -p solid-studio --no-deps --all-targets -- -D warnings` (0 warnings), and 4-node DevHub parallel CPU batch (`ms001`–`ms004`, `NI=19`, `LTO=false`, `GPU=0`).
2. Launch real release `solid-studio` on M3 Metal GPU and capture 3 new Retina screenshots (`2880×1800`, 0 log errors, 0 CJK tofu, 0 clipping/overlap) into `/Users/yuechen/solidworks/out/screenshots/`:
   - `16_3d_section_gate_drag.png` (`--stage viewport_3d`)
   - `17_native_3d_moldflow_playback.png` (`--stage moldflow_3d`)
   - `18_3d_chat_driven_orbit_temp.png` (captured LIVE via `makepad-remote` AFTER executing a real mouse Orbit drag + sending a real Octos chat command like `"关闭剖切并切到三维温度场"`, proving BOTH live 3D Metal rotation AND Agent chat replacing direct UX!)
3. Visually inspect every screenshot (`16`–`18`) yourself to verify real 3D M02 Metal rendering, zero tofu, zero clipping, exact LD-12/LD-13 polish!
4. Sync source cleanly to `/Users/yuechen/solidworks/studio/` (excluding `target/`) and write `/Users/yuechen/solidworks/out/UI_V1_3_REPORT.md`.
