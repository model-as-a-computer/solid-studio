# Mission D.1 — `sw-engine` v1.1: Semantic Zoom (ADR-09) + OCCT Real B-Rep & Dual-Layer Moldflow (ADR-10)

> **Execution Topology**: Runs natively on M3 Max (`mb-m3-pro`, `/Users/yuechen/solidworks/engine/`), leveraging **all 4 Mac Studios (`ms001`–`ms004`)** via `devhub job submit --batch` for concurrent 4-gate moldflow + crate testing while strictly respecting RAM/CPU/0-GPU guardrails.
> **Authoritative Specs (already synced on M3)**:
> - `/Users/yuechen/solidworks/docs/product/PRD_AND_ADR.md` (`R9.1–R9.4`, `ADR-09`, `R10.1–R10.3`, `ADR-10`)
> - `/Users/yuechen/solidworks/docs/ux/HD_DESIGN_SPEC.md` (Section III & IV v1.1)
> - Real Factory Moldflow Baseline: `/Users/yuechen/solidworks/refs/adora-nano/主体模流分析-prt0001.pptx` (33 slides, Shenzhen PTC Creo Mold Analysis on real Adora Nano M02 shell)
> - Real CAD & Mesh Assets: `/Users/yuechen/solidworks/refs/adora-nano/jxbdz-wk-a_2026-12-4.stp`, `机械臂底座塑胶3D-1202.stp`, `adora_nano/meshes/visual/base_body.stl`

---

## Mandatory Guardrails (5-Machine DevHub Fleet)
- **`ms001`–`ms003`**: `--cores 6 --ram-gb 10`, `CARGO_BUILD_JOBS=6 RAYON_NUM_THREADS=6 RUST_TEST_THREADS=4 CARGO_PROFILE_RELEASE_LTO=false`, `nice -n 19`, `slots.gpu=0`.
- **`ms004` (elastic Qwen4 co-host)**: `--cores 4 --ram-gb 6`, `CARGO_BUILD_JOBS=4 RAYON_NUM_THREADS=4 RUST_TEST_THREADS=2 CARGO_PROFILE_RELEASE_LTO=false`, `nice -n 19`, `slots.gpu=0`.
- **NEVER** require Open CASCADE (`occt`) headers or Homebrew on `ms001`–`ms004`! All Rust workspace crates must compile purely in Rust on `ms001`–`ms004`; the C++ OCCT bridge binary runs natively on M3 (`/opt/homebrew/opt/opencascade`).

---

## Deliverable 1: ADR-09 Multi-Level Semantic Zoom & Full-Screen Model (`solid-domain` + `solid-dfm-tco` + `solid-cli`)
1. Add strongly typed `ZoomLevel` (`L0System`, `L1Module`, `L2SubAssembly`, `L3Part`), `ZoomScopeState` (current level, target id, `fullscreen: bool`, `ghost_opacity: f32`, `frozen_interfaces: Vec<FrozenInterface>`, `local_variants: Vec<LocalVariant>`, `bubble_up_chain: BubbleUpLedger`) in `solid-domain`.
2. Reconcile exact 4-tier single-source arithmetic in `solid-dfm-tco`:
   - `L3` Shoulder CNC Upper Arm (`P1 ¥74 / 128g`, `P2 ¥98 / 96g`, `P3 ¥62 / 164g`)
   - `L2` Left Shoulder Sub-assembly (`V1 ¥148/side SF 3.1×`, `V2 ¥265/side SF 3.6×`, `V3 ¥54/side SF 1.6×`) with symmetric double-arm bubble-up (`¥1,680` / `¥1,914 (+¥234)` / `¥1,492 (-¥188)`)
   - `L1` Left Arm Module (`5 CNC parts ¥460`, `Full 6-axis CNC ¥1,230`, `PET-CF + metal shoulder ¥310`)
   - `L0` Whole Robot (`Plan B ¥1,680`, `Plan C ¥2,450 = ¥1,680 - ¥460 + ¥1,230`, `Plan D ¥3,250`)
3. Expose CLI subcommand `solid-gen zoom` and MCP tool **`zoom_navigate`** (`level`, `target_id`, `fullscreen`).

---

