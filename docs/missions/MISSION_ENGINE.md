# Mission C.1 — Rust Generative Design, DFM, TCO, Delivery Pack & Octos MCP Engine (`sw-engine`)

You are running directly on **M3 Max (`mb-m3-pro`)** inside `/Users/yuechen/solidworks`. Execute end-to-end autonomously without asking questions.

## Hard Guardrails & 5-Machine Makepad DevHub Acceleration
1. **Master compute**: M3 Max (`mb-m3-pro`, 16C, 128 GB RAM, Rust `1.100.1`, full Metal GPU) is coordinator + 5th machine.
2. **ALL 4 DevHub CPU-only worker nodes (`ms001`, `ms002`, `ms003`, `ms004`) are LIVE in `devhub hubs`!**
   - **MUST actively fan out parallel crate tests / builds / clippy / multi-variant solves across `ms001`, `ms002`, `ms003`, `ms004` via `devhub job submit --batch`** to achieve ~5× speedup vs single-machine!
   - **Strict per-node guardrails**:
     - `ms001`, `ms002`, `ms003`: `--cores 6 --ram-gb 10`, `RAYON_NUM_THREADS=6`, `CARGO_PROFILE_RELEASE_LTO=false`, `slots.gpu=0`, `nice -n 19`.
     - `ms004` (co-hosts elastic Qwen4): `--cores 4 --ram-gb 6`, `RAYON_NUM_THREADS=4`, `CARGO_PROFILE_RELEASE_LTO=false`, `slots.gpu=0`, `nice -n 19`.
     - NEVER launch GPU/Metal workloads on `ms001`–`ms004`.
3. **Real engineering — ZERO placeholders**: Parse REAL files in `~/solidworks/refs/adora-nano/` and `~/solidworks/refs/SO-ARM102/`, and output REAL validated downstream files (`.3mf`, ISO 10303-21 `.step`, Office Open XML `.xlsx`, valid `.urdf`, `.zip`, `signoff_8gates.json`).

## Required Reading (Already on M3)
- `~/solidworks/docs/product/PRD_AND_ADR.md`
- `~/solidworks/docs/ux/HD_DESIGN_SPEC.md`

## Build Target: `~/solidworks/engine/` (Rust Workspace)
Create a clean, fast-compiling 6-crate Rust workspace:

1. **`solid-domain`**:
   - Strongly typed `serde` models matching ADR-01..ADR-08 & `HD_DESIGN_SPEC.md`: `DesignBrief`, `HardConstraints` (original 10-31 arm length locked, 460 mm base locked, zero exterior restyling, STS3250 servo, ≥300 g payload, ≤3.5 mm deflection, batch 200 → 1k–5k), `SpatialZone`, `ManufacturingProcess`, `CandidatePlan`, `ProposalSnapshot`, `DfmFinding`, `BomGroup`, `BomLineItem`, `CostRampPoint`, `GateCheck` (G1..G8), `DeliveryManifest`.
2. **`solid-ingest`**:
   - REAL parsers inspecting `~/solidworks/refs/adora-nano/` and `~/solidworks/refs/SO-ARM102/`:
     - Parse `adora_nano/adora_nano.urdf`: verify exact `460.0 mm` dual-arm spacing (`left_shoulder_fixed y=+0.23`, `right_shoulder_fixed y=-0.23`), extract arm link chain reach, verify head pan range.
     - Streaming ISO-10303-21 STEP entity scanner on `机械臂-1031.stp`, `机械臂底座塑胶3D-1202.stp`, `dz-gdb_2026-12-4.stp`, `jxbdz-wk-a_2026-12-4.stp` (counts `MANIFOLD_SOLID_BREP`, `ADVANCED_FACE`, `B_SPLINE_SURFACE_WITH_KNOTS`, `CYLINDRICAL_SURFACE`).
     - Verify `~/solidworks/refs/SO-ARM102/` assets & `机械臂底座BOM-1202.xls` / `源起之道（机械臂底座塑胶）产品排摸表  - .xls` checksums, populating the exact 28-part base catalog (13 internal non-cosmetic brackets `M11–M17`, 96 heat-set inserts `78× M3×8 + 18× M2×6`, 17 baseline steel molds `M01–M17`).
3. **`solid-physics`**:
   - Real Euler-Bernoulli multi-segment cantilever & dual-side bearing-supported beam stiffness + Von Mises safety factor + `STS3250` torque margin (`4.90 N·m`) + `352°` gimbal clearance solver under `300 g` payload:
     - Original `10-31`: ~`7.5 mm` deflection (fails `<= 3.5 mm`, fracture risk).
     - Plan A (`PET-CF`): ~`3.8 mm` (marginally misses `3.5 mm`).
     - Plan B (`CNC 6061` shoulder/upper-arm + SO-102 bearing ring + 3 Alu molds + 13 FDM brackets): **`~1.9 mm` (`<= 3.5 mm PASS`, `SF ≈ 3.1`, `-75%`)**.
     - Plan C (`Full CNC 6061`): ~`1.1 mm` (`SF ≈ 4.8`).
     - Plan D (`17 Steel Molds`): ~`2.4 mm` (`SF ≈ 2.5`).
