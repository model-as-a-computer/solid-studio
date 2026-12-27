# MISSION_ENGINE_V2_0 — ADR-15 Universal Zero-Hardcoding Assembly Engine + Real Makepad Fab Slicer/Beads (`solid-mcp` v0.6.0, 39 Tools)

> **Target Pane**: `w4:p1` (`/Users/yuechen/solidworks`)
> **Spec Authority**: `docs/product/PRD_AND_ADR.md` (`R15.1–R15.5`, `ADR-15`) & `docs/ux/HD_DESIGN_SPEC.md` (Section 八 `v2.0`)
> **5-Machine DevHub Guardrails**: Run CPU builds/tests cleanly across `ms001–ms003` (`<=6c / 10GB RAM`, `nice -n 19`, `CARGO_PROFILE_RELEASE_LTO=false`, `slots.gpu=0`) and M3 Max (`-j 8`, `LTO=false`). NEVER install packages on `ms001–ms004`; NEVER use Docker; NEVER touch `dsv41-serve`.

---

## 0. Mission Goal (Why v2.0 Exists)

User tested `v1.4` live and mandated two core upgrades:
1. **Zero Hardcoding — Universal Assembly Engine**: Load **ANY** `.urdf`, `.stp`/`.step`, or `.stl` (single part OR multi-part assembly) and dynamically extract its real hierarchy down to the **smallest washer/spacer**, compute real geometry metrics & multi-process quotes (`FDM / SLA / CNC / Mold / Standard`), support animated **Click-to-Peel / Explode**, user-defined **Indivisible Atomic Units (`不可分整体`)**, 5-color process / 3-color progress live rollup, and **deliver outputs strictly packaged by Manufacturing / Atomic Units**.
2. **Real Makepad Fab Extruded-Bead Slicing (`SBD1`)**: Link the **REAL pure-Rust Makepad Fab slicing crates** right here on M3 (`/Users/yuechen/devhub/tree/apps/apps/fab/{slicer,toolpath,gcode,settings,package}`) to slice ANY part's real STL mesh into genuine 3D extruded filament beads (outer/inner walls, Gyroid infill, overhang supports, rapid travel lines, nozzle XYZ per move, layer index, move index) and emit compact binary `*.beads` (`SBD1`) + `.gcode.3mf`!

---

## 1. Deliverables & Exact Technical Requirements

### 1.1 Universal Dynamic Assembly Loader (`solid-ingest` + `solid-domain`)
Add universal types in `solid-domain` (`#[derive(Clone, Debug, Serialize, Deserialize)]`):
- `ProcessKind`: `Mold`, `Cnc`, `Fdm`, `Sla`, `StandardHardware`
- `DecisionState`: `Pending`, `Exploring`, `Committed`
- `ColorCodeMode`: `Process`, `Progress`, `Material`
- `PeelViewMode`: `Full`, `Peel`, `Interior`, `Section`
- `PartGeometryMetrics`:
  - `bbox_min_mm: [f32; 3]`, `bbox_max_mm: [f32; 3]`, `bbox_size_mm: [f32; 3]`
  - `centroid_mm: [f32; 3]`
  - `volume_cm3: f64` (exact signed tetrahedron volume sum of real triangle mesh, `abs()`)
  - `surface_area_cm2: f64`
  - `tri_count: usize`
  - `overhang_ratio: f32` (fraction of downward-facing triangles with `normal.z < -0.707` above `z_min + 0.5mm`)
  - `is_thin_shell: bool`, `is_outer_cover: bool`, `is_tiny_hardware: bool` (auto-detect washers/nuts/spacers/pins via geometry: `volume_cm3 < 0.8` OR `max_dim_mm < 18.0 && min_dim_mm <= 4.0`, OR filename hint like `washer|spacer|nut|screw|bolt|bearing|垫片|螺母`)
- `ProcessOptionQuote`:
  - `process: ProcessKind`, `label: String`, `recommended: bool`
  - `unit_cost_cny: f64`, `tooling_cost_cny: f64`, `lead_time_label: String`
  - `print_time_min: Option<f64>`, `mass_g: f64`, `rationale: String`
  - Computed 100% mathematically from `PartGeometryMetrics` + `batch_qty` (ZERO hardcoded product tables!).
- `PartNode`:
  - `part_id: String`, `display_name: String`, `parent_id: Option<String>`
  - `source_mesh_path: String`, `meshbin_path: String` (world-space binary mesh for direct Metal GPU rendering!)
  - `unit_id: String`
  - `metrics: PartGeometryMetrics`
  - `peel_vector_mm: [f32; 3]` (computed geometrically from outer-shell / centroid radial + upward lift vectors so peeling opens top/outer shells cleanly upward/outward revealing interior parts!)
  - `peeled: bool`
  - `recommended_process: ProcessKind`, `assigned_process: ProcessKind`
  - `decision_state: DecisionState`
  - `options: Vec<ProcessOptionQuote>`
  - `rgba_process: [f32; 4]`, `rgba_progress: [f32; 4]`, `rgba_material: [f32; 4]`
