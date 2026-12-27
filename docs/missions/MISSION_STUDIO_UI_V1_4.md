# Mission G.2 — `sw-ui` v1.4: Direct 3D Print Bay (Reusing `fab-printer-link` Virtual Printer), Live `Octos` + `solid-mcp` Bridge & Portable Local-Mac Release Binary (ADR-14)

> **Execution Topology**: Runs in `/Users/yuechen/devhub/tree/apps/solid_studio/` on **M3 Max (`mb-m3-pro`)** for Metal GPU rendering/live E2E, with 4-node CPU parallel tests/clippy/check fanned out across **`ms001`–`ms004`** via `devhub job submit --batch`.
> **Authoritative Specs & Visual Reference (synced on M3)**:
> - `/Users/yuechen/solidworks/docs/product/PRD_AND_ADR.md` (`R14.1–R14.4`, `ADR-14`)
> - `/Users/yuechen/solidworks/docs/ux/HD_DESIGN_SPEC.md` (Section VII v1.4)
> - `/Users/yuechen/solidworks/docs/ux/ld/LD-14_direct_3d_printer_bay.png` (**98/100** — pixel-exact target for Direct Print Bay!)

---

## Mandatory Guardrails
- **`ms001`–`ms003`**: `--cores 6 --ram-gb 10`, `nice -n 19`, `CARGO_PROFILE_RELEASE_LTO=false`, `slots.gpu=0`.
- **`ms004` (elastic Qwen4 co-host)**: `--cores 4 --ram-gb 6`, `nice -n 19`, `CARGO_PROFILE_RELEASE_LTO=false`, `slots.gpu=0`.
- **Portable Binary Requirement (CRITICAL!)**: The user will copy the M3-compiled `arm64` release binary (`solid-studio`) to their own local Apple Silicon Mac (`/Users/ychen/home/solidworks/bin/solid-studio`) and run it natively!
  - Create `src/paths.rs` so **ZERO** paths hardcode `/Users/yuechen/...`! Resolve root in order: `SOLIDWORKS_HOME` env → `<exe_dir>/..` (if `projects/` or `docs/` exists) → `$HOME/home/solidworks` → `$HOME/solidworks`.
  - Resolve Adora Nano visual STL meshes across `$SOLIDWORKS_HOME/refs/adora-nano/adora_nano/meshes/visual`, `$HOME/home/dorobot/aisle-studio/data/adora_nano/meshes/visual`, `$HOME/solidworks/refs/adora-nano/adora_nano/meshes/visual`, AND pre-baked `.meshbin` files in `$SOLIDWORKS_HOME/out/moldflow_3d/` and `$SOLIDWORKS_HOME/out/print_bay/`.
  - Resolve static UI images/assets cleanly from `$SOLIDWORKS_HOME/docs/ux/ld/assets/` (or embedded fallback) so launching on the user's local Mac displays every image, project card, and real 3D mesh with ZERO missing files!
  - Verify `otool -L target/release/solid-studio` links ONLY macOS system frameworks (`/System/Library/*`, `/usr/lib/*`)!

---

## Deliverable 1: Direct 3D Print Bay Reusing Real `fab-printer-link` Virtual Printer (`src/print_bay.rs` + `viewport3d.rs`)
No physical 3D printer is present yet — demonstrate the **entire real slicing + virtual printing workflow** reusing Makepad Fab's actual production `fab-printer-link` crate (`../apps/fab/printer_link`, right inside the same workspace!):

1. **Wire Real `fab-printer-link` Virtual Printer (`apps/solid_studio/Cargo.toml`)**:
   - Add `fab-printer-link = { path = "../apps/fab/printer_link" }` (and `makepad-fab-gcode` if lightweight/clean — check dependency compile time; `fab-printer-link` ALREADY depends on `makepad-fab-gcode` & `makepad-fab-settings`!).
   - Build `VirtualSetup` (`name: "Bambu X1C · 工作室 #1（虚拟演示机）"`, `model: "X1C"`, `nozzle_diameters: vec![0.4]`, 4 `VirtualTray` AMS slots: `#1 PETG 0x565A66`, `#2 PLA-CF 0x26282E`, `#3 PETG 0xE87A35`, `#4 TPU 0x3E82D8`) and call real `fab_printer_link::virtual_link::report(&setup)` / `PrinterLink` virtual connection + `package_gcode(...)` + `Command::Print`!
   - Also support switching to `Klipper · Voron 2.4（虚拟演示机）` and a clear `"局域网实机（待接入）"` option explaining how to enter LAN IP/access code later when physical hardware arrives.