4. **`solid-dfm-tco`**:
   - Exact single-source-of-truth Adora Nano small-batch TCO & DFM engine (`N ∈ [50..10000]`):
     - At `N = 200`: Plan B = **exact `¥1,680 / 台`** (`一、外观大壳 ¥937` [M02 `¥478 (¥410+¥68)` + M01/M04 `¥459 (¥385+¥74)`] + `二、高受力金属件 ¥460` [5 CNC parts `¥460` + reused base plate `¥0`] + `三、内部支架与标准件 ¥283` [13 FDM brackets `¥132` + 96 heat-set inserts & bearings `¥151`]).
     - Upfront molds: `3 sets Alu = ¥15.9 万` (`M01 ¥4.8万 + M02 Alu+Steel-Insert ¥8.2万 + M04 1+1 ¥2.9万`) vs Plan D `17 sets Steel = ¥52.0 万` (`¥3,250 / 台`) → saves **`¥36.1 万 (-69%)`** upfront and **`-48%`** unit TCO.
     - Inflection at **`~2,400 units`** (seamless zero-redraw STEP transition to `718H` permanent steel mold, reaching **`¥590 / 台`** at 5,000 units), plus aluminum 3,000-shot re-tooling penalty curve.
     - Interactive mutations: `dfm_apply_decision("m02_sliders", "alu_steel_insert" | "steel_718h")`, `dfm_apply_decision("m04_draft", "auto_draft_2deg")`, `bom_switch_process(group_id, process)`, `evaluate_8_gates()`.
5. **`solid-deliver`**:
   - Export REAL valid downstream files to `~/solidworks/out/adora_nano_delivery_pack/` AND `~/solidworks/out/adora_nano_delivery_pack.zip`:
     - `01_FDM_SLA/`: valid `.3mf` OPC ZIPs (`adora_internal_brackets_13pcs_PETCF.3mf` with 13 watertight manifold brackets on 256×256 build plate + `so102_rod_tolerance_plate_D6.0_6.2.3mf`).
     - `02_CNC_METAL/`: valid ISO-10303-21 `STEP AP242` (`arm_shoulder_upper_links_6061.step`) + `cnc_machining_checklist_tolerances.md`.
     - `03_MOLD_ALU_STEEL/`: valid `STEP AP242` (`shells_alu_and_steel_ready.step`) + valid Office Open XML `.xlsx` (`mold_quote_200_to_5k.xlsx`) + `dfm_sliders_and_draft_report.md`.
     - `04_BOM_AND_URDF/`: valid `.xlsx` (`adora_nano_upgraded_bom_inserts.xlsx` with 96 heat-set inserts & `¥1,680` reconciliation) + real updated `adora_nano_so102_upgraded.urdf` transformed directly from `~/solidworks/refs/adora-nano/adora_nano/adora_nano.urdf` (preserving exact `460 mm` spacing & reach, updating CNC link materials & STS3250 `4.90 N·m` effort).
     - `signoff_8gates.json`: verified 8-Gate certificate + SHA256 checksums of every exported file.
6. **`solid-cli` (`solid-gen`) & `solid-mcp` (Octos MCP Server)**:
   - `solid-gen`: subcommands `ingest`, `explore --batch N`, `dfm`, `bom`, `deliver --out ...`, `state --json`.
   - `solid-mcp`: stdio JSON-RPC 2.0 MCP server implementing `initialize`, `tools/list`, `tools/call` for all 8 tools in `HD_DESIGN_SPEC.md` (`brief_ingest`, `zones_update`, `explore_pareto`, `proposal_review`, `dfm_inspect`, `dfm_apply_decision`, `bom_switch_process`, `deliver_export_pack`).
   - Install non-invasive Octos skill at `~/.octos/skills/solid-gen/SKILL.md` documenting `solid-mcp` and `solid-gen`.

## Verification & Report
1. Build release binaries on M3 (`CARGO_PROFILE_RELEASE_LTO=false cargo build --release -j 8`).
2. Run full `cargo test` (>= 25 unit + integration tests covering real URDF/STEP ingest, physics, TCO/inflection, BOM exact sum, valid `.3mf/.step/.xlsx/.urdf/.zip`, and MCP JSON-RPC round-trip).
3. Run `solid-gen deliver --out ~/solidworks/out/adora_nano_delivery_pack` and validate every generated `.3mf`, `.xlsx`, `.urdf`, `.step`, `.zip` independently via Python (`zipfile`, `xml.etree.ElementTree`, STEP header/data check).
4. **Verify 5-machine Makepad DevHub parallel execution (`ms001`–`ms004` + M3)**: submit a real 4-node parallel batch via `DEVHUB_AGENT=solid-engine devhub job submit --batch -` running 4 independent test/verify tasks simultaneously across `ms001` (`--cores 6 --ram-gb 10`), `ms002` (`--cores 6 --ram-gb 10`), `ms003` (`--cores 6 --ram-gb 10`), and `ms004` (`--cores 4 --ram-gb 6`) while M3 runs the 5th task locally, record wall-clock timing & verify `0` GPU handles / safe RAM across all 4 Mac Studios.
5. Write a crisp verified report to `~/solidworks/out/ENGINE_REPORT.md` when completely done.