- `ManufacturingUnit`:
  - `unit_id: String`, `display_name: String`
  - `locked_indivisible: bool` (user-defined atomic unit lock — e.g. single-mold shell group!)
  - `process: ProcessKind`
  - `part_ids: Vec<String>`
  - `committed_count: usize`, `total_count: usize`
  - `unit_cost_cny: f64`, `tooling_cost_cny: f64`
  - `deliverable_label: String`, `deliverable_ready: bool`
- `AssemblyRollup`:
  - `total_parts: usize`, `committed_parts: usize`, `exploring_parts: usize`, `pending_parts: usize`
  - `progress_pct: u8` (`((committed_parts as f64 / total_parts.max(1) as f64) * 100.0).round() as u8`)
  - `unit_count: usize`, `locked_atomic_count: usize`
  - `remaining_by_process: BTreeMap<String, usize>`
  - `total_unit_cost_cny: f64`, `total_tooling_cny: f64`
- `AssemblyGraph`:
  - `schema_version: String` (`"2.0"`), `source_path: String`, `source_format: String`, `assembly_name: String`, `batch_qty: u32`
  - `bbox_min_mm: [f32; 3]`, `bbox_max_mm: [f32; 3]`
  - `color_mode: ColorCodeMode`, `view_mode: PeelViewMode`, `peel_factor: f32`
  - `parts: Vec<PartNode>`, `units: Vec<ManufacturingUnit>`, `rollup: AssemblyRollup`

**Supported Input Formats (Zero Hardcoding!)**:
1. **`.urdf`**: Parse XML `<link>`, `<joint>`, `<origin xyz rpy>`, `<visual><geometry><mesh filename="..." scale="..."/>`, compute exact FK world transforms from root link, load every referenced `.stl` (binary & ASCII), bake world-space per-part `.meshbin` into `<out_dir>/meshes/<part_id>.meshbin`. (Keep exact scale handling: URDF meshes in meters converted cleanly to `mm` via `* 1000.0` when bbox < 5.0, or already mm if > 5.0 — detect units cleanly and log!).
2. **`.stl`** (single file OR directory of `.stl` files): Parse binary & ASCII STL in pure Rust; detect connected triangle components if multiple disjoint shells exist (up to e.g. 64 shells) OR treat single manifold mesh as 1-part assembly cleanly; auto-bake `.meshbin`, auto-compute `PartGeometryMetrics`, `options`, `peel_vector_mm`, and `units`.
3. **`.stp` / `.step`**: Invoke existing `solid-occt-cli` (when available) to extract individual B-Rep solid parts to `.stl`, then run the identical pure-Rust analyzer + `.meshbin` baker; if OCCT CLI unavailable, fallback cleanly with structured error or pure-Rust STEP entity summary.

**Compact Meshbin Format (`SM2B` / existing `v1` compatible)**:
- Check `solid-studio/src/viewport3d.rs`'s existing `.meshbin` parser (`u32 tri_count` + `f32` pos3/norm3 or `v2` header) and stay 100% compatible with the EXACT binary layout `viewport3d.rs` already reads (or document exact bytes in `out/V2_WIRE_CONTRACT.md` so `w4:p2` matches byte-for-byte!). Write `out/V2_WIRE_CONTRACT.md` immediately after finalizing structs!

### 1.2 Real Makepad Fab Slicer + 3D Extruded-Bead Binary (`SBD1`)
Link the **REAL pure-Rust Makepad Fab crates** from `/Users/yuechen/devhub/tree/apps/apps/fab/`:
- `makepad-fab-slicer = { path = "/Users/yuechen/devhub/tree/apps/apps/fab/slicer" }`
- `makepad-fab-toolpath = { path = "/Users/yuechen/devhub/tree/apps/apps/fab/toolpath" }`
- `makepad-fab-gcode = { path = "/Users/yuechen/devhub/tree/apps/apps/fab/gcode" }`
- `makepad-fab-settings = { path = "/Users/yuechen/devhub/tree/apps/apps/fab/settings" }`
- `makepad-fab-package = { path = "/Users/yuechen/devhub/tree/apps/apps/fab/package" }` *(optional if needed for `.gcode.3mf`)*

