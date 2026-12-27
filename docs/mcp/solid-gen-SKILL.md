---
name: solid-gen
description: Solid Studio v3.0 Universal Zero-Hardcoding Manufacturing Engine (`v3.0.0`) Rust engine (`solid-gen` CLI and `solid-mcp` stdio JSON-RPC 2.0 MCP server with 65 tools). Adds 7 v3.0 tools (`ADR-20..ADR-24`): Tool 59 `mdo_recommend_process_mix` (6-dim MDO + 5th process SLS/MJF PA12-GF `#26d0ce`), Tool 60 `fea_size_wall_anisotropic` (FDM 0° vs 90° 0.42×, SLA creep 0.45×, Mold anti-sink rib <= 0.6×wall, dial-gauge deflection), Tool 61 `datum_lock_and_offset` (pure-geometry Kåsa circle coaxial H7 bore + M3–M6 heat-set insert pre-bore + snap-fit + 3D spatial_pins with ZERO .urdf requirement), Tools 62–64 `assembly_verify_deformed_fit` / `assembly_monte_carlo_yield` (1,000-trial yield + Cpk) / `assembly_simulate_contact_fit` (12–25 N snap-fit + 24-frame zero-penetration path audit), Tool 65 `drawing_export_iso_2d_pdf` (real vector PDF 1.4 ISO 128 3-view + Section A-A 45° hatching), upgraded 5-process `export_process_deliverables` (zero fake `.nc`, CNC STEP + ISO 2D PDF, SLS `.3mf`, SLA `.ctb` + `.sld`, A4 Assembly Guide PDF, 8/8 gates), plus all 18 P0/P1 engineering audit fixes.
license: Apache-2.0
---

# `solid-gen` & `solid-mcp` v3.0 (`v3.0.0`) — 65-Tool Universal Multi-Process CAD, Anisotropic FEA, Pure-Geometry Datum Lock, 3-Layer Tolerance Fit, Vector ISO 2D PDF & Factory Manufacturing Engine

## Portable ARM64 Binaries & Wire Contracts (M3 Max)

- **MCP Server (stdio JSON-RPC 2.0, 65 tools)**: `/Users/yuechen/solidworks/out/bin/solid-mcp` (`v3.0.0`, `arm64`, `/usr/lib/libSystem.B.dylib` only)
- **CLI**: `/Users/yuechen/solidworks/out/bin/solid-gen` (`v3.0.0`, `arm64`, `/usr/lib/libSystem.B.dylib` only)
- **Native OCCT 8.0.2 Subprocess Helper (optional, auto-discovered)**: `/Users/yuechen/solidworks/out/bin/solid-occt-cli` (`inspect`, `tessellate`, `dfm-export`, `dfm-edit`)
- **Architecture & Verification Docs**:
  - `/Users/yuechen/solidworks/docs/product/PRD_AND_ADR.md` (`ADR-01..ADR-24`)
  - `/Users/yuechen/solidworks/out/V3_0_ENGINE_REPORT.md` (v3.0.0 + 18-point P0/P1 audit verification)
  - `/Users/yuechen/solidworks/out/V2_WIRE_CONTRACT.md` .. `/Users/yuechen/solidworks/out/V2_6_WIRE_CONTRACT.md`

```json
{
  "mcpServers": {
    "solid-gen": {
      "command": "/Users/yuechen/solidworks/out/bin/solid-mcp",
      "args": []
    }
  }
}
```

## Complete 65-Tool MCP Registry (`solid-mcp` v3.0.0)

