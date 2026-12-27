# Mission F.1 — `sw-engine` v1.3: Zero-Docker Native ARM64 OpenFOAM 3D Moldflow (`Cross-WLF` + `Tait PVT`), Real 3D Field Export & 27-Tool `solid-mcp` (ADR-12 & ADR-13)

> **Execution Topology**: Runs natively on **M3 Max (`mb-m3-pro`, `/Users/yuechen/solidworks/engine/`)**, leveraging **all 4 Mac Studios (`ms001`–`ms004`)** via `devhub job submit --batch` ONLY for pure-Rust parallel compilation/testing/clippy.
> **ZERO DOCKER POLICY (MANDATORY)**: Do NOT start or rely on Docker / Colima / Lima / Linux VMs! Install and run **native Apple Silicon `OpenFOAM.app`** (`gerlero/openfoam`) **exclusively on M3 Max** (keeping `ms001`–`ms004` 100% free of extra system software!).
> **Authoritative Specs (synced on M3)**:
> - `/Users/yuechen/solidworks/docs/product/PRD_AND_ADR.md` (`R12.1–R12.4`, `R13.1–R13.3`, `ADR-12`, `ADR-13`)
> - `/Users/yuechen/solidworks/docs/ux/HD_DESIGN_SPEC.md` (Section III 27-Tool MCP + Section VI v1.3)
> - `/Users/yuechen/solidworks/docs/ux/ld/LD-12_interactive_3d_viewport.png` (98/100) & `LD-13_native_3d_moldflow_playback.png` (99/100)

---

## Mandatory Guardrails (5-Machine DevHub Fleet)
- **`ms001`–`ms003`**: `--cores 6 --ram-gb 10`, `CARGO_BUILD_JOBS=6 RAYON_NUM_THREADS=6 RUST_TEST_THREADS=4 CARGO_PROFILE_RELEASE_LTO=false`, `nice -n 19`, `slots.gpu=0`.
- **`ms004` (elastic Qwen4 co-host)**: `--cores 4 --ram-gb 6`, `CARGO_BUILD_JOBS=4 RAYON_NUM_THREADS=4 RUST_TEST_THREADS=2 CARGO_PROFILE_RELEASE_LTO=false`, `nice -n 19`, `slots.gpu=0`.
- **Keep ALL 9 Rust workspace crates 100% pure Rust** (zero compile-time link dependency on OCCT or OpenFOAM so `ms001`–`ms004` compile and pass every Rust test cleanly!).
- **OpenFOAM execution runs ONLY on M3 Max** (16 cores, ~90 GB free RAM, zero inference jitter).

---

## Deliverable 1: Zero-Docker Native Apple Silicon `OpenFOAM.app` + `wmake` Polymer Plugin (M3 Max)
1. **Install native ARM64 OpenFOAM** (tap `gerlero/openfoam` is already tapped & trusted on M3):
   ```bash
   brew install --cask gerlero/openfoam/openfoam
   ```
   - Inspect `/Applications/OpenFOAM-v*.app` (e.g. `OpenFOAM-v2612.app`) and locate its native CLI launcher (e.g. `openfoam` command or `/Applications/OpenFOAM-v2612.app/Contents/Resources/etc/bashrc` / `openfoam-env` helper). Verify `blockMesh -help`, `snappyHexMesh -help`, and `compressibleInterFoam -help` execute natively as `arm64` Mach-O binaries with **0 Docker/VM**.
2. **Build Native C++ `Cross-WLF` + `2-Domain Tait PVT` Polymer Rheology/PVT Plugin (`native/openfoam_crosswlf_tait/`)**:
   - Inside `/Users/yuechen/solidworks/engine/native/openfoam_crosswlf_tait/`, write a clean, compilable C++ OpenFOAM user library (`libsolidCrossWLFTait.dylib` / `.so`) compiled with OpenFOAM's native **`wmake`** against the installed `OpenFOAM-v*.app` headers, implementing CHI-MEI `PC+ABS WONDERLOY PC-345K` Cross-WLF dynamic viscosity `mu(T, p, gammaDot)` and 2-Domain Tait PVT density `rho(T, p)` (either as a loadable `generalisedNewtonianViscosityModel` / `functionObject` registered via `libs ("libsolidCrossWLFTait.dylib")` in `controlDict`!).
   - Prove the compiled library loads cleanly inside a real OpenFOAM run with zero undefined symbols and logs real Cross-WLF viscosity & Tait density evaluation during solver timesteps!