Implement `fab_slice_beads` in a dedicated pure-Rust module (e.g. `crates/solid-deliver/src/fab_beads.rs`):
1. Load ANY target part's `.stl` (or `.meshbin` triangles → `makepad_fab_slicer::mesh::Mesh`), center & seat cleanly on `z = 0` in millimeters (`mm`).
2. Run **real `makepad-fab-slicer` + `makepad-fab-toolpath::generate` + `makepad-fab-gcode`** with user/agent parameters:
   - `layer_height_mm` (default `0.20`), `nozzle_mm` (default `0.40`), `infill_pct` (default `20.0`), `infill_pattern` (`"gyroid"` / `"grid"` / `"triangles"`), `wall_loops` (default `2`), `support_enabled` (default `true`).
3. Extract real per-move records (`MoveRecord` / `Timeline` from `makepad-fab-gcode` or toolpath polylines) and write the exact compact **`SBD1` binary format**:
   - **48-byte Little-Endian Header**:
     - `[0..4]` `b"SBD1"`
     - `[4..8]` `version: u32 = 1`
     - `[8..12]` `layer_count: u32`
     - `[12..16]` `bead_count: u32`
     - `[16..20]` `layer_height_mm: f32`
     - `[20..24]` `nozzle_mm: f32`
     - `[24..36]` `bbox_min: [f32; 3]` (mm)
     - `[36..48]` `bbox_max: [f32; 3]` (mm)
   - **`bead_count` × 40-byte Little-Endian `BeadSeg` records**:
     - `[0..12]` `p0: [f32; 3]` (mm)
     - `[12..24]` `p1: [f32; 3]` (mm)
     - `[24..28]` `width_mm: f32`
     - `[28..32]` `height_mm: f32`
     - `[32..34]` `layer_idx: u16` (0-based)
     - `[34..36]` `move_in_layer: u16` (0-based sequential within layer)
     - `[36]` `role: u8` (`0=OuterWall, 1=InnerWall, 2=Infill, 3=Support, 4=Travel, 5=TopBottom, 6=SkirtBrim`)
     - `[37]` `kind: u8` (`0=Extrude, 1=Travel, 2=RetractZHop`)
     - `[38..40]` `speed_mm_s: u16`
4. Also emit real `.gcode` / `.gcode.3mf` alongside `*.beads`, and return exact JSON telemetry:
   `beads_path`, `gcode_path`, `gcode_3mf_path`, `layer_count`, `total_moves`, `layer_move_counts` (or active layer move count), `filament_g`, `print_time_min`, `material_cost_cny`, `has_overhang_supports`, `infill_pattern`, `slicer_engine: "makepad-fab-slicer+toolpath+gcode"`, `role_counts: { outer_wall, inner_wall, infill, support, travel, top_bottom }`.
   *(Verify in unit tests that real `outer_wall > 0`, `infill > 0` for Gyroid, and `travel > 0` on BOTH an Adora Nano bracket STL AND a freshly generated non-Adora procedural STL!)*

### 1.3 8 New Generic MCP Tools in `solid-mcp` (`v0.6.0`, Total = 39 Tools)
Keep ALL 31 existing tools working cleanly (backward-compatible), and add these **8 new universal `v2.0` tools**:
1. `cad_load_assembly` (`{ path, batch_qty?, out_dir? }`) → returns full `AssemblyGraph` JSON + `assembly_json_path`.
2. `assembly_peel_explode` (`{ view_mode?, peel_factor?, toggle_part_ids? }`) → updates `view_mode` / `peel_factor` / `peeled` flags and returns updated `AssemblyGraph` delta + per-part display offsets (`[dx,dy,dz]` in mm).
3. `assembly_group_atomic` (`{ unit_id?, unit_name, part_ids, locked_indivisible, process? }`) → creates/updates/locks/unlocks an indivisible atomic unit, moves `part_ids` into it, recomputes `AssemblyRollup`, returns updated `units` + `rollup`.
4. `assembly_set_color_code` (`{ mode }`) → sets `process` / `progress` / `material` color mode, returns updated per-part RGBA colors & legend.
5. `node_explore_options` (`{ part_id, batch_qty? }`) → returns full real-geometry analysis, 4-process quote cards, auto-detected hardware status, DFM flags, and `meshbin_path` for ANY part (including tiny washers!).
6. `node_commit_decision` (`{ part_id?, unit_id?, process, material?, state? }`) → commits process decision on a part (or entire unit), bubbles up real `AssemblyRollup` immediately, persists into active `.solidproj` if open.
7. `fab_slice_beads` (`{ part_id?, stl_path?, layer_height_mm?, infill_pct?, infill_pattern?, nozzle_mm?, wall_loops?, support_enabled?, out_dir? }`) → runs REAL Makepad Fab slicer/toolpath/gcode pipeline, outputs `*.beads` (`SBD1`) + `.gcode.3mf`, returns exact bead stats & file paths.
8. `deliver_by_atomic_units` (`{ out_dir? }`) → packages downstream outputs **strictly grouped by `ManufacturingUnit`** (`out/units/<unit_slug>/`: Mold STEP + Moldflow summary for Mold units, CNC STEP + tolerance card for CNC units, real Fab `.gcode.3mf` + `.beads` for FDM units, SLA resin layout for SLA units, standard procurement BOM CSV for StandardHardware units) + `units_manifest.json` with SHA-256 checksums!