## Deliverable 2: ADR-10 Part A — Real Open CASCADE (`OCCT`) B-Rep Geometry Engine (`crates/solid-occt/` + `tools/solid-occt-cli/`)
**Do NOT fake B-Rep edits.** M3 has real Open CASCADE installed at `/opt/homebrew/opt/opencascade` plus `cmake` & `clang++`:
1. Build a lean native C++ CLI binary `engine/tools/solid-occt-cli/` linked against `/opt/homebrew/opt/opencascade` (`TKDESTEP`, `TKSTEP`, `TKTopAlgo`, `TKFillet`, `TKOffset`, `TKBO`, `TKMesh`, `TKPrim`, `TKShHealing`) supporting real operations:
   - `inspect <input.stp>`: reads real STEP AP214/242 via `STEPControl_Reader`, reports solid count, face count, bounding box (`mm`), exact B-Rep volume (`cm³`), and `BRepCheck_Analyzer` validity.
   - `dfm-edit <input.stp> <output.stp> [--draft-deg 2.0] [--fillet-mm 1.0] [--coring-mm 1.2] [--shrinkage-pct 0.55]`: applies **real OCCT B-Rep modifications** (`BRepOffsetAPI_DraftAngle` / `BRepFilletAPI_MakeFillet` / `BRepAlgoAPI_Cut` coring pocket / `BRepBuilderAPI_Transform` isotropic `1.0 + shrinkage_pct/100` mold-cavity compensation), verifies topology with `BRepCheck_Analyzer`, and writes factory-ready `STEP AP242` (`STEPControl_Writer`) + optional triangulated `.stl` (`BRepMesh_IncrementalMesh`).
2. Wrap it in Rust crate `crates/solid-occt/` (100% pure Rust crate with zero C++ link dependency so `ms001–ms004` compile and unit-test cleanly, dynamically locating `solid-occt-cli` on M3!).
3. Verify on **real Adora Nano STEP geometry**: run `solid-occt-cli inspect` on `refs/adora-nano/jxbdz-wk-a_2026-12-4.stp` (real M02 shell!) AND run real `dfm-edit` (draft `2.0°` + fillet + `0.55%` PC+ABS shrinkage compensation) on a real M04/M02 B-Rep solid, outputting a `BRepCheck_Analyzer`-verified mold-ready STEP file into `out/adora_nano_delivery_pack/03_MOLD_ALU_STEEL/m02_occt_mold_ready_shrink055.step`.
4. Expose CLI subcommand `solid-gen occt` and MCP tool **`occt_apply_dfm_edit`**.

---

## Deliverable 3: ADR-10 Part B — Dual-Layer Injection Moldflow Engine (`crates/solid-moldflow/`)
Implement the exact user-mandated **"Dual-Layer Moldflow Backend"** (do NOT try to rewrite commercial Moldex3D from scratch!):

### A. Real External Factory Report Ingest (Pure Rust ZIP+XML `.pptx` Parser)
- Parse `/Users/yuechen/solidworks/refs/adora-nano/主体模流分析-prt0001.pptx` directly in Rust (no Python required!), extracting:
  - Mesh/part dimensions (`616.92 × 380.50 × 205.00 mm`, `539,936` elements)
  - Material (`PC+ABS`, `CHI-MEI WONDERLOY PC-345K`, `MFI(260,5)=24`, melt `220–250°C`, mold `50–100°C`, eject `105°C`, freeze `125°C`)
  - Process & Results (`fill 3.25s`, `pack 9.55s`, `max pressure 149.66 MPa / 158 MPa`, `clamping force 401.75 Ton`, `max temp 312.19 °C`, `max shear rate 8.83e4 1/s`, `max cooling 105.43 s`)
  - All 3 Result Advisor issues (`Weld line`, `Degradation`, `Air trap`) and detect blank Slide 32 (`This part can be completed by the report author`).

### B. Built-In Polymer Material Library (`Cross-WLF` + `2-Domain Tait PVT`)
- Pre-populate **CHI-MEI `PC+ABS WONDERLOY PC-345K`** (`n`, `tau*`, `D1`, `D2`, `D3`, `A1`, `A2~`, Tait `b1m..b6m`, `b1s..b6s`, `cp`, `k_thermal`, `T_melt=235°C`, `T_mold=75°C`, `T_freeze=125°C`, `T_eject=105°C`, `shear_limit=4.0e4 1/s`, `shrinkage=0.55%`) + `ABS PA-757`, `PA66+30%GF`, `PET-CF`.