- **Tools 1–8**: `brief_ingest`, `zones_update`, `explore_pareto`, `proposal_review`, `dfm_inspect`, `dfm_apply_decision`, `bom_switch_process`, `deliver_export_pack`
- **Tools 9–12**: `zoom_navigate`, `occt_apply_dfm_edit`, `moldflow_run_fast`, `moldflow_verify_3d_batch`
- **Tools 13–18 (`.solidproj/` Lifecycle)**: `project_new`, `project_load`, `project_save`, `project_save_as`, `project_close`, `project_status`
- **Tools 19–24 (Strict Sandboxed File-Ops)**: `fs_list`, `fs_read`, `fs_write`, `fs_import_asset`, `fs_move_or_copy`, `fs_delete`
- **Tools 25–27 (3D Viewport & Zero-Docker OpenFOAM 3D)**: `viewport_control`, `moldflow_drag_gate`, `moldflow_solve_native_3d`
- **Tools 28–31 (Direct 3D Print Bay, `confirmation_required` gate)**: `printer_list_devices`, `printer_slice_plate`, `printer_send_and_start`, `printer_control_status`
- **Tools 32–39 (ADR-15 Universal Assembly Engine & Real Makepad Fab `SBD1` Beads)**: `cad_load_assembly` (`.urdf`/`.stl`/`.stp`/`.3mf`, deterministic IDs, lossless `.meshbin`, honest `E_URDF_MISSING_MESH` / `E_CAD_IMPORT_FAILED`), `assembly_peel_explode`, `assembly_group_atomic`, `assembly_set_color_code`, `node_explore_options`, `node_commit_decision`, `fab_slice_beads`, `deliver_by_atomic_units`
- **Tools 40–45 (ADR-17 Multi-Process Physics Stages & ADR-18 Global Cost Allocator)**: `mold_analyze_demold`, `mold_simulate_dfm_morph`, `cnc_analyze_toolpath`, `sla_analyze_orientation`, `assembly_optimize_process_mix`, `assembly_evaluate_dfm_delta`
- **Tools 46–49 (ADR-19 Deep Mold Physics)**: `mold_material_library` (50 materials), `mold_simulate_packing_cooling`, `mold_simulate_warpage_fea`, `mold_verify_undercut_ejector`
- **Tools 50–53 (Native OCCT STEP/B-Rep & 3D Structural Load FEA)**: `cad_import_step`, `cad_apply_dfm_brep`, `fea_analyze_load` (default `pa66_gf30`, strict `E_UNKNOWN_MATERIAL`), `fea_compare_materials`
- **Tools 54–57 (5-Process Factory Deliverables, Print Queue, Autonomous Optimizer & Project Lifecycle)**:
  54. **`export_process_deliverables`** (`assembly_path?`, `batch_qty?: 200`, `out_dir?`, `unit_overrides?`, `material_id?: pc_abs`) — BOM-driven 5-process factory pack with ZERO fake `.nc`: `01_bom/procurement_bom.csv`, `02_fdm/*.gcode+*.sbd+*.beads+*.gcode.3mf`, `03_mold/mold_dfm_report.{md,html}` + faceted B-Rep `.step`/`.stl`, `04_cnc/*.step` + real vector ISO 128 2D `.pdf` drawings + setup sheet, `05_sla/*_supported.stl` (watertight `0` boundary edges) + synchronized `.sld` + `.ctb` + `sla_dfm_audit.json` + `sla_exposure_spec.json`, `06_sls_mjf/sls_mjf_pa12gf_nested.3mf` + powder checklist, `07_assembly/assembly_guide_a4.pdf`, unified 8/8 release gates, and 100%-indexed SHA-256 `manifest.json`.
  55. **`printer_dispatch_job`** (`file_path`, `printer_profile`, `mode`, `endpoint_url?`) — Full `G90`/`G91`/`M82`/`M83`/`G92` build-volume & extrusion validator (rejects comments-only and out-of-bounds G-code).
  56. **`octos_optimize_design`** (`assembly_path?`, `batch_qty?: 200`, `target_unit_cost_cny`, `min_load_kg`, `min_fos`, `locked_part_ids?`) — Single deterministic FEA evaluator across Plans A/B/C with strict lock preservation and closed tooling capex.
  57. **`project_lifecycle_op`** (`action: create|save_as|list|append_chat|read_chat`, ...) — Emits schema 3.0 `.solidproj` fully compatible with `project_load`; chat ops strictly isolate to `chat_history.json`.
- **Tool 58 (`SLD1` SLA Slicer)**:
  58. **`sla_slice_tiles`** — Pure-Rust true `SLD1` UV tile + 45°/135° laser hatch slicer with hollowing, honeycomb lattice, drain holes, and 3-algorithm photopolymer DFM audit.