2. **Real Native Metal 3D Sliced Build Plate Inside `viewport3d.rs`**:
   - Add `Plate3D` scene mode to `SolidViewport3D`:
     - Loads the 14 nested real Adora Nano STL parts (`plate_14_preview.meshbin` or directly extracts & nests the 14 real STL files from `meshes/visual/`!) on a rendered **256×256 mm textured dark PEI build plate** with 20 mm grid, subtle amber perimeter border, and glowing orange front-left calibration purge strip!
     - Metal PBR shader slices all 14 parts at `layer_current / 142` (`z_cut = layer_current * 0.20 mm`):
       - Printed layers (`z <= z_cut`): crisp 0.20 mm amber-orange FDM extrusion grooves + cyan top-shell infill + luminous emerald active top layer (`Layer 84` or live printing layer!).
       - Remaining layers (`z > z_cut`): translucent smoked frosted-glass upper preview!
     - Full 60fps Orbit / Pan / Zoom + interactive **Right-Edge Vertical Layer Scrubber (`1..142`, default `84 层 · 16.8 mm · 59%`)**!
3. **Pixel-Faithful `LD-14` Screen (`--stage print_bay` AND Clickable From Stage `4 Ship · 交付`)**:
   - Match [LD-14_direct_3d_printer_bay.png](file:///Users/yuechen/solidworks/docs/ux/ld/LD-14_direct_3d_printer_bay.png) (**98/100**):
     - TopBar on `4 Ship · 交付` (`8/8 门禁全绿 · 打印机已就绪`), `✦ Octos` lit active blue, calm emerald-outlined `Deliver`.
     - Stage top-left: breadcrumb `4 Ship · 交付 › 01 3D 打印（14 件） › 直连打印仓` + emerald pill `● Bambu X1C · 工作室 #1（虚拟演示机）`.
     - Stage top-right: `切片路径 | 热床排盘 | 首层体检` + `⛶ 全屏 (F)`.
     - Bottom-left: crisp 4-color toolpath legend (`外墙挤压路径`, `内部支撑与填充`, `当前第 N 层剖面`, `待打印实体预览`).
     - Right edge of stage: vertical layer rail (`142`..`1`) + `84 层 · 16.8 mm` pill.
     - Bottom `ReviewStrip`:
       - Before start (`切片就绪`): `1 号热床（14 件内部支架）· 118 g PETG · 预计 3h 48m · 首层体检 0 告警` + `导出切片包` + single primary emerald CTA **`上传并立即开始打印`**.
       - During live virtual print (`打印中`): live progress (`虚拟打印中 · 第 96 / 142 层 (68%) · 喷嘴 245°C · 热床 80°C`) + `暂停 / 继续` + `停止打印`!
     - Right Dock (`428px`, OPEN BY DEFAULT): **`Octos · 联动中`** embedding:
       - Connected Virtual Printer & AMS 4-Slot Card (`Bambu X1C · 工作室 #1`, `切换机台 / 虚拟演示 ▾`, live nozzle/bed temps `28°/245°C` → `245°/245°C`, `0 悬空 ✓`, clickable AMS `#1 PETG 深灰 820g` / `#2 PLA-CF` / `#3 PETG 亮橙` / `#4 TPU`, footer `打印件成本 ¥132/台（免开 7 套钢模） · 整机 ¥1,666`).
       - 3-metric print job estimate row (`3h 48m` / `118 g（¥18）` / `142 层 · 0.20 mm`).
       - Live quick chips (`确认开始打印`, `换 #2 PLA-CF 料盘`, `切换虚拟演示机`) + live `TextInput` composer!
   - Also wire Stage `4 Ship · 交付` (`01 3D 打印（14 件）` bucket) with a crisp button **`进入直连打印仓`** so users exploring the full app locally can navigate naturally from Project Hub → Brief → Explore → Tune (3D Viewport & 3D Moldflow) → Ship → Direct Print Bay!

---

## Deliverable 2: Live `Octos` + `solid-mcp` Bridge (`src/octos_bridge.rs`)
Connect the always-on right-dock **`Octos · 联动中`** chat box to the real `solid-mcp` + real `octos 2.1.0` CLI runtime cleanly with ZERO UI freezes:

1. **Background `solid-mcp` JSON-RPC 2.0 Child Process**:
   - Auto-discover `solid-mcp` (`$SOLIDWORKS_HOME/bin/solid-mcp`, `<exe_dir>/solid-mcp`, `$SOLIDWORKS_HOME/engine/target/release/solid-mcp`).
   - Initialize MCP (`initialize` + `tools/list`, confirming 31 tools!) on a background worker thread and route structured UI/chat mutations (`viewport_control`, `moldflow_drag_gate`, `printer_slice_plate`, `printer_send_and_start`, `printer_control_status`, `project_save`) cleanly through it (with graceful fallback if `solid-mcp` binary isn't present in test env).
2. **Asynchronous Real `octos chat` LLM Bridge**:
   - Auto-discover `octos` (`$HOME/.local/bin/octos`, `/opt/homebrew/bin/octos`, `PATH`).
   - When the user sends a prompt in the right-dock chat box:
     - First check fast deterministic 1:1 viewport/print/project commands (instant `< 5 ms` visual update for commands like `关闭剖切`, `切到三维温度`, `确认开始打印`, `换 #2 PLA-CF`, `暂停打印`, `跳到第 100 层`, `切到打印仓`, `打开项目中心`) AND record the corresponding MCP tool call.
     - For general engineering/design questions (or whenever `实时大模型` is toggled on and `octos` binary is available), spawn a non-blocking background thread executing:
       ```
       octos chat --no-session-persistence --cwd <solidworks_home> "<compact studio context + user prompt>"
       ```
       with a 45s timeout and live `"Octos 思考中…"` indicator in the chat stream; poll the channel cleanly on `NextFrame` / timer so the Metal 3D viewport stays 60fps while `octos` responds! If `octos` returns an error (e.g. unconfigured provider / offline), surface a clean helpful 1-line fallback reply without ever crashing or freezing.
   - Show crisp live connection badge in the Octos panel header (`● Octos · 联动中` + subtle `MCP 31` / `实时对话` indicator).

---

## Deliverable 3: Verification, Live Metal GPU Screenshots (`19`, `20`), Portable Binary & Report
1. Unit tests (`cargo test -p solid-studio`), `clippy -p solid-studio --no-deps --all-targets -- -D warnings` (`0` warnings), and 4-node DevHub parallel CPU batch (`ms001–ms004`, `NI=19`, `LTO=false`, `GPU=0`).
2. Verify `otool -L target/release/solid-studio` links ONLY macOS system libraries (`/System/Library/*`, `/usr/lib/*`).
3. Capture & visually inspect 2 new M3 Metal GPU Retina screenshots (`2880×1800`, 0 log errors, 0 CJK tofu, 0 clipping/overlap) into `/Users/yuechen/solidworks/out/screenshots/`:
   - `19_direct_print_bay_sliced.png` (`--stage print_bay`, matching `LD-14` 98/100 with real Metal 3D 14-part PEI plate!)
   - `20_virtual_printer_live_printing.png` (live `makepad-remote` E2E AFTER sending `"确认开始打印"` in the Octos chat box / clicking **`上传并立即开始打印`**, proving real `fab-printer-link` Virtual Printer heating/printing progress `245°C / 80°C`, active layer advancement, Pause/Stop controls, AND live Octos reply!)
4. Sync source cleanly to `/Users/yuechen/solidworks/studio/`, copy the compiled `arm64` release binary to `/Users/yuechen/solidworks/out/bin/solid-studio`, and write `/Users/yuechen/solidworks/out/UI_V1_4_REPORT.md`.