---

## Deliverable 2: Real 3D OpenFOAM VOF Filling & Thermal Solve on Real M02 Shell (`G0`–`G3`)
1. **Export Real `30,082`-Triangle Pure M02 Shell**:
   - Extract the isolated M02 plastic shell (`617.1 × 380.7 × 194.0 mm`, `30,082` triangles from `/Users/yuechen/solidworks/refs/adora-nano/adora_nano/meshes/visual/base_body.stl`) to:
     - ASCII/binary STL for OpenFOAM (`constant/triSurface/m02_shell.stl`, scaled to meters!)
     - Shared fast-load binary mesh `/Users/yuechen/solidworks/out/moldflow_3d/m02_pure_shell.meshbin` (AND copied into `/Users/yuechen/solidworks/projects/AdoraNano_SO102.solidproj/03_tune/moldflow_3d_fields/m02_pure_shell.meshbin`):
       - Exact Binary Format (`little-endian`):
         - `[0..4]`: magic `b"SM3D"`
         - `[4..8]`: `u32 version = 1`
         - `[8..12]`: `u32 num_triangles` (`30082`)
         - `[12..]`: `num_triangles * 3` vertices, each `6 × f32` (`px, py, pz, nx, ny, nz` in meters, smooth 52-deg crease normals!)
2. **Run REAL Native OpenFOAM 3D Mesh + 3D Transient VOF Solve for ALL 4 Gate Candidates (`G0`, `G1`, `G2`, `G3`)**:
   - Remember: macOS default root APFS is case-insensitive, while `OpenFOAM.app` mounts or provides a case-sensitive workspace (or create a small `1 GB` case-sensitive APFS sparseimage `/Users/yuechen/solidworks/out/openfoam_run.sparseimage` mounted at `/Volumes/SolidOpenFOAM` if needed for case-sensitive OpenFOAM dictionaries/fields!).
   - For each of `G0` (3-pt cold runner baseline), `G1` (4-pt balanced hot runner), `G2` (2-pt sequential valve), and `G3` (5-pt hot runner):
     - Run real `blockMesh` + `snappyHexMesh -overwrite` (or refined 3D hexahedral cavity mesh conformed to `m02_shell.stl` — target ~15k–60k 3D cells so each case solves robustly & accurately in ~15–60s on M3 Max, 4 cases in parallel or sequential = ~1–4 min total!).
     - Run real 3D transient two-phase VOF solver (`compressibleInterFoam` or `interFoam` + thermal/Cross-WLF functionObject if `compressibleInterFoam` needs bounded high-viscosity stability — pick the genuinely converging OpenFOAM-v2612 VOF solver with our `libsolidCrossWLFTait` plugin loaded, and report the EXACT solver name, cell count, timesteps, wall time, and convergence residuals honestly!).
     - Parse the REAL OpenFOAM output time directories (`alpha.*`, `T`, `p_rgh`/`p`) to compute:
       - Real 3D fill progression timeline frames (`0.00s → endTime`, including the exact `74%` mid-fill snapshot!)
       - Real 3D integrated clamping force (Ton), peak melt temperature (°C), cycle time (s), weld-line front convergence check, and 3-way reconciliation against Shenzhen 33-slide PPTX (`G0: 402T / 312°C / 105.4s`) and Layer-1 Fast-Flow (`G1: 285T / 242°C / 38.0s`).
3. **Export Shared Binary 3D Vertex Field Files (`.mfield`) & `reconciliation_3d.json`** to BOTH `/Users/yuechen/solidworks/out/moldflow_3d/` AND `/Users/yuechen/solidworks/projects/AdoraNano_SO102.solidproj/03_tune/moldflow_3d_fields/`:
   - `m02_g0_field.mfield`, `m02_g1_field.mfield`, `m02_g2_field.mfield`, `m02_g3_field.mfield`:
     - Exact Binary Format (`little-endian`):
       - `[0..4]`: magic `b"SMFD"`
       - `[4..8]`: `u32 version = 1`
       - `[8..12]`: `u32 num_vertices` (`num_triangles * 3 = 90246`)
       - `[12..16]`: `u32 num_gates` (`<= 5`)
       - `[16..20]`: `f32 total_fill_time_s` (e.g. `2.80`)
       - `[20..24]`: `f32 peak_clamping_ton`
       - `[24..28]`: `f32 peak_temp_c`
       - `[28..32]`: `f32 cycle_time_s`
       - `[32..]`: `num_vertices` records of `3 × f32`: `(fill_time_norm [0..1], temp_c, pressure_mpa)`!
   - `reconciliation_3d.json`: Complete structured JSON with `openfoam_version`, `zero_docker: true`, `wmake_plugin_path`, `solver_used`, `candidates[G0..G3]` (with `mesh_cells`, `solve_wall_s`, `peak_clamping_ton`, `peak_temp_c`, `cycle_time_s`, `front_weld_eliminated`, `alu_7075_shots`, `m02_piece_cost_cny`, `robot_tco_cny`, `mfield_path`), `layer1_vs_3d_match_pct`, and `recommended_id: "G1"`.

