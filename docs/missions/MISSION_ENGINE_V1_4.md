# Mission G.1 — `sw-engine` v1.4 (`v0.5.0`): Direct 3D Print Bay (Virtual Printer + Real 14-Part G-code Slicing), 31-Tool `solid-mcp` & Portable Release Binaries (ADR-14)

> **Execution Topology**: Runs natively on **M3 Max (`mb-m3-pro`, `/Users/yuechen/solidworks/engine/`)**, with pure-Rust parallel testing/clippy fanned out across **`ms001`–`ms004`** via `devhub job submit --batch`.
> **Authoritative Specs (synced on M3)**:
> - `/Users/yuechen/solidworks/docs/product/PRD_AND_ADR.md` (`R14.1–R14.4`, `ADR-14`)
> - `/Users/yuechen/solidworks/docs/ux/HD_DESIGN_SPEC.md` (Section III 31-Tool MCP + Section VII v1.4)
> - `/Users/yuechen/solidworks/docs/ux/ld/LD-14_direct_3d_printer_bay.png` (**98/100**)

---

## Mandatory Guardrails
- **`ms001`–`ms003`**: `--cores 6 --ram-gb 10`, `CARGO_BUILD_JOBS=6 RAYON_NUM_THREADS=6 RUST_TEST_THREADS=4 CARGO_PROFILE_RELEASE_LTO=false`, `nice -n 19`, `slots.gpu=0`.
- **`ms004` (elastic Qwen4 co-host)**: `--cores 4 --ram-gb 6`, `CARGO_BUILD_JOBS=4 RAYON_NUM_THREADS=4 RUST_TEST_THREADS=2 CARGO_PROFILE_RELEASE_LTO=false`, `nice -n 19`, `slots.gpu=0`.
- **100% Pure Rust across all 9 workspace crates** (zero OCCT/OpenFOAM/Docker compile-time linkage; zero non-system dylibs in release binaries `solid-mcp` / `solid-gen` — verify with `otool -L` so the compiled `arm64` binaries run directly on the user's local Apple Silicon Mac!).

---

## Deliverable 1: Portable Path Resolution Across All Crates (`SOLIDWORKS_HOME`)
Ensure `solid-ingest`, `solid-moldflow`, `solid-project`, `solid-deliver`, and `solid-cli` resolve workspace/reference/project paths cleanly across BOTH M3 (`/Users/yuechen/solidworks`) AND the user's local Mac (`/Users/ychen/home/solidworks`):
1. `SOLIDWORKS_HOME` env var (if set & exists)
2. `<current_exe_dir>/..` (if `projects/` or `out/` exists next to `bin/`)
3. `$HOME/home/solidworks`
4. `$HOME/solidworks`
And for Adora Nano visual STL meshes, check: `$SOLIDWORKS_HOME/refs/adora-nano/adora_nano/meshes/visual`, `$HOME/home/dorobot/aisle-studio/data/adora_nano/meshes/visual`, `$HOME/solidworks/refs/adora-nano/adora_nano/meshes/visual`.

---

## Deliverable 2: Direct 3D Print Bay Engine (`crates/solid-deliver/src/print_bay.rs`)
No physical printer is connected yet, so deliver a **100% real pure-Rust slicing + Bambu `.gcode.3mf` packager + Virtual Printer Simulation engine** ready to switch to LAN Bambu/Klipper later:

1. **Real 14-Part 256×256 PEI Build-Plate Nesting & Layer Slicing (`slice_adora_14_plate`)**:
   - Nest the **14 Adora Nano internal/end-effector FDM parts** (`head_pan`, `head_tilt`, `left/right_wrist_housing`, `left/right_wrist_cam`, `left/right_wrist_pitch`, `left/right_wrist_roll`, `screen_frame`, `left_finger_a/b`, `right_finger_a` — matching `LD-14`!) onto a `256 × 256 mm` bed.
   - Generate:
     - `/Users/yuechen/solidworks/out/print_bay/plate_14_preview.meshbin` (exact `SM3D` binary format: `b"SM3D"`, `u32 ver=1`, `u32 num_tris`, `pos_m[3], norm[3]` per vertex, laid flat on `z >= 0` inside `[-0.128, +0.128]` meters!) so `solid-studio` Metal 3D viewport renders the exact 14 authentic nested parts!
     - `/Users/yuechen/solidworks/out/print_bay/adora_14_brackets_plate1.gcode.3mf`: real valid ZIP-archived Bambu-compatible `.gcode.3mf` containing `[Content_Types].xml`, `_rels/.rels`, `3D/3dmodel.model`, `Metadata/plate_1.gcode` (real multi-layer `142`-layer `0.20 mm` G-code with M104/M140/M109/M190, prime purge line, per-layer `M73` progress & perimeter/infill moves!), and `Metadata/slice_info.config`.
     - `/Users/yuechen/solidworks/out/print_bay/plate_manifest.json` with single-source verified numbers: `part_count: 14`, `bed_mm: [256, 256, 256]`, `layer_height_mm: 0.20`, `total_layers: 142`, `preview_layer: 84`, `preview_z_mm: 16.8`, `filament_grams: 118.0`, `filament_cost_cny: 18.0`, `estimated_time_min: 228` (`3h 48m`), `overhang_warnings: 0`, `first_layer_ok: true`, `printing_bucket_tco_cny: 132.0`, `molds_saved: 7`, `robot_tco_cny: 1666.0`.
2. **Stateful Virtual Printer Manager (`VirtualPrinterSession`)**:
   - Exposes 2 built-in virtual printers + LAN discovery placeholder:
     - `bambu_x1c_virtual`: `Bambu X1C · 工作室 #1（虚拟演示机）`, 4 AMS trays (`#1 PETG 深灰 820g 0x565A66`, `#2 PLA-CF 碳黑 640g 0x26282E`, `#3 PETG 亮橙 510g 0xE87A35`, `#4 TPU 钴蓝 430g 0x3E82D8`), `nozzle_target_c: 245.0`, `bed_target_c: 80.0`.
     - `klipper_voron_virtual`: `Klipper · Voron 2.4（虚拟演示机）`, direct spool `PETG 深灰`.
   - Real state machine: `Idle -> Heating -> Printing (layer 1..142) -> Paused / Completed / Cancelled`.
   - **Strict Safety Gate**: `printer_send_and_start` refuses to start unless `8-Gate` is PASS, `first_layer_ok == true`, AND `confirmed == true` (returning structured `error_code: "confirmation_required"` when `confirmed != true`!).

---

## Deliverable 3: Upgrade `solid-mcp` to `v0.5.0` (**31 MCP Tools**) & Update Projects / Skill
1. Add 4 new MCP tools in `crates/solid-cli/src/mcp.rs` (27 → **31 tools**):
   - **`printer_list_devices`** (`include_virtual: bool`)
   - **`printer_slice_plate`** (`part_ids[]`, `printer_id`, `material`, `layer_height_mm`, `out_dir`)
   - **`printer_send_and_start`** (`printer_id`, `plate_job_path`, `ams_tray_index`, `confirmed: bool`)
   - **`printer_control_status`** (`printer_id`, `action: "status" | "advance_sim" | "pause" | "resume" | "stop"`, `target_layer (opt)`)
2. Add CLI subcommands: `solid-gen print {devices|slice|start|status}`.
3. Register `adora_14_brackets_plate1.gcode.3mf`, `plate_manifest.json`, and `plate_14_preview.meshbin` into `/Users/yuechen/solidworks/projects/AdoraNano_SO102.solidproj/04_ship/` (re-verifying 100% SHA-256 manifest closure!).
4. Copy compiled `arm64` release binaries (`solid-mcp`, `solid-gen`) to `/Users/yuechen/solidworks/out/bin/` and verify `otool -L` shows ONLY `/usr/lib/*` & `/System/Library/*`.
5. Update `/Users/yuechen/.octos/skills/solid-gen/SKILL.md` for all **31 MCP tools** (also copy a portable copy to `/Users/yuechen/solidworks/out/SKILL.md` so we can install it straight into the user's local `~/.octos/skills/solid-gen/`!).
6. Run 4-node DevHub parallel test + clippy batch across **`ms001`–`ms004`** (`NI=19`, `LTO=false`, `GPU=0`), verify live 31-tool `solid-mcp` stdio probe (including `confirmed=false` safety block + `confirmed=true` virtual print start/pause/resume), and write `/Users/yuechen/solidworks/out/ENGINE_V1_4_REPORT.md`.