### 1.4 Permanent Fix for Cross-Process `project.json` Safety
- In `solid-project`: add `#[serde(default)]` on any newly added fields (`assembly_graph_relpath`, `schema_v2`), preserve unknown JSON fields safely if encountered, and ensure `solid-mcp` `project_save` atomically persists `01_brief/assembly_graph.json` inside `.solidproj/` whenever an assembly is loaded!
- Document clearly in `out/V2_WIRE_CONTRACT.md` that `solid-studio` MUST write UI-only preferences to `<proj>.solidproj/studio_ui.json` and NEVER overwrite `project.json`.

### 1.5 Portable Release Binaries + Dual-CAD Zero-Hardcoding Proof
1. Build release binaries with `CARGO_PROFILE_RELEASE_LTO=false`:
   - `solid-mcp` (`v0.6.0`, 39 tools)
   - `solid-gen`
   Verify `otool -L` depends ONLY on Apple macOS system libs (`/usr/lib/libSystem.B.dylib`, etc. — 100% portable to any arm64 Mac!).
2. Run **DUAL-CAD Zero-Hardcoding Integration Tests** (`cargo test --workspace`):
   - **Model A**: Real `/Users/yuechen/dorobot/aisle-studio/data/adora_nano/adora_nano.urdf` (or wherever `adora_nano.urdf` lives on M3 — locate dynamically!) → real multi-part hierarchy, real `.meshbin` per part, atomic grouping, peel offsets, real Fab `SBD1` bead slicing of a real bracket STL, and 5-unit output packaging!
   - **Model B**: A **brand-new synthetic non-Adora 3-part mechanical assembly** (e.g. `test_drone_gimbal.stl` with a housing + motor mount + tiny 10mm×1.5mm M3 washer generated in test) → prove `cad_load_assembly` auto-detects the tiny washer as `StandardHardware`, computes realistic 4-process quotes from real geometry, slices the mount with real `makepad-fab-slicer` into `SBD1` beads (`outer_wall > 0`, `infill > 0`, `travel > 0`), locks an atomic unit, commits decisions with 100% exact rollup math, and exports packaged unit deliverables with **ZERO references to Adora Nano**!
3. Update `out/ENGINE_V2_0_REPORT.md` and `out/V2_WIRE_CONTRACT.md` with exact schemas, test counts, binary paths, and `otool -L` verification.
4. Update the `octos` skill file (`/Users/yuechen/.octos/skills/solid-gen/SKILL.md` and local copy in `docs/mcp/solid-gen-SKILL.md`) to document all **39 tools**.

---

## 2. Acceptance Checklist (Must ALL Pass Before Reporting Done)
- [ ] `out/V2_WIRE_CONTRACT.md` written early (with exact `SBD1` header/record bytes, `.meshbin` format, and all 8 new MCP tool JSON request/response schemas) so `w4:p2` aligns 100% byte-for-byte.
- [ ] `solid-mcp` reports exactly **39 tools** on `tools/list` (`v0.6.0`).
- [ ] Real `makepad-fab-slicer` + `makepad-fab-toolpath` + `makepad-fab-gcode` linked & producing genuine `SBD1` `.beads` files with `outer_wall > 0`, `infill > 0` (Gyroid), `travel > 0`, and real `.gcode.3mf`.
- [ ] Dual-CAD zero-hardcoding integration test passes on BOTH real `adora_nano.urdf` AND synthetic non-Adora multi-part `.stl` (including tiny M3 washer auto-detection!).
- [ ] `deliver_by_atomic_units` outputs strictly organized by `ManufacturingUnit` with verified SHA-256 `units_manifest.json`.
- [ ] `solid-project` preserves `project.json` integrity with `assembly_graph.json` persisted inside `.solidproj/`.
- [ ] Release binaries (`solid-mcp`, `solid-gen`) built with `LTO=false`, verified `otool -L` portable arm64, `0` stray processes on `ms001–ms004`.
- [ ] Report written to `out/ENGINE_V2_0_REPORT.md`.