- **Tools 59–65 (Solid Studio v3.0.0 — `ADR-20..ADR-24`, 100% Zero-Hardcoding & Zero `.urdf` Requirement)**:
  59. **`mdo_recommend_process_mix`** (`project_dir?`, `assembly_path?`, `initial_batch?: 100`, `scale_batch?: 5000`, `scenario_template?: general|cantilever_load|drop_enclosure|torque_drive|precision_optical`, `load_kg?`, `min_fos?: 2.0`, `surface_grade?: industrial|cosmetic_a_class|optical`, `budget_cap_cny?`, `locked_part_ids?`) — 6-dimension MDO process+material allocation with 5th process `SLS/MJF PA12-GF` (`#26d0ce`), 6-color closed-sum buckets, scale TCO curve, and automatic physics elimination.
  60. **`fea_size_wall_anisotropic`** (`mesh_path?`, `part_id?`, `scenario_template?`, `load_n?: 19.62`, `target_fos?: 2.0`, `max_deflection_mm?: 1.5`, `fixed_face_hint?`, `load_face_hint?`, `batch_qty?: 200`) — Reverse-sizes minimum safe wall thickness & anti-sink ribs across CNC (`>=0.8mm`), SLS/MJF (`0.92×`), Mold (`1.5–3.5mm`, `rib <= 0.6*wall`), FDM 0° vs 90° (`0.42×`), and SLA (`0.45×` creep) with single-source dial-gauge tip deflection.
  61. **`datum_lock_and_offset`** (`project_dir?`, `assembly_path?`, `spatial_pins?`) — Pure-geometry coaxial cylindrical bore/shaft detector (least-squares Kåsa circle fit -> ISO `H7` + `draft_forbidden=true`), planar mating flanges, automatic brass heat-set insert pre-bores (`M3 -> Ø4.6mm`, `M4 -> Ø5.6mm`), snap-fit ledges, cross-process offset table, and `03_tune/spatial_pins.json` persistence with 0 deleted-part residue.
  62. **`assembly_verify_deformed_fit`** (`project_dir?`, `assembly_path?`, `auto_compensate?: true`) — Layer-1 as-manufactured deformed static interference/gap audit with 3D hotspots and minimal non-datum single-side relief compensation.
  63. **`assembly_monte_carlo_yield`** (`project_dir?`, `assembly_path?`, `trials?: 1000`, `seed?: 20260300`) — Layer-2 deterministic 1,000-trial 3D tolerance stackup batch yield (`pre_fix` vs `post_fix`), Cpk, 20-bin histogram, and top variance contributors.
  64. **`assembly_simulate_contact_fit`** (`project_dir?`, `assembly_path?`, `load_kg?: 1.0`, `intermediate_frames?: 24`) — Layer-3 compliant cantilever snap-fit insertion/retention force (`12–25 N`), assembled + exploded + `N=24` intermediate frames zero-penetration path audit, and coupled tip drift.
  65. **`drawing_export_iso_2d_pdf`** (`input_path?`, `part_id?`, `out_pdf_path?`, `material_label?`, `finish_spec?`, `batch_qty?: 200`, `process_hint?`) — Pure-Rust vector PDF 1.4 ISO 128 engineering drawing generator (Front/Top views + Section A-A 45° cross-hatching, centerlines, dimensions, locked `H7` bore callouts, GD&T perpendicularity frame, `Ra 1.6`, and dynamic ISO 7200 Title Block).

### Mandatory Safety, Integrity & Non-Overwrite Rules
1. `project_new` & `project_save_as` strictly refuse occupied destinations (`E_DEST_EXISTS`) and never overwrite existing projects.
2. `cad_load_assembly` refuses missing URDF meshes (`E_URDF_MISSING_MESH`) and missing STEP/OCCT helper (`E_CAD_IMPORT_FAILED`) — never fabricates dummy cubes.
3. `printer_send_and_start` requires **8-Gate PASS + `first_layer_ok` + explicit `confirmed: true`** (`confirmation_required`).
4. `fs_*` requires an open `.solidproj` and enforces strict sandbox root jail (`sandbox_violation`).
5. `deliver_export_pack` and `export_process_deliverables` never auto-sign open DFM/pending blockers and match exact final archive SHA-256 digests.