---

## Deliverable 3: Upgrade Pure-Rust `solid-moldflow`, `solid-cli` & `solid-mcp` to `v0.4.0` (27 MCP Tools)
1. **`crates/solid-moldflow/`**:
   - Remove Docker dependency from `openfoam.rs` — add `detect_native_openfoam_app()` scanning `/Applications/OpenFOAM*.app` (`zero_docker: true`), native runner `run_native_openfoam_solve(...)`, real OpenFOAM time-step reader, `.meshbin` / `.mfield` serializer, and `< 50 ms` interactive `drag_gate_on_m02_surface(gate_index, pos_mm)` recomputing vertex fill/clamping/TCO live!
   - Keep every unit test portable on `ms001`–`ms004` (gracefully detecting when `OpenFOAM.app` is absent on remote workers).
2. **`crates/solid-cli/` (`solid-mcp` v0.4.0 — 24 → 27 Tools)**:
   - Add 3 new MCP tools matching `HD_DESIGN_SPEC.md`:
     1. **`viewport_control`**: drives camera preset (`iso/front/side/top/back_wall/section_front`), `projection` (`perspective/ortho`), `section_axis` (`none/x/y/z`), `section_ratio` (`0.0..1.0`), `field_mode` (`solid/section_fill/wavefront/temp/pressure/weld`), `playback_ratio` (`0.0..1.0`), `candidate_id` (`G0..G3`), persisting state in the active `.solidproj` & emitting a clean structured response for UI/Agent sync.
     2. **`moldflow_drag_gate`**: snaps `gate_index (1..4)` onto the real M02 3D shell surface (`pos_mm` or `delta_mm`), recomputes Layer-1 `< 50 ms` field + clamping force + TCO (`¥1,680 → ¥1,666`), writes updated `.mfield`, marks project dirty, and returns exact before/after telemetry.
     3. **`moldflow_solve_native_3d`**: runs (or loads verified) zero-Docker native ARM64 `OpenFOAM.app` 3D solve for `G0..G3`, writes `.mfield` + `reconciliation_3d.json` into active `.solidproj/03_tune/moldflow_3d_fields/`, updates SHA-256 manifest, and returns full 3-way reconciliation report!
   - Also add `solid-gen moldflow solve-3d` & `solid-gen moldflow export-meshbin` CLI commands.
3. **Update Seeded `.solidproj/` Projects & Octos Skill**:
   - Re-register the new `.meshbin`, `.mfield`, and `reconciliation_3d.json` files cleanly into `/Users/yuechen/solidworks/projects/AdoraNano_SO102.solidproj/` (and `AdoraNano_5k_Steel.solidproj/`) with 100% valid SHA-256 checksums!
   - Update `/Users/yuechen/.octos/skills/solid-gen/SKILL.md` documenting all **27 MCP tools** and Agent-First 3D viewport/moldflow voice/chat control examples.

---

## Deliverable 4: 5-Machine DevHub Parallel Verification & Report
1. Run 4-node DevHub parallel batch across **`ms001`–`ms004`** (`NI=19`, `LTO=false`, `GPU=0`, capped cores/RAM) executing all pure-Rust workspace crate tests + `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings!), cleaning up any staged temp dir in `~/devhub/tree` right after!
2. On M3 Max, verify live stdio `solid-mcp` v0.4.0 (`tools/list == 27`, live `viewport_control`, live `moldflow_drag_gate`, live `moldflow_solve_native_3d`, plus existing `project_load` & `sandbox_violation` checks).
3. Write comprehensive, strictly honest verification report to `/Users/yuechen/solidworks/out/ENGINE_V1_3_REPORT.md`.