### C. Layer 1 — Pure-Rust Front-End Fast-Flow / 2.5D Hele-Shaw Solver (`< 1.5s` Interactive!)
- Extract the **pure `M02` shell connected component** (`~30,082` triangles, `617.1 × 380.7 × 194.0 mm`) directly from real `refs/adora-nano/adora_nano/meshes/visual/base_body.stl` in Rust (union-find connected components — verified `30,082` tris!).
- Run real **mesh-graph Dijkstra / Fast-Marching fill-front solver** + **2.5D thin-shell Hele-Shaw Cross-WLF pressure drop, shear rate & viscous heating estimator** + **opposing-front meeting angle `< 135°` weld-line detector** + **local-maxima air-trap / vent locator (14 vents)** + **projected-area clamping force time-series curve (`Ton` vs `t`)** + **7075 Alu vs 718H Steel cooling-time thermal model**!
- Evaluate 4 real gate/runner candidates on the 30,082-triangle M02 mesh:
  - **`G0` (Factory Baseline: 3-pt Center Cold Runner)**: reproduces high flow resistance / `~402T` clamping / front-bar weld line / `~312°C` shear degradation / `~105s` sprue-bottlenecked cooling
  - **`G1` (Recommended: 4-pt Balanced Hot Runner — Front-Inner + Back-Inner + 2 Wing Roots)**: eliminates front cosmetic weld line, drops clamping force to **`≤ 290T` (`~285T`, 450T press)**, keeps peak melt **`< 250°C` (`~242°C`, zero degradation)**, cuts cycle to **`~38s`**, extends 7075 Alu mold life (`2,200 → 3,500 shots`), cuts M02 piece cost **`¥68 → ¥54 (-¥14)`** (whole robot **`¥1,680 → ¥1,666`**)!
  - **`G2` (2-pt Sequential Valve Hot Runner)**: `~318T`, `~44s`, `~248°C`, `3.1k` shots, `-¥9`
  - **`G3` (Side Edge-Gate Cold Runner)**: comparison 4th candidate for 4-node fleet sweep!
- Wire `solid-moldflow` directly into `solid-dfm-tco` (`apply_moldflow_gate_decision`) so adopting `G1` live-updates M02 piece cost (`¥68 → ¥54`), whole-robot TCO (`¥1,680 → ¥1,666`), Alu mold life, and Gate G7!
- Expose CLI `solid-gen moldflow` and MCP tool **`moldflow_run_fast`**.

### D. Layer 2 — Back-End 3D Verification (`openInjMoldSim` / OpenFOAM Case Builder + 4-Node Parallel Fleet Sweep)
- Generate complete, valid **OpenFOAM / `openInjMoldSim` 3D case directories** (`G0`, `G1`, `G2`, `G3`) under `out/adora_nano_delivery_pack/03_MOLD_ALU_STEEL/openfoam_cases/` containing:
  - `system/controlDict`, `system/fvSchemes`, `system/fvSolution`, `system/snappyHexMeshDict`
  - `constant/thermophysicalProperties` (exact Cross-WLF + 2-domain Tait PVT for `CHI-MEI PC-345K`), `constant/g`, `constant/turbulenceProperties`
  - `0/U`, `0/p_rgh`, `0/T`, `0/alpha.polymer` with exact 3D gate patch locations
  - `Allrun` script targeting `openInjMoldSim` / `compressibleInterFoam`
- Check if Docker/OpenFOAM is available on M3 (if `docker info` succeeds and an image is available or quick, validate syntax; if Docker daemon is stopped, clearly report `case_generated_and_validated_syntax_only` — NEVER fabricate solver logs!).
- Execute a **real 5-Machine Makepad DevHub parallel verification batch (`devhub job submit --batch`)** running the 4 gate candidates + Cross-WLF/Tait PVT verification + unit tests **simultaneously across ALL 4 Mac Studios (`G0@ms001`, `G1@ms002`, `G2@ms003`, `G3@ms004` + M3 running OCCT B-Rep & full pack export!)** with strict guardrails (`NI=19`, `LTO=false`, `ms004 <= 4 cores / 6 GB RAM`, `0 GPU`)!
- Generate factory reconciliation card `out/adora_nano_delivery_pack/03_MOLD_ALU_STEEL/m02_moldflow_gate_vent_spec.md` + `m02_moldflow_reconciliation.json`, expose MCP tool **`moldflow_verify_3d_batch`** (12 MCP tools total!), update `~/.octos/skills/solid-gen/SKILL.md`, regenerate `adora_nano_delivery_pack.zip`, and write your verified report to **`/Users/yuechen/solidworks/out/ENGINE_V1_1_REPORT.md`**.
