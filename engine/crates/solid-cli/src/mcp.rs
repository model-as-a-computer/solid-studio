mod access;
mod load;
mod study;
use crate::EngineSession;
use serde_json::{json, Value};
use solid_deliver::print_bay::PrintBayError;
use solid_dfm_tco::adora_reference::INFLECTION_VOLUME;
use solid_domain::{
    ColorCodeMode, DecisionState, GatePoint, OcctDfmEditRequest, PeelViewMode, ProcessKind, Stage,
    ViewportMode, ZoomLevel, ZoneKind,
};
use solid_moldflow::datum_lock::SpatialPinInput;
use solid_project::{default_projects_root, list_projects_in_workspace, ProjectError};
use std::path::{Path, PathBuf};

// These three tools also accept a mesh without an active Studio project.
// Reject malformed or unused settings before resolving or writing files.
fn mold_inputs(args:&Value)->Result<solid_domain::mold_inputs::MoldInputs,String>{
    let Some(v)=args.get("mold_inputs")else{return Ok(Default::default())};
    let m:solid_domain::mold_inputs::MoldInputs=serde_json::from_value(v.clone())
        .map_err(|e|format!("Invalid mold_inputs: {e}"))?;
    if !m.valid(){return Err("Invalid gate or cavity setting".into())}
    Ok(m)
}

fn mold_inputs_schema()->Value{
    json!({"type":"object","additionalProperties":false,"required":["tool","cavities"],
        "properties":{"tool":{"enum":["Alu7075","P20","Steel718H"]},"cavities":{"type":"integer","minimum":1,"maximum":16},
        "feed":{"type":["object","null"],"description":"Optional gate selection in mesh coordinates. Omitting feed uses the unlocated gate estimate.",
            "additionalProperties":false,"required":["candidate","mesh_sha256","gates"],
            "properties":{"candidate":{"type":"integer","minimum":0,"maximum":3},
                "mesh_sha256":{"type":"string","description":"Digest of the indexed member triangles in mm"},
                "gates":{"type":"array","minItems":2,"maxItems":5,"items":{"type":"object","additionalProperties":false,
                    "required":["face","point_mm","diameter_mm","delay_s"],"properties":{
                        "face":{"type":"integer","minimum":0},"point_mm":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}},
                        "diameter_mm":{"type":"number","minimum":0.4,"maximum":8},"delay_s":{"type":"number","minimum":0,"maximum":3}
                    }}}}}}})
}

fn check_mold_inputs(args:&Value,additional:&[&str])->Result<(),String>{
    for (key,value) in args.as_object().ok_or("Expected an object of mold settings")?{
        let k=key.as_str();
        if !["mesh_path","part_id","material_id"].contains(&k) && !additional.contains(&k){
            return Err(format!("Unknown mold setting {key}"))
        }
        let valid=match k {
            "mesh_path"|"part_id"|"material_id"|"out_dir"=>value.as_str().is_some_and(|v|!v.trim().is_empty()),
            "run_openfoam"|"write_openfoam_case"|"export_calculix_inp"|"run_calculix"=>value.is_boolean(),
            "batch_qty"=>value.as_u64().is_some_and(|n|(1..=1_000_000).contains(&n)),
            "cooling_layout"=>matches!(value.as_str(),Some("conformal"|"straight")),
            "mold_inputs"=>value.is_object(),
            "pull_axis"=>matches!(value.as_str(),Some("x"|"y"|"z")),
            _=>value.as_f64().is_some_and(f64::is_finite),
        };
        if !valid{return Err(format!("Invalid mold setting {key}"))}
    }
    Ok(())
}

enum ToolError {
    Plain(String),
    Structured(Value),
}

impl From<String> for ToolError {
    fn from(s: String) -> Self {
        // Extract structured `E_*:` error code even if wrapped by outer display prefixes (e.g. `Missing required asset: E_URDF_MISSING_MESH: ...`)
        let candidate = s
            .strip_prefix("Missing required asset:")
            .map(str::trim)
            .unwrap_or(s.as_str());
        if let Some((code, rest)) = candidate.split_once(':') {
            let trimmed_code = code.trim();
            if trimmed_code.starts_with("E_")
                && trimmed_code
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            {
                let msg = rest.trim().to_string();
                return Self::Structured(json!({
                    "error_code": trimmed_code,
                    "error": msg,
                    "message": s,
                }));
            }
        }
        Self::Plain(s)
    }
}

impl From<&str> for ToolError {
    fn from(s: &str) -> Self {
        Self::Plain(s.to_string())
    }
}

impl From<ProjectError> for ToolError {
    fn from(e: ProjectError) -> Self {
        Self::Structured(e.to_structured_json())
    }
}

impl From<PrintBayError> for ToolError {
    fn from(e: PrintBayError) -> Self {
        Self::Structured(e.to_structured_json())
    }
}

/// Stateful JSON-RPC 2.0 MCP Server implementing `initialize`, `tools/list`, and `tools/call`
/// for all 65 v3.0 (`v3.0.0`) tools specified in `PRD_AND_ADR.md` (`ADR-01..ADR-24`) & `HD_DESIGN_SPEC.md`.
#[derive(Default)]
pub struct McpServer {
    pub session: EngineSession,
}

impl McpServer {
    pub fn tool_definitions() -> Value {
        let mut tools=json!([
            // ==================== 1..8: Core v1.0 Pipeline ====================
            {
                "name": "brief_ingest",
                "description": "Inspect any list of STEP, 3MF, URDF, XLS or XLSX references without replacing the assembly. The older robot template uses adora_dir and so102_dir instead.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "reference_paths": {"type":"array","items":{"type":"string"},"minItems":1,"uniqueItems":true,"description":"Local CAD and workbook files to inspect together. Values are read from saved cells and no formulas are evaluated."},
                        "adora_dir": { "type": "string", "description": "Path to adora-nano assets directory" },
                        "so102_dir": { "type": "string", "description": "Path to SO-ARM102 reference directory" },
                        "intent_text": { "type": "string", "description": "Natural language design brief" }
                    }
                }
            },
            {
                "name": "zones_update",
                "description": "Update three-color spatial constraint zones (preserve / avoid / grow) and semantic anchors.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "zone_kind": { "type": "string", "enum": ["preserve", "avoid", "grow"] },
                        "part_ids": { "type": "array", "items": { "type": "string" } },
                        "anchor": { "type": "string" },
                        "rule_text": { "type": "string" }
                    },
                    "required": ["zone_kind", "anchor"]
                }
            },
            {
                "name": "explore_pareto",
                "description": "Adora reference only. Explore 4 multi-process candidate plans (A/B/C/D) with Euler-Bernoulli stiffness, Von Mises SF, STS3250 torque margin, and volume-scaled TCO.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "batch_volume": { "type": "integer", "minimum": 20, "maximum": 10000 },
                        "payload_g": { "type": "number", "default": 300.0 },
                        "max_deflection_mm": { "type": "number", "default": 3.5 }
                    }
                }
            },
            {
                "name": "proposal_review",
                "description": "Adora reference only. Review active Octos structural proposal via ReviewStrip (preview_ghost / accept / decline).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "proposal_id": { "type": "string" },
                        "action": { "type": "string", "enum": ["preview_ghost", "accept", "decline"] }
                    },
                    "required": ["action"]
                }
            },
            {
                "name": "dfm_inspect",
                "description": "Adora reference only. Inspect plain-language 4-process DFM checks split into action_required (M02 sliders, M04 draft) and 16 quiet-pass items with 3D world coordinates.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "plan_id": { "type": "string", "default": "plan_b" },
                        "batch_volume": { "type": "integer", "minimum": 20, "maximum": 10000 }
                    }
                }
            },
            {
                "name": "dfm_apply_decision",
                "description": "Adora reference only. Apply interactive DFM decision (e.g. m02_sliders -> alu_steel_insert|steel_718h, m04_draft -> auto_draft_2deg) and update 8-Gate status, BOM, and active project dirty flag.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "finding_id": { "type": "string" },
                        "option_id": { "type": "string" }
                    },
                    "required": ["finding_id", "option_id"]
                }
            },
            {
                "name": "bom_switch_process",
                "description": "Adora reference only. Switch manufacturing process for any BOM line/group and recompute exact 6-item TCO reconciliation, 96 heat-set inserts, and 200->5k cost ramp curve.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "part_group_id": { "type": "string" },
                        "process": { "type": "string" },
                        "batch_volume": { "type": "integer", "minimum": 20, "maximum": 10000 }
                    },
                    "required": ["part_group_id", "process"]
                }
            },
            {
                "name": "deliver_export_pack",
                "description": "Adora example only. Export a draft ZIP and checklist. Unmeasured printing and machining checks stay open.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "output_dir": { "type": "string" }
                    },
                    "required": ["output_dir"]
                }
            },
            // ==================== 9..12: v1.1 Semantic Zoom + OCCT + Moldflow ====================
            {
                "name": "zoom_navigate",
                "description": "ADR-09 Multi-level Semantic Zoom navigation across L0 System -> L1 Module -> L2 Sub-assembly -> L3 Part with fullscreen toggle, 15% frosted ghost context, auto-frozen interfaces, and exact 4-tier bubble-up TCO ledger.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "level": { "type": "string", "enum": ["L0", "L1", "L2", "L3", "l0_system", "l1_module", "l2_sub_assembly", "l3_part"] },
                        "target_id": { "type": "string" },
                        "fullscreen": { "type": "boolean", "default": false },
                        "variant_id": { "type": "string" }
                    },
                    "required": ["level"]
                }
            },
            {
                "name": "occt_apply_dfm_edit",
                "description": "Edit one selected STEP solid. Validates the requested operations, reopens the result with OCCT and publishes to unused output paths.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "step_path": { "type": "string" },
                        "output_step_path": { "type": "string" },
                        "part_id": { "type": "string", "description": "STEP occurrence from cad_import_step" },
                        "input_sha256": { "type": "string", "description": "Original file digest from cad_import_step" },
                        "op": { "type": "string", "enum": ["draft", "fillet", "coring", "shrinkage", "all"] },
                        "params": {
                            "type": "object",
                            "properties": {
                                "draft_deg": { "type": "number" },
                                "fillet_mm": { "type": "number" },
                                "coring_mm": { "type": "number" },
                                "shrinkage_pct": { "type": "number" },
                                "output_stl": { "type": "string" }
                            }
                        }
                    },
                    "required": ["step_path"]
                }
            },
            {
                "name": "moldflow_run_fast",
                "description": "Screen M02 with nominal wall and volume. May use labelled synthetic geometry. Custom gates snap to mesh vertices, have no price and cannot be applied. Only G0-G3 reference runners can set a budget. This does not approve a release.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "part_id": { "type": "string", "default": "M02_bottom_shell" },
                        "resin_id": { "type": "string", "default": "pc_abs_pc345k" },
                        "candidate_id": { "type": "string", "default": "G1" },
                        "runner_kind": { "type": "string" },
                        "gates": { "type":"array", "minItems":1, "maxItems":64, "items":{
                            "type":"object",
                            "required":["id","label","pos_mm","diameter_mm","valve_delay_s"],
                            "properties":{
                                "id":{"type":"string","minLength":1}, "label":{"type":"string"},
                                "pos_mm":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3},
                                "diameter_mm":{"type":"number","minimum":0.4,"maximum":8},
                                "valve_delay_s":{"type":"number","minimum":0}
                            }
                        } },
                        "apply_decision": { "type": "boolean", "default": false }
                    }
                }
            },
            {
                "name": "moldflow_verify_3d_batch",
                "description": "Read-only M02 comparison. Supply recording_path and optionally tool_step and factory_pptx. Without recording_path export reference input templates. No volume solve or approval.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "part_id": { "type": "string", "default": "M02_bottom_shell" },
                        "resin_id": { "type": "string", "default": "pc_abs_pc345k" },
                        "recording_path":{"type":"string","description":"Local reconciliation_3d.json, with its mesh and projected fields."},
                        "factory_pptx":{"type":"string","description":"Optional factory report. Unrecognized chart scales remain null."},
                        "tool_step":{"type":"string","description":"Single M02 solid. Requires recording_path. Estimates are projected onto the full-size tool."},
                        "gate_candidates":{"type":"array","minItems":1,"uniqueItems":true,
                          "items":{"type":"string","enum":["G0","G1","G2","G3"]}},
                        "openfoam_out_dir": { "type": "string" }
                    }
                }
            },
            // ==================== 13..18: v1.2 Project Lifecycle (ADR-11) ====================
            {
                "name": "project_new",
                "description": "ADR-11 Create a new canonical .solidproj/ directory bundle (project.json, 01_brief..04_ship, snapshots, agent_log, .trash) and set it as the active project.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "name": { "type": "string", "description": "Human-readable project name" },
                        "root_dir": { "type": "string", "description": "Parent directory (defaults to ~/solidworks/projects)" },
                        "template": { "type": "string", "enum": ["adora_nano", "so102_shoulder_proto", "blank"], "default": "adora_nano" },
                        "force_discard_dirty": { "type": "boolean", "default": false }
                    },
                    "required": ["name"]
                }
            },
            {
                "name": "project_load",
                "description": "ADR-11 Load an existing .solidproj/ directory bundle, verify SHA-256 checksums of all tracked assets, enforce dirty guard on any open project, and restore full StudioState.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project_path": { "type": "string", "description": "Absolute path to <Project>.solidproj directory" },
                        "force_discard_dirty": { "type": "boolean", "default": false }
                    },
                    "required": ["project_path"]
                }
            },
            {
                "name": "project_save",
                "description": "ADR-11 Atomically persist current stage states and project.json (.tmp + rename), clear dirty flag, and optionally record a named snapshot under snapshots/.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "workspace": {"type":"object", "description":"Desktop revision with path, operation, base_sha256, project_id and design. Validates source, identity and previous manifest before committing."},
                        "snapshot_label": { "type": "string", "description": "Optional milestone snapshot label (e.g. 'v1.2_checkpoint')" }
                    }
                }
            },
            {
                "name": "project_save_as",
                "description": "ADR-11 Recursively clone the active .solidproj/ bundle (excluding .trash/) into an independent destination with a fresh project_id and switch active context.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "dest_path": { "type": "string", "description": "Destination .solidproj directory or parent folder" },
                        "new_name": { "type": "string", "description": "Name of the new independent project" }
                    },
                    "required": ["dest_path", "new_name"]
                }
            },
            {
                "name": "project_close",
                "description": "ADR-11 Close the active .solidproj/ project. Returns structured dirty_guard_required error with unsaved_summary if dirty and neither save_before_close nor force_discard is true.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "save_before_close": { "type": "boolean", "default": false },
                        "force_discard": { "type": "boolean", "default": false }
                    }
                }
            },
            {
                "name": "project_status",
                "description": "ADR-11 Inspect active project metadata, dirty/delivery_stale flags, stage file counts, recent snapshots, SHA-256 integrity summary, and optional workspace project cards.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "include_workspace_list": { "type": "boolean", "default": false },
                        "projects_root": { "type": "string" }
                    }
                }
            },
            // ==================== 19..24: v1.2 Sandboxed Agent File-Ops (ADR-11) ====================
            {
                "name": "fs_list",
                "description": "ADR-11 List files inside the active .solidproj/ sandbox, filterable by stage (all|brief|explore|tune|ship|snapshots|trash) and optional relative subfolder.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "stage": { "type": "string", "default": "all", "enum": ["all", "brief", "explore", "tune", "ship", "snapshots", "trash"] },
                        "rel_dir": { "type": "string" }
                    }
                }
            },
            {
                "name": "fs_read",
                "description": "ADR-11 Read a file strictly inside the active .solidproj/ sandbox. Returns UTF-8 text (bounded by max_bytes) or structured binary metadata (size, SHA-256, format magic) for CAD/Office/ZIP files.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "rel_path": { "type": "string" },
                        "max_bytes": { "type": "integer", "minimum": 64 }
                    },
                    "required": ["rel_path"]
                }
            },
            {
                "name": "fs_write",
                "description": "ADR-11 Atomically write a text/JSON/MD/URDF/OpenFOAM file inside the active .solidproj/ sandbox, updating project.json manifest, dirty/delivery_stale flags, and agent_log/audit.jsonl.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "rel_path": { "type": "string" },
                        "content": { "type": "string" },
                        "stage": { "type": "string", "enum": ["brief", "explore", "tune", "ship"] }
                    },
                    "required": ["rel_path", "content"]
                }
            },
            {
                "name": "fs_import_asset",
                "description": "ADR-11 Import an external file (STEP/URDF/PPTX/XLSX/3MF/ZIP) into a stage folder of the active .solidproj/ sandbox with SHA-256 verification and audit trail.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "source_abs_path": { "type": "string" },
                        "stage": { "type": "string", "enum": ["brief", "explore", "tune", "ship"] },
                        "copy_mode": { "type": "string", "enum": ["copy", "link"], "default": "copy" },
                        "rel_subpath": { "type": "string" }
                    },
                    "required": ["source_abs_path", "stage"]
                }
            },
            {
                "name": "fs_move_or_copy",
                "description": "ADR-11 Move or copy a file strictly inside the active .solidproj/ sandbox, updating project.json manifest and audit log.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "src_rel_path": { "type": "string" },
                        "dst_rel_path": { "type": "string" },
                        "mode": { "type": "string", "enum": ["move", "copy"], "default": "copy" }
                    },
                    "required": ["src_rel_path", "dst_rel_path"]
                }
            },
            {
                "name": "fs_delete",
                "description": "ADR-11 Soft-delete a file strictly inside the active .solidproj/ sandbox into .trash/ (NEVER hard delete!), or restore a trashed file when restore_from_trash=true.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "rel_path": { "type": "string", "description": "Relative file path to soft-delete, or trash_id/original path to restore" },
                        "restore_from_trash": { "type": "boolean", "default": false }
                    },
                    "required": ["rel_path"]
                }
            },
            // ==================== 25..27: v1.3 Interactive 3D Viewport & Native ARM64 OpenFOAM (ADR-12 & ADR-13) ====================
            {
                "name": "viewport_control",
                "description": "ADR-12 Drive native Metal 3D viewport camera preset, projection, X/Y/Z section plane ratio, scalar field visualization mode, fill playback ratio, and active candidate (synced to active .solidproj).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "camera_preset": { "type": "string", "enum": ["iso", "front", "side", "top", "back_wall", "section_front"] },
                        "projection": { "type": "string", "enum": ["perspective", "ortho"] },
                        "section_axis": { "type": "string", "enum": ["none", "x", "y", "z"] },
                        "section_ratio": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                        "field_mode": { "type": "string", "enum": ["solid", "section_fill", "wavefront", "temp", "pressure", "weld"] },
                        "playback_ratio": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                        "candidate_id": { "type": "string", "enum": ["G0", "G1", "G2", "G3"] }
                    }
                }
            },
            {
                "name": "moldflow_drag_gate",
                "description": "Compare surface filling G0-G3 for mesh_path or an active assembly member. Move one gate with pos_mm and a zero-based face. Returns planning estimates and optional per-vertex fields. Without a member the reference M02 tool remains available.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "part_id": { "type": "string" },
                        "mesh_path": { "type":"string" },
                        "mesh_sha256": { "type":"string" },
                        "face": { "type":"integer","minimum":0 },
                        "diameter_mm": { "type":"number","minimum":0.4,"maximum":8 },
                        "layout": { "type":"object" },
                        "cavities": { "type":"integer","minimum":1,"maximum":16 },
                        "include_fields": { "type":"boolean","default":false },
                        "resin_id": { "type": "string", "default": "pc_abs_pc345k" },
                        "candidate_id": { "type": "string", "default": "G1", "enum": ["G0", "G1", "G2", "G3"] },
                        "gate_index": { "type": "integer", "minimum": 1, "maximum": 5 },
                        "pos_mm": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                        "delta_mm": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                        "apply_decision": { "type": "boolean", "default": false }
                    },
                    "required": ["gate_index"]
                }
            },
            {
                "name": "moldflow_solve_native_3d",
                "description": "M02 / PC-345K reference only. Load locally checked projection files or create a surface preview. Set force_rerun for a new constant-property VOF run. Cross-WLF and Tait fields are post-processing diagnostics. Does not modify the active project.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "part_id": { "type": "string", "default": "M02_bottom_shell" },
                        "resin_id": { "type": "string", "default": "pc_abs_pc345k" },
                        "candidates": { "type": "array", "items": { "type": "string" } },
                        "mesh_level": { "type": "string", "enum": ["standard"], "default": "standard" },
                        "out_dir": { "type": "string" },
                        "force_rerun": { "type": "boolean", "default": false }
                    }
                }
            },
            // ==================== 28..31: v1.4 Direct 3D Print Bay (ADR-14) ====================
            {
                "name": "printer_list_devices",
                "description": "ADR-14 List the isolated Fab virtual X1C and its four material trays. No LAN access.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "include_virtual": { "type": "boolean", "default": true }
                    }
                }
            },
            {
                "name": "printer_slice_plate",
                "description": "ADR-14 Full-size review plate using Makepad Fab. Select active assembly member IDs or omit for assigned FDM parts. Without a model, only original Adora references can be used. Rejects oversized or missing parts. A slice cannot authorize printing.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "part_ids": { "type": "array", "items": { "type": "string" }, "minItems": 1, "uniqueItems": true },
                        "printer_id": { "type": "string", "default": "bambu_x1c_virtual" },
                        "material": { "type": "string", "default": "PETG" },
                        "layer_height_mm": { "type": "number", "default": 0.20 },
                        "out_dir": { "type": "string" }
                    }
                }
            },
            {
                "name": "printer_send_and_start",
                "description": "ADR-14 Start a verified Bambu plate in Fab VirtualLink. Requires the issued plate path, manifest SHA-256, revision, compatible tray and explicit confirmation. Never contacts a physical machine.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "printer_id": { "type": "string", "default": "bambu_x1c_virtual" },
                        "plate_job_path": { "type": "string" },
                        "manifest_sha256": { "type": "string" },
                        "revision": { "type": "string" },
                        "ams_tray_index": { "type": "integer", "minimum": 1, "maximum": 4, "default": 1 },
                        "confirmed": { "type": "boolean", "default": false }
                    },
                    "required": ["printer_id", "plate_job_path", "manifest_sha256", "revision", "confirmed"]
                }
            },
            {
                "name": "printer_control_status",
                "description": "ADR-14 Read or control the active Fab virtual job. Advance to at least target_layer or omit it to run to completion. Reports actual observed progress.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "printer_id": { "type": "string", "default": "bambu_x1c_virtual" },
                        "action": { "type": "string", "enum": ["status", "advance_sim", "pause", "resume", "stop"], "default": "status" },
                        "target_layer": { "type": "integer", "minimum": 1 }
                    },
                    "required": ["printer_id", "action"]
                }
            },
            // ==================== 32..39: ADR-15 Universal Zero-Hardcoding Assembly & Real Fab Beads (v2.0) ====================
            {
                "name": "cad_load_assembly",
                "description": "ADR-15 Load external .urdf, .stp/.step, .3mf, or .stl (single, multi-shell, or directory) with zero hardcoding; extracts full hierarchy down to tiny washers, computes exact 3D metrics & 5-process quotes, bakes SM3D v2 .meshbin per part, and returns AssemblyGraph.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Path to .urdf, .stp/.step, .3mf, .stl, or directory of .stl files (alias: source_path)" },
                        "stl_unit_mm": {"type":"number","enum":[1,10,25.4,1000],"description":"Millimetres per STL coordinate, default 1. Other formats use their own declared units."},
                        "source_path": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 },
                        "batch_volume": { "type": "integer", "minimum": 1 },
                        "out_dir": { "type": "string" },
                        "assembly_name": { "type": "string" },
                        "project_name": { "type": "string" }
                    }
                }
            },
            {
                "name": "assembly_peel_explode",
                "description": "ADR-15 Drive Click-to-Peel / Explode animated shell reveal (full|peel|interior|section), peel_factor (0..1), or toggle individual peeled part_ids; returns per-part 3D offsets in mm.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "view_mode": { "type": "string", "enum": ["full", "peel", "interior", "section"] },
                        "mode": { "type": "string" },
                        "peel_factor": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                        "ratio": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                        "toggle_part_ids": { "type": "array", "items": { "type": "string" } },
                        "peeled_node_ids": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            {
                "name": "assembly_group_atomic",
                "description": "ADR-15 Create, update, lock, or unlock a user-defined indivisible ManufacturingUnit (Atomic Unit) containing selected part_ids and recompute whole-assembly rollup.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "unit_id": { "type": "string" },
                        "unit_name": { "type": "string" },
                        "part_ids": { "type": "array", "items": { "type": "string" } },
                        "node_ids": { "type": "array", "items": { "type": "string" } },
                        "locked_indivisible": { "type": "boolean", "default": true },
                        "action": { "type": "string", "enum": ["group", "ungroup"] },
                        "process": { "type": "string", "enum": ["mold", "cnc", "sls_mjf", "fdm", "sla", "standard_hardware"] },
                        "locked_process": { "type": "string" }
                    }
                }
            },
            {
                "name": "assembly_set_color_code",
                "description": "ADR-15 Switch whole-assembly 3D color-coding scheme (process: 5-color FDM/SLA/CNC/Mold/Standard | progress: 3-color Pending/Exploring/Committed | material) and return per-part RGBA + legend.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mode": { "type": "string", "enum": ["process", "progress", "material"] },
                        "scheme": { "type": "string", "enum": ["process", "progress", "material"] }
                    }
                }
            },
            {
                "name": "node_explore_options",
                "description": "ADR-15 Inspect real geometry metrics, auto-detected hardware status, DFM flags, meshbin path, and 5-process cost/lead-time quotes for ANY part (down to tiny washers).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "part_id": { "type": "string" },
                        "target_id": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1 },
                        "batch_volume": { "type": "integer", "minimum": 1 }
                    }
                }
            },
            {
                "name": "node_commit_decision",
                "description": "ADR-15 Commit manufacturing process & decision state (committed|exploring|pending) on a part or atomic unit, immediately bubbling up whole-assembly progress %, cost, and .solidproj state.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "part_id": { "type": "string" },
                        "target_id": { "type": "string" },
                        "unit_id": { "type": "string" },
                        "process": { "type": "string", "enum": ["mold", "cnc", "sls_mjf", "fdm", "sla", "standard_hardware"] },
                        "material": { "type": "string" },
                        "state": { "type": "string", "enum": ["committed", "exploring", "pending"], "default": "committed" },
                        "status": { "type": "string" }
                    },
                    "required": ["process"]
                }
            },
            {
                "name": "fab_slice_beads",
                "description": "ADR-15 Run the REAL Makepad Fab slicer/toolpath/gcode/package pipeline on ANY part or STL to generate genuine 3D extruded filament beads (outer/inner walls, Gyroid/Grid infill, overhang supports, travel) in compact SBD1 binary (*.beads) + Bambu .gcode.3mf.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "part_id": { "type": "string" },
                        "unit_id_or_node_id": { "type": "string" },
                        "stl_path": { "type": "string" },
                        "layer_height_mm": { "type": "number", "default": 0.20 },
                        "nozzle_mm": { "type": "number", "default": 0.40 },
                        "infill_pct": { "type": "number", "default": 20.0 },
                        "infill_pattern": { "type": "string", "default": "gyroid" },
                        "wall_loops": { "type": "integer", "default": 2 },
                        "support_enabled": { "type": "boolean", "default": true },
                        "out_dir": { "type": "string" }
                    }
                }
            },
            {
                "name": "deliver_by_atomic_units",
                "description": "ADR-15 Group draft files by manufacturing unit and hash every member. Invalid solids limit the whole package to inspection. Use a new or empty output directory.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "out_dir": { "type": "string" },
                        "output_dir": { "type": "string" },
                        "unit_ids": { "type": "array", "items": { "type": "string", "minLength": 1 }, "minItems": 1, "uniqueItems": true }
                    }
                }
            },
            // ==================== 40..45: ADR-17 & ADR-18 Universal Multi-Process Stages & Global Allocator (v2.1) ====================
            {
                "name": "mold_analyze_demold",
                "description": "ADR-17 View A: Real mesh draft-angle, parting line, area-weighted dual-ray undercut slider clustering, 8 ejector pins, steel & cavity comparisons, and 3 closed-arithmetic mold demold options (M-A/M-B/M-C) for ANY .stl or SM3D .meshbin.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "pull_axis": { "type": "string", "enum": ["x", "y", "z"] },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 },
                        "mold_steel": { "type": "string", "enum": ["al7075", "p20", "s718h"], "default": "al7075" },
                        "cavities": { "type": "integer", "enum": [1, 2], "default": 1 }
                    }
                }
            },
            {
                "name": "mold_simulate_dfm_morph",
                "description": "Four-stage mold geometry preview with remeasured fillets, draft, shell floor and optional through-slot. Checks slider estimates again on the finished mesh. Strength and cooling need separate studies. An explicit commit exports a faceted STEP and verifies its surfaces with OCCT.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "step_path": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 1000 },
                        "apply_fillet_mm": { "type": "number", "default": 2.5 },
                        "apply_draft_deg": { "type": "number", "default": 1.5 },
                        "remove_undercuts": { "type": "boolean", "default": true, "description": "Create a through-slot and recheck the remaining undercuts." },
                        "uniform_wall_mm": { "type": "number", "default": 2.2 },
                        "commit_step": { "type": "boolean", "default": false },
                        "out_dir": { "type": "string" }
                    }
                }
            },
            {
                "name": "cnc_analyze_toolpath",
                "description": "ADR-17 Standalone 5-Axis vs 3-Axis CNC analysis: stock removal estimate, corner measurements and A/C approach directions. Compares ball-end cutter and cylindrical holder sweeps at sampled contacts per method. No linking moves, fixture proof or machine code.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 },
                        "material": { "type": "string", "enum": ["al6061", "al7075", "sus304"], "default": "al6061" },
                        "cutter_diameter_mm": { "type": "number", "default": 6.0 },
                        "enlarge_fillet_mm": { "type": "number", "default": 3.0 }
                    }
                }
            },
            {
                "name": "sla_analyze_orientation",
                "description": "Compare S-A/S-B/S-C with the production mask slicer. Reports actual layers, contact tips, measured resin and drains for each sliceable pose, excluded poses, and any residual suction. Estimates use the common engineering-resin planning rate.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 },
                        "layer_thickness_mm": { "type": "number", "default": 0.05 },
                        "wall_thickness_mm": { "type": "number", "default": 2.0 },
                        "resin_type": { "type": "string", "default": "tough_engineering" }
                    }
                }
            },
            {
                "name": "assembly_optimize_process_mix",
                "description": "ADR-18 Global batch & cost-driven process allocator across ANY AssemblyGraph: respects locked atomic units and min_safety_factor, ranks 80/20 Pareto units summing to 100%, and computes 3-curve Ramp-Up TCO crossover table (50..5000).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "assembly_json_path": { "type": "string" },
                        "project_dir": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 },
                        "strategy": { "type": "string", "enum": ["zero_mold", "balanced_optimal", "steel_mass"], "default": "balanced_optimal" },
                        "target_unit_budget_cny": { "type": "number" },
                        "min_safety_factor": { "type": "number", "default": 1.8 }
                    }
                }
            },
            {
                "name": "assembly_evaluate_dfm_delta",
                "description": "ADR-18 Before-vs-After DFM design-change ledger & strength safety guardrail verification aggregating applied and pending unit/tooling savings across ANY AssemblyGraph.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project_dir": { "type": "string" },
                        "assembly_json_path": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1 }
                    }
                }
            },
            // ==================== 46..49: ADR-19 Mold Physics Depth (v2.2) ====================
            {
                "name": "mold_material_library",
                "description": "ADR-19 50-material engineering plastics, FDM filaments, SLA photopolymers & aluminum reference library with Cross-WLF rheology, 2-Domain Tait PVT, anisotropic shrinkage, thermal & mechanical data. Supports list, get, and recommend.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["list", "get", "recommend"], "default": "list" },
                        "material_id": { "type": "string" },
                        "category": { "type": "string", "enum": ["commodity", "engineering", "high_temp", "elastomer", "fdm", "sla", "metal_ref"] },
                        "query": { "type": "string" },
                        "min_yield_mpa": { "type": "number" },
                        "max_cost_cny_kg": { "type": "number" },
                        "process": { "type": "string", "enum": ["mold", "fdm", "sla", "cnc"] }
                    }
                }
            },
            {
                "name": "mold_simulate_packing_cooling",
                "description": "ADR-19 Estimated packing pressure, shrinkage, sink marks and transient cooling for both layouts. Optional OpenFOAM dictionary template. Native CHT execution is unavailable.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_sha256": { "type": "string", "description":"Required with studio_revision" },
                        "studio_revision": { "type": "string", "description":"Required with mesh_sha256" },
                        "mesh_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "material_id": { "type": "string", "default": "pc_abs" },
                        "mold_inputs": mold_inputs_schema(),
                        "packing_pressure_mpa": { "type": "number", "minimum": 15, "maximum": 160, "default": 65.0 },
                        "coolant_inlet_c": { "type": "number", "minimum": 8, "maximum": 90, "default": 22.0 },
                        "coolant_flow_lpm": { "type": "number", "minimum": 1, "maximum": 30, "default": 6.0 },
                        "cooling_layout": { "type": "string", "enum": ["conformal", "straight"], "default": "conformal" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 1000 },
                        "write_openfoam_case": { "type": "boolean", "default": false },
                        "run_openfoam": { "type": "boolean", "default": false, "enum": [false] },
                        "out_dir": { "type": "string" }
                    }
                }
            },
            {
                "name": "mold_simulate_warpage_fea",
                "description": "ADR-19 C3D8I warpage and flatness estimates with a same-load numerical comparison, full displacement field, and optional CalculiX C3D8I deck. If configured, compare every solved node with CalculiX. An explicit run_calculix requires the helper.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_sha256": { "type": "string", "description":"Required with studio_revision" },
                        "studio_revision": { "type": "string", "description":"Required with mesh_sha256" },
                        "mesh_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "material_id": { "type": "string", "default": "pc_abs" },
                        "cooling_layout": { "type": "string", "enum": ["conformal", "straight"], "default": "conformal" },
                        "tolerance_mm": { "type": "number", "minimum": 0.02, "maximum": 10.0, "default": 0.50 },
                        "mold_inputs": mold_inputs_schema(),
                        "packing_pressure_mpa": { "type": "number", "minimum": 15, "maximum": 160, "default": 65.0 },
                        "coolant_inlet_c": { "type": "number", "minimum": 8, "maximum": 90, "default": 22.0 },
                        "coolant_flow_lpm": { "type": "number", "minimum": 1, "maximum": 30, "default": 6.0 },
                        "run_calculix": { "type": "boolean" },
                        "export_calculix_inp": { "type": "boolean", "default": false },
                        "out_dir": { "type": "string" }
                    }
                }
            },
            {
                "name": "mold_verify_undercut_ejector",
                "description": "ADR-19 Pure-Rust BVH-accelerated dual-raycast (+pull/-pull) undercut detector, 3D slider-pocket stroke estimator, demold force calculator, and automated ejector pin stress & whitening-risk auditor (0.65 * sigma_y).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_sha256": { "type": "string", "description":"Required with studio_revision" },
                        "studio_revision": { "type": "string", "description":"Required with mesh_sha256" },
                        "mesh_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "pull_axis": { "type": "string", "enum": ["x", "y", "z"], "default": "z" },
                        "material_id": { "type": "string", "default": "pc_abs" },
                        "cooling_layout": { "type": "string", "enum": ["straight", "conformal"], "description":"Also check the selected Z-axis coolant channels" },
                        "pin_diameter_mm": { "type": "number", "minimum": 1.5, "maximum": 16, "default": 4.0 }
                    }
                }
            },
            // ==================== 50..53: Phase 2 (v2.3) OCCT STEP Import, True B-Rep DFM & 3D Structural FEA ====================
            {
                "name": "cad_import_step",
                "description": "Native OpenCASCADE (OCCT) STEP AP214/AP242 assembly importer with content-verified caching and per-occurrence B-Rep paths when unambiguous, per-part binary STL & SM3D v2 .meshbin baking, exact B-Rep volume/bbox/face counts, and universal AssemblyGraph classification.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Absolute path to .stp or .step file" },
                        "deflection_mm": { "type": "number", "minimum":0.05, "maximum":5.0, "default": 0.35 },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 },
                        "out_dir": { "type": "string" }
                    },
                    "required": ["path"]
                }
            },
            {
                "name": "cad_apply_dfm_brep",
                "description": "Modify one STEP solid with OCCT and reimport the result. Assemblies require part_id from cad_import_step. For mesh DFM, supply a component STL or meshbin.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "input_path": { "type": "string", "description": "Absolute path to .stp/.step or .stl/.meshbin" },
                        "part_id": { "type": "string", "description": "STEP occurrence ID from cad_import_step" },
                        "input_sha256": { "type": "string", "description": "Source digest from cad_import_step. Reject changes since selection." },
                        "process": { "type": "string", "enum": ["mold", "cnc", "sla", "fdm"], "default": "mold" },
                        "draft_deg": { "type": "number", "default": 0.0 },
                        "fillet_mm": { "type": "number", "default": 0.0 },
                        "shell_wall_mm": { "type": "number", "default": 0.0 },
                        "shrinkage_pct": { "type": "number", "default": 0.0 },
                        "cnc_corner_r_mm": { "type": "number", "default": 0.0 },
                        "out_dir": { "type": "string" }
                    },
                    "required": ["input_path"]
                }
            },
            {
                "name": "fea_analyze_load",
                "description": "Pure-Rust 3D Hex8 linear elastic structural load FEA solver (SSOR-PCG) computing nodal max displacement, element Cauchy/Von Mises stress, minimum Factor of Safety (FoS), fracture risk verdict, 3D hotspot coordinates, mass, stress heatmap samples, and optional CalculiX C3D8I .inp deck.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "material_id": { "type": "string", "default": "pa66_gf30" },
                        "load_n": { "type": "number", "default": 9.81 },
                        "load_axis": { "type": "string", "enum": ["-z", "+z", "-y", "+y", "-x", "+x"], "default": "-z" },
                        "fixed_end": { "type": "string", "enum": ["auto_root", "min_x", "max_x", "min_y", "max_y", "min_z", "max_z"], "default": "auto_root" },
                        "export_calculix_inp": { "type": "boolean", "default": false },
                        "out_dir": { "type": "string" }
                    }
                }
            },
            {
                "name": "fea_compare_materials",
                "description": "Multi-material structural FEA comparison sweeping candidate materials (default: pla_plus, abs_gp, pa66_gf30, al_6061_t6, al_7075_t6) under identical load & boundary conditions, returning ranked FoS, Von Mises stress, deflection, mass, unit cost, and the lowest-cost recommendation meeting the safety and optional displacement limits. Empty recommendation fields mean no candidate passed.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "materials": { "type": "array", "items": { "type": "string" } },
                        "load_n": { "type": "number", "default": 9.81 },
                        "load_axis": { "type": "string", "enum": ["-z", "+z", "-y", "+y", "-x", "+x"], "default": "-z" },
                        "fixed_end": { "type": "string", "enum": ["auto_root", "min_x", "max_x", "min_y", "max_y", "min_z", "max_z"], "default": "auto_root" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 },
                        "min_fos_req": { "type": "number", "default": 2.0 }
                    }
                }
            },
            // ==================== 54..57: Phase 3 (v2.4 / v1.0.0) Full Deliverables, Print Queue, Autonomous Optimizer & Project Lifecycle ====================
            {
                "name": "export_process_deliverables",
                "description": "Export a revision-bound inventory for assigned parts. Includes a BOM estimate, process-specific geometry and slicing artifacts, individual measurements, fit and load reports, and an assembly guide. Check every gate and file in manifest.json. Failed checks produce a draft. Open bodies are inspection-only. SLD and support files are references, and CNC has no production NC program.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "assembly_path": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 },
                        "out_dir": { "type": "string" },
                        "unit_overrides": { "type": "object" },
                        "workspace": { "type":"object", "description":"Captured Studio revision, confirmed IDs, manufacturing units, process controls and source fingerprint" },
                        "material_id": { "type": "string", "default": "pc_abs" }
                    }
                }
            },
            {
                "name": "printer_dispatch_job",
                "description": "Verify an issued artifact, profile and revision against the package manifest. Dispatch is virtual only. No network connection is made.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "printer_profile": { "type": "string", "enum": ["bambu_x1c", "klipper_voron", "formlabs_form4", "uniontech_sla"], "default": "bambu_x1c" },
                        "mode": { "type": "string", "enum": ["virtual_queue", "dry_run", "lan_endpoint"], "default": "virtual_queue" },
                        "endpoint_url": { "type": "string" },
                        "jobs_db_path": { "type": "string" },
                        "manifest_path": {"type":"string"},
                        "manifest_sha256": {"type":"string"},
                        "revision": {"type":"string"}
                    },
                    "required": ["file_path", "manifest_path", "manifest_sha256", "revision"]
                }
            },
            {
                "name": "octos_optimize_design",
                "description": "Autonomous multi-step generative design optimizer: runs 3D Hex8 FEA on load-bearing parts at min_load_kg, upgrades FoS<min_fos non-locked parts, optimizes global Pareto TCO process mix respecting locked_part_ids, evaluates Top-2 DFM cost-reduction levers, and returns 3 quantitative candidate plans (plan_a_cost_min, plan_b_balanced_star, plan_c_mass_steel).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "assembly_path": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 },
                        "target_unit_cost_cny": { "type": "number", "default": 10000.0 },
                        "min_load_kg": { "type": "number", "default": 1.0 },
                        "min_fos": { "type": "number", "default": 2.0 },
                        "locked_part_ids": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            {
                "name": "project_lifecycle_op",
                "description": "Full .solidproj project lifecycle & multi-turn chat persistence: create (never overwrites existing), save_as (clones excluding .trash), list, append_chat, and read_chat (chat ops strictly isolate to chat_history.json and NEVER touch project.json).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["create", "save_as", "list", "append_chat", "read_chat"] },
                        "project_name": { "type": "string" },
                        "source_path": { "type": "string" },
                        "project_dir": { "type": "string" },
                        "role": { "type": "string", "enum": ["user", "assistant", "system"] },
                        "content": { "type": "string" }
                    },
                    "required": ["action"]
                }
            },
            // ==================== v2.6 (v1.1.0): Tool 58 Pure-Rust True SLD1 SLA Tile & Laser Hatch Slicer ====================
            {
                "name": "sla_slice_tiles",
                "description": "Pure-Rust True SLD1 SLA Tile & Laser Hatch Slicer (parity with FDM SBD1): rotates & slices ANY .stl or SM3D .meshbin into 2D UV tile masks, performs 2 mm hollow shell erosion + open-cell hexagonal honeycomb lattice + real Ø4 mm drain-hole punching, runs 3-algorithm Photopolymer DFM audit (unsupported floating islands, suction cups before/after drain holes, per-layer peel force profile), emits compact RLE exposure rectangles (Bottom-Up 405nm MSLA) + border polylines & alternating 45°/135° laser scan vectors (Top-Down 355nm Laser SLA), and optionally serializes compact binary SLD1 (.sld).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_path": { "type": "string", "description": "Path to any .stl (binary/ASCII) or SM3D .meshbin" },
                        "part_id": { "type": "string", "description": "Optional part_id from active loaded assembly" },
                        "tilt_deg": { "type": "number", "default": 35.0 },
                        "layer_height_mm": { "type": "number", "default": 0.05 },
                        "hollow_enabled": { "type": "boolean", "default": true },
                        "wall_thickness_mm": { "type": "number", "default": 2.0 },
                        "lattice_infill": { "type": "boolean", "default": true },
                        "drain_holes_enabled": { "type": "boolean", "default": true },
                        "printer_arch": { "type": "string", "enum": ["bottom_up_msla", "top_down_laser"], "default": "bottom_up_msla" },
                        "out_sld_path": { "type": "string", "description": "Optional output path for binary SLD1 (.sld) file" }
                    }
                }
            },
            // ==================== v3.0.0 (ADR-20..ADR-24): Tools 59..65 ====================
            {
                "name": "mdo_recommend_process_mix",
                "description": "ADR-20 6-Dimension Multi-Disciplinary Process & Material Allocation Engine with 5th process SLS/MJF PA12-GF (#26d0ce): evaluates Strength/Fatigue, Geometric Detail, Tolerance, TCO at initial_batch & scale_batch, Lead Time, and Defect Risk on ANY assembly (zero .urdf required), automatically eliminating infeasible processes (e.g., SLA creep on sustained load, FDM on <0.4mm detail, Mold on low batch) with closed-sum 6-color bucket allocation.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project_dir": { "type": "string" },
                        "assembly_path": { "type": "string" },
                        "initial_batch": { "type": "integer", "minimum": 1, "default": 100 },
                        "scale_batch": { "type": "integer", "minimum": 1, "default": 5000 },
                        "scenario_template": { "type": "string", "enum": ["cantilever_load", "drop_enclosure", "torque_drive", "precision_optical", "general"], "default": "general" },
                        "load_kg": { "type": "number" },
                        "min_fos": { "type": "number", "default": 2.0 },
                        "surface_grade": { "type": "string", "enum": ["industrial", "cosmetic_a_class", "optical"], "default": "industrial" },
                        "budget_cap_cny": { "type": "number" },
                        "locked_part_ids": { "type": "array", "items": { "type": "string" } }
                    }
                }
            },
            {
                "name": "fea_size_wall_anisotropic",
                "description": "ADR-21 Anisotropic & Creep Reverse Wall/Rib Sizing FEA: runs real 3D Hex8 FEA baseline then iteratively reverse-sizes minimum safe wall thickness & anti-sink ribs across CNC 6061-T6 (>=0.8mm), SLS/MJF PA12-GF (0.92x), Mold PA66-GF30 (1.5-3.5mm, rib<=0.6*wall), FDM PA12-CF 0-deg flat vs 90-deg vertical (0.42x interlayer knockdown), and SLA Tough 2000 (0.45x static creep knockdown), reporting single-source dial-gauge tip deflection.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "mesh_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "scenario_template": { "type": "string", "enum": ["cantilever_load", "drop_enclosure", "fastener_clamp", "torque", "internal_pressure", "custom"], "default": "cantilever_load" },
                        "load_n": { "type": "number", "default": 19.62 },
                        "target_fos": { "type": "number", "default": 2.0 },
                        "max_deflection_mm": { "type": "number", "default": 1.5 },
                        "fixed_face_hint": { "type": "string" },
                        "load_face_hint": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 }
                    }
                }
            },
            {
                "name": "datum_lock_and_offset",
                "description": "Inspect measured bore, shaft and mating geometry, propose offsets and associate spatial comments. Studio previews are read-only. Save a workspace revision to persist pin recipes. Standalone legacy projects record their measurements in 03_tune/spatial_pins.json.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project_dir": { "type": "string" },
                        "assembly_path": { "type": "string" },
                        "spatial_pins": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "pin_id": { "type": "string" },
                                    "part_id": { "type": "string" },
                                    "xyz": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                                    "comment": { "type": "string" },
                                    "tolerance_override": { "type": "string" }
                                },
                                "required": ["part_id", "xyz", "comment"]
                            }
                        }
                    }
                }
            },
            {
                "name": "assembly_verify_deformed_fit",
                "description": "ADR-23 Layer 1 Deformed 3D Static Interference & Gap Audit: applies per-process manufacturing warpage/shrinkage/swell deformations to real part meshes, detects interferences (-mm) and loose gaps (+mm) with 3D hotspots, and computes minimal non-datum single-side relief compensations.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project_dir": { "type": "string" },
                        "assembly_path": { "type": "string" },
                        "auto_compensate": { "type": "boolean", "default": true }
                    }
                }
            },
            {
                "name": "assembly_monte_carlo_yield",
                "description": "Estimate joint yield using the same XYZ process error for each part across every affected interface per trial. Returns per-pair capability, minimum Cpk and a 20-bin histogram of the limiting gap. Both columns reflect the current geometry.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project_dir": { "type": "string" },
                        "assembly_path": { "type": "string" },
                        "trials": { "type": "integer", "minimum": 100, "maximum": 10000, "default": 1000 },
                        "seed": { "type": "integer", "minimum":0, "default": 20260300 }
                    }
                }
            },
            {
                "name": "assembly_simulate_contact_fit",
                "description": "Check an assembled pose, all sampled frames and continuous linear translations. The default inspection path moves parts outward. Supply translations_mm for a chosen linear path or joint_name for the full travel of one imported URDF joint. Other joints remain at zero. Tip drift is an estimate. Missing snap geometry produces no force result.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "project_dir": { "type": "string" },
                        "assembly_path": { "type": "string" },
                        "load_kg": { "type": "number", "default": 1.0 },
                        "joint_name":{"type":"string","description":"One movable URDF joint from joints.available. Mutually exclusive with translations_mm."},
                        "translations_mm":{"type":"object","description":"Map every part ID to its finish minus start displacement [X,Y,Z] in mm.",
                            "additionalProperties":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}}},
                        "intermediate_frames": { "type": "integer", "minimum": 8, "maximum": 48, "default": 24 }
                    }
                }
            },
            {
                "name": "drawing_export_iso_2d_pdf",
                "description": "Export an A3 vector drawing of a selected component with its actual dimensions, section, mesh digest and proposed fits. Supply a part_id for an active assembly or a STEP occurrence.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "input_path": { "type": "string" },
                        "part_id": { "type": "string" },
                        "out_pdf_path": { "type": "string" },
                        "material_label": { "type": "string" },
                        "finish_spec": { "type": "string" },
                        "batch_qty": { "type": "integer", "minimum": 1, "default": 200 },
                        "process_hint": { "type": "string", "enum": ["cnc", "mold", "sls_mjf", "fdm", "sla", "standard_hardware"] }
                    }
                }
            }
        ]);
        for tool in tools.as_array_mut().unwrap() {
            let name=tool["name"].as_str().unwrap_or("").to_string();
            if matches!(name.as_str(),"fea_analyze_load"|"fea_compare_materials"){
                load::schema(&mut tool["inputSchema"]["properties"],name=="fea_compare_materials");
            }
            if name=="fea_size_wall_anisotropic" {
                tool["inputSchema"]["properties"]["mechanical"]=json!({"type":"object","required":["boundary","materials"],
                    "description":"Boundary with scenario, force_axis, fixed and loaded face selectors, fdm_orientation_deg, max_deflection_mm, and materials with filament, powder and resin"});
            }
            if matches!(name.as_str(),"assembly_optimize_process_mix"|"assembly_evaluate_dfm_delta"){
                let fields=&mut tool["inputSchema"]["properties"];
                fields["mechanical_by_part"]=json!({"type":"object","description":"Load cases and grades for every manufactured member"});
                fields["load_kg"]=json!({"type":"number","minimum":0.01,"maximum":20,"default":1});
                fields["min_safety_factor"]=json!({"type":"number","minimum":1,"maximum":10,"default":1.8});
                fields["batch_qty"]["maximum"]=json!(1_000_000);
                if name=="assembly_evaluate_dfm_delta"{
                    fields["geometry_changes"]=json!({"type":"object","description":"Proposed replayable geometry edits by part ID. Only a matching issued STEP counts as applied."});
                }
            }
            if Self::studio_analysis(&name) {
                let fields=&mut tool["inputSchema"]["properties"];
                if matches!(name.as_str(),"fea_analyze_load"|"octos_optimize_design"|"mdo_recommend_process_mix"|"assembly_simulate_contact_fit"|"assembly_verify_deformed_fit"|"assembly_monte_carlo_yield") {
                    fields["mechanical_by_part"]=json!({"type":"object","description":"Static cases and material grades indexed by manufactured part ID"});
                }
                if matches!(name.as_str(),"assembly_verify_deformed_fit"|"assembly_monte_carlo_yield"|"assembly_simulate_contact_fit"){
                    fields["cooling_layout"]=json!({"type":"string","enum":["conformal","straight"],"default":"conformal"});
                    if name=="assembly_verify_deformed_fit"{
                        fields["trials"]=json!({"type":"integer","minimum":100,"maximum":10000,
                            "description":"Also sample this exact measured assembly. Results are in sampling."});
                        fields["seed"]=json!({"type":"integer","minimum":0});
                    }
                }
                if name=="datum_lock_and_offset" {fields["studio_finished"]=json!({"type":"boolean","description":"Inspect a replayed, already compensated revision"});}
                if matches!(name.as_str(),"octos_optimize_design"|"mdo_recommend_process_mix"){
                    fields["process_pool"]=json!({"type":"array","minItems":1,"uniqueItems":true,
                        "items":{"enum":["fdm","sls_mjf","sla","mold","cnc"]}});
                }
                if name=="octos_optimize_design" {fields["scale_batch"]=json!({"type":"integer","minimum":1});}
                fields["studio_processes"]=json!({"type":"object"});
                fields["geometry_changes"]=json!({"type":"object"});
                fields["studio_quotes"]=json!({"type":"object"});
                fields["studio_units"]=json!({"type":"array"});
                fields["studio_revision"]=json!({"type":"string"});
                fields["studio_source_sha256"]=json!({"type":"string"});
                fields["batch_qty"]=json!({"type":"integer","minimum":1});
            }
            for k in ["batch_qty","batch_volume","initial_batch","scale_batch"]{
                if let Some(field)=tool["inputSchema"]["properties"].get_mut(k){
                    field["maximum"]=json!(1_000_000);
                }
            }
        }
        tools
    }

    fn studio_analysis(name:&str)->bool{
        matches!(name,"fea_analyze_load"|"octos_optimize_design"|"mdo_recommend_process_mix"|"datum_lock_and_offset"|"assembly_verify_deformed_fit"
            |"assembly_monte_carlo_yield"|"assembly_simulate_contact_fit"|"drawing_export_iso_2d_pdf")
    }


    /// Handle a single JSON-RPC 2.0 message. Returns `None` for notifications (no `id`).
    pub fn handle_message(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

        if id.is_none() && method.starts_with("notifications/") {
            return None;
        }
        let req_id = id.unwrap_or(Value::Null);

        match method {
            "initialize" => Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "solid-mcp",
                        "version": "3.0.0"
                    }
                }
            })),
            "ping" => Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {}
            })),
            "tools/list" => Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "tools": Self::tool_definitions()
                }
            })),
            "tools/call" => {
                let tool_name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match self.dispatch_tool(tool_name, &args) {
                    Ok(payload) => {
                        let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
                        Some(json!({
                            "jsonrpc": "2.0",
                            "id": req_id,
                            "result": {
                                "content": [{ "type": "text", "text": text }],
                                "structuredContent": payload,
                                "isError": false
                            }
                        }))
                    }
                    Err(ToolError::Plain(err_msg)) => Some(json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{ "type": "text", "text": err_msg }],
                            "isError": true
                        }
                    })),
                    Err(ToolError::Structured(err_json)) => {
                        let text = serde_json::to_string_pretty(&err_json).unwrap_or_default();
                        Some(json!({
                            "jsonrpc": "2.0",
                            "id": req_id,
                            "result": {
                                "content": [{ "type": "text", "text": text }],
                                "structuredContent": err_json,
                                "isError": true
                            }
                        }))
                    }
                }
            }
            _ => Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {}", method)
                }
            })),
        }
    }

    fn dispatch_tool(&mut self, name:&str,args:&Value)->Result<Value,ToolError>{
        access::validate(name, args).map_err(ProjectError::SandboxViolation)?;
        // Validate at the shared boundary before conversion to u32. A bad
        // quantity must never wrap around or silently use another schedule.
        for key in ["batch_qty","batch_volume","initial_batch","scale_batch"]{
            if let Some(value)=args.get(key){
                if !value.as_u64().is_some_and(|n|(1..=1_000_000).contains(&n)){
                    return Err(format!("Expected {key} between 1 and 1,000,000").into());
                }
            }
        }
        if let Some(q)=args.get("batch_qty"){
            if ["initial_batch","batch_volume"].iter().any(|k|args.get(*k).is_some_and(|v|v!=q)){
                return Err("Contradictory assembly quantities".into())
            }
        }
        if matches!(name,"mold_simulate_packing_cooling"|"mold_simulate_warpage_fea"|"mold_verify_undercut_ejector")
            && (args.get("mesh_sha256").is_some() || args.get("studio_revision").is_some()){
            let mut body=args.clone();
            let meta=body.as_object_mut().ok_or("Expected mold inputs")?;
            let digest=meta.remove("mesh_sha256").ok_or("Missing mold mesh hash")?;
            let revision=meta.remove("studio_revision").filter(|s|s.as_str().is_some_and(|id|!id.is_empty()))
                .ok_or("Missing mold study revision")?;
            let mesh=Path::new(body["mesh_path"].as_str().ok_or("Missing mold mesh path")?);
            let matches=||->Result<(),String>{
                if digest!=solid_ingest::sha256_file(mesh).map_err(|e|e.to_string())?.1{
                    return Err("The selected mold mesh changed. Reload the model and retry.".into())
                }
                Ok(())
            };
            matches()?;
            let mut result=self.run_tool(name,&body)?;
            matches()?;
            result["studio_revision"]=revision;
            result["mesh_sha256"]=digest;
            return Ok(result)
        }
        if !Self::studio_analysis(name) || args.get("studio_processes").is_none() {
            return self.run_tool(name,args);
        }
        if name=="drawing_export_iso_2d_pdf" && ["input_path","path","mesh_path"].iter().any(|k|args.get(*k).is_some()) {
            return Err("Studio drawings require the selected assembly part".into());
        }
        if args.get("assembly_path").is_some() || args.get("project_dir").is_some(){
            return Err("Use the bound active assembly for Studio analysis".into());
        }
        use solid_deliver::release::{Revision,bind_assignments};
        let mut snapshot=self.session.assembly.clone().ok_or("Missing active assembly")?;
        snapshot.batch_qty=args["batch_qty"].as_u64().unwrap_or(200) as u32;
        let revision=Revision {
            revision:args["studio_revision"].as_str().ok_or("Missing revision")?.into(),
            source_sha256:args["studio_source_sha256"].as_str().ok_or("Missing source identity")?.into(),
            committed:Vec::new(),units:serde_json::from_value(args["studio_units"].clone()).map_err(|e|e.to_string())?,
            powder:"PA12".into(),fdm:Default::default(),load_kg:args["load_kg"].as_f64().unwrap_or(1.),settings:json!({"geometry_changes":args["geometry_changes"]}),
        };
        let processes=serde_json::from_value(args["studio_processes"].clone()).map_err(|e|e.to_string())?;
        bind_assignments(&mut snapshot,Some(&processes),Some(&revision))?;
        solid_deliver::release::apply_quotes(&mut snapshot,&args["studio_quotes"])?;
        let saved=self.session.assembly.replace(snapshot);
        // A revision-bound request is an inspection. In particular, the
        // legacy datum tool must not persist a preview over the last saved
        // pin recipe, even while looking at a project awaiting migration.
        let project=std::mem::take(&mut self.session.projects);
        let result=self.run_tool(name,args);
        self.session.projects=project;
        self.session.assembly=saved;
        result.map(|mut v|{v["studio_revision"]=json!(revision.revision);v})
    }

    fn run_tool(&mut self, name: &str, args: &Value) -> Result<Value, ToolError> {
        if matches!(name,"explore_pareto"|"proposal_review"|"dfm_inspect"|"dfm_apply_decision"|"bom_switch_process"|"deliver_export_pack") {
            self.session.require_reference()?;
        }
        match name {
            "brief_ingest" => {
                if let Some(value)=args.get("reference_paths"){
                    if args.get("adora_dir").is_some() || args.get("so102_dir").is_some(){
                        return Err("Choose reference_paths or a legacy template, not both".into())
                    }
                    let inputs=value.as_array().filter(|a|!a.is_empty()).ok_or("Provide at least one reference file")?;
                    let mut references=Vec::with_capacity(inputs.len());
                    for item in inputs{
                        let path=item.as_str().filter(|s|!s.trim().is_empty()).ok_or("Missing file path")?;
                        references.push(solid_ingest::references::Reference::collect(Path::new(path))?);
                    }
                    solid_ingest::references::validate_set(&references)?;
                    return Ok(json!({"stage":"brief","inspection_only":true,"references":references,
                        "intent_text":args["intent_text"].as_str().unwrap_or(""),"applied":false}));
                }
                let adora_dir = args.get("adora_dir").and_then(|v| v.as_str());
                let so102_dir = args.get("so102_dir").and_then(|v| v.as_str());
                let intent_text = args.get("intent_text").and_then(|v| v.as_str());
                let brief = self
                    .session
                    .run_brief_ingest(adora_dir, so102_dir, intent_text)?;
                Ok(json!({
                    "stage": "brief",
                    "brief": brief,
                    "gates": self.session.model.reference_checks(),
                }))
            }
            "zones_update" => {
                let kind_str = args
                    .get("zone_kind")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'zone_kind'")?;
                let kind = match kind_str.to_ascii_lowercase().as_str() {
                    "preserve" => ZoneKind::Preserve,
                    "avoid" => ZoneKind::Avoid,
                    "grow" => ZoneKind::Grow,
                    _ => return Err(format!("Invalid zone_kind '{}'", kind_str).into()),
                };
                let part_ids: Vec<String> = args
                    .get("part_ids")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let anchor = args
                    .get("anchor")
                    .and_then(|v| v.as_str())
                    .unwrap_or("@left_shoulder_mount")
                    .to_string();
                let rule_text = args
                    .get("rule_text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let zones = self.session.update_zone(kind, part_ids, anchor, rule_text)?;
                Ok(json!({
                    "viewport_mode": "zones",
                    "zones": zones,
                    "preserved_mount_locked": true,
                }))
            }
            "explore_pareto" => {
                // P1-17: Exploration is non-mutating — never overwrite session.model.batch_volume!
                let mut eval_model = self.session.model.clone();
                if let Some(n) = args.get("batch_volume").and_then(|v| v.as_u64()) {
                    eval_model
                        .set_batch_volume(n as u32)
                        .map_err(|e| e.to_string())?;
                }
                let payload_g = args
                    .get("payload_g")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(eval_model.constraints.min_payload_g);
                let max_def = args
                    .get("max_deflection_mm")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(eval_model.constraints.max_deflection_mm);
                let baseline = solid_physics::adora_reference::solve_variant_physics(
                    "orig_10_31",
                    payload_g,
                    &eval_model.constraints,
                );
                let candidates = eval_model.explore_pareto(payload_g, max_def);
                let rec_plan_id = candidates
                    .iter()
                    .find(|c| c.recommended)
                    .map(|c| c.id.clone());
                Ok(json!({
                    "stage": "explore",
                    "batch_volume": eval_model.batch_volume,
                    "inflection_volume": INFLECTION_VOLUME,
                    "baseline_10_31": baseline,
                    "candidates": candidates,
                    "recommended_plan_id": rec_plan_id,
                }))
            }
            "proposal_review" => {
                let pid = args
                    .get("proposal_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let action = args
                    .get("action")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'action'")?;
                let snap = self.session.review_proposal(pid, action)?;
                Ok(json!({
                    "proposal": snap,
                    "gates": self.session.model.reference_checks(),
                }))
            }
            "dfm_inspect" => {
                let plan_id = args
                    .get("plan_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("plan_b");
                if let Some(n) = args.get("batch_volume").and_then(|v| v.as_u64()) {
                    self.session
                        .model
                        .set_batch_volume(n as u32)
                        .map_err(|e| e.to_string())?;
                }
                self.session.active_stage = Stage::Tune;
                self.session.viewport_mode = ViewportMode::Dfm;
                let report = self.session.model.dfm_inspect(plan_id);
                Ok(json!({
                    "dfm": report,
                    "gates": self.session.model.reference_checks(),
                }))
            }
            "dfm_apply_decision" => {
                let finding_id = args
                    .get("finding_id")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'finding_id'")?;
                let option_id = args
                    .get("option_id")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'option_id'")?;
                let report = self.session.dfm_apply_decision(finding_id, option_id)?;
                let bom = self.session.model.compute_bom_ledger();
                let gates = self.session.model.reference_checks();
                Ok(json!({
                    "dfm": report,
                    "bom_unit_tco_cny": bom.unit_tco_cny,
                    "upfront_mold_cny": bom.upfront_mold_cny,
                    "gates": gates,
                }))
            }
            "bom_switch_process" => {
                let group_id = args
                    .get("part_group_id")
                    .or_else(|| args.get("group_id"))
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'part_group_id'")?;
                let process = args
                    .get("process")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'process'")?;
                let batch = args
                    .get("batch_volume")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u32);
                let bom = self
                    .session
                    .switch_bom_process_str(group_id, process, batch)?;
                let gates = self.session.model.reference_checks();
                Ok(json!({
                    "bom": bom,
                    "gates": gates,
                }))
            }
            "deliver_export_pack" => {
                let output_dir = args
                    .get("output_dir")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'output_dir'")?;
                let sync_urdf = args.get("sync_urdf_path").and_then(|v| v.as_str());
                let manifest = self.session.deliver(output_dir, sync_urdf)?;
                Ok(json!({
                    "manifest": manifest,
                }))
            }
            "zoom_navigate" => {
                let level_str = args
                    .get("level")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'level'")?;
                let level = ZoomLevel::from_str_loose(level_str)
                    .ok_or_else(|| format!("Invalid zoom level '{}'", level_str))?;
                let target_id = args.get("target_id").and_then(|v| v.as_str());
                let fullscreen = args
                    .get("fullscreen")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let variant_id = args.get("variant_id").and_then(|v| v.as_str());
                let scope = self
                    .session
                    .zoom_navigate(level, target_id, fullscreen, variant_id)?;
                Ok(json!({
                    "zoom": scope,
                }))
            }
            "occt_apply_dfm_edit" => {
                let step_path = args
                    .get("step_path")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'step_path'")?;
                let param=|v:&Value,k:&str|v.get(k).map(|x|x.as_str().filter(|s|!s.trim().is_empty())
                    .map(str::to_owned).ok_or_else(||format!("Expected a non-empty {k}"))).transpose();
                let selected=solid_occt::dfm_input(Path::new(step_path),param(args,"part_id")?.as_deref(),
                    param(args,"input_sha256")?.as_deref(),self.session.assembly.as_ref()).map_err(|e|e.to_string())?;
                let out_path=param(args,"output_step_path")?.unwrap_or_else(||{
                    let n=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
                    solid_domain::resolve_solidworks_home().join("out/dfm_exports").join(format!("occt-edited-{}-{n}.step",std::process::id())).display().to_string()
                });
                let op=param(args,"op")?.unwrap_or_else(||"all".into());
                if !matches!(op.as_str(),"all"|"draft"|"fillet"|"coring"|"shrinkage"){
                    return Err(format!("Unknown DFM operation {op}").into())
                }
                let p=args.get("params").unwrap_or(args);
                if !p.is_object(){return Err("Expected a params object".into())}
                let amount=|name:&str,k:&str,default:f64|->Result<Option<f64>,String>{
                    if op!="all" && op!=name{
                        if p.get(k).is_some(){return Err(format!("{k} is incompatible with operation {op}"))}
                        return Ok(None)
                    }
                    let v=p.get(k).map(|x|x.as_f64().ok_or_else(||format!("Expected a number for {k}"))).transpose()?;
                    if name=="coring" && op=="all" && v.is_none(){return Ok(None)}
                    let value=v.unwrap_or(default);
                    if op==name && value<=0.{return Err(format!("Expected positive {k}"))}
                    Ok(Some(value))
                };
                let req=OcctDfmEditRequest{
                    input_step:selected.display().to_string(),output_step:out_path,output_stl:param(p,"output_stl")?,
                    draft_deg:amount("draft","draft_deg",2.)?,fillet_mm:amount("fillet","fillet_mm",1.)?,
                    coring_mm:amount("coring","coring_mm",1.2)?,shrinkage_pct:amount("shrinkage","shrinkage_pct",0.55)?,
                };
                let res = self.session.run_occt_dfm_edit(&req)?;
                Ok(json!({
                    "occt_result": res,
                }))
            }
            "moldflow_run_fast" => {
                study::reference_part(args)?;
                let resin_id=study::text(args,"resin_id")?.unwrap_or("pc_abs_pc345k");
                let candidate_id=study::text(args,"candidate_id")?.unwrap_or("G1");
                let runner_kind=study::text(args,"runner_kind")?;
                let apply_decision = study::flag(args, "apply_decision")?;
                let custom_gates:Option<Vec<GatePoint>>=args.get("gates").map(|v|serde_json::from_value(v.clone())).transpose()
                    .map_err(|e|format!("Invalid reference gates: {e}"))?;
                if runner_kind.is_some()&&custom_gates.is_none(){return Err("A custom runner requires gate coordinates".into())}
                let result = self.session.run_moldflow_fast(
                    resin_id,
                    candidate_id,
                    custom_gates,
                    runner_kind,
                    apply_decision,
                )?;
                let bom = self.session.model.compute_bom_ledger();
                Ok(json!({
                    "moldflow": result,
                    "bom_unit_tco_cny": bom.unit_tco_cny,
                    "gates": self.session.model.reference_checks(),
                }))
            }
            "moldflow_verify_3d_batch" => Ok(study::batch(args)?),
            // ==================== ADR-11 Project Lifecycle ====================
            "project_new" => {
                let proj_name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'name'")?;
                let root_dir = args
                    .get("root_dir")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from)
                    .unwrap_or_else(default_projects_root);
                let template = args
                    .get("template")
                    .and_then(|v| v.as_str())
                    .unwrap_or("adora_nano");
                let force_discard = args
                    .get("force_discard_dirty")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let manifest =
                    self.session
                        .project_new(proj_name, &root_dir, template, force_discard)?;
                Ok(json!({
                    "project": manifest,
                    "status": self.session.project_status(),
                }))
            }
            "project_load" => {
                let project_path = args
                    .get("project_path")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'project_path'")?;
                let force_discard = args
                    .get("force_discard_dirty")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let (manifest, integrity) = self
                    .session
                    .project_load(Path::new(project_path), force_discard)?;
                Ok(json!({
                    "project": manifest,
                    "integrity": integrity,
                    "status": self.session.project_status(),
                }))
            }
            "project_save" => {
                if let Some(value) = args.get("workspace") {
                    let request = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
                    let mut receipt = self.session.projects.save_workspace(request)?;
                    if let Some(manifest) = self.session.projects.manifest.clone() {
                        self.session.sync_session_from_manifest(&manifest);
                        self.session.is_blank_project=true;
                    }
                    receipt["active_project_id"] = json!(self.session.project_status().project_id);
                    return Ok(receipt);
                }
                let label = args.get("snapshot_label").and_then(|v| v.as_str());
                let manifest = self.session.project_save(label)?;
                Ok(json!({
                    "project": manifest,
                    "status": self.session.project_status(),
                }))
            }
            "project_save_as" => {
                let dest_path = args
                    .get("dest_path")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'dest_path'")?;
                let new_name = args
                    .get("new_name")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'new_name'")?;
                let manifest = self
                    .session
                    .project_save_as(Path::new(dest_path), new_name)?;
                Ok(json!({
                    "project": manifest,
                    "status": self.session.project_status(),
                }))
            }
            "project_close" => {
                let save_before = args
                    .get("save_before_close")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let force_discard = args
                    .get("force_discard")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let report = self.session.project_close(save_before, force_discard)?;
                Ok(json!({
                    "closed": report,
                }))
            }
            "project_status" => {
                let st = self.session.project_status();
                let include_list = args
                    .get("include_workspace_list")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if include_list {
                    let root = args
                        .get("projects_root")
                        .and_then(|v| v.as_str())
                        .map(PathBuf::from)
                        .unwrap_or_else(default_projects_root);
                    let cards = list_projects_in_workspace(&root);
                    Ok(json!({
                        "status": st,
                        "workspace_projects": cards,
                    }))
                } else {
                    Ok(json!({
                        "status": st,
                    }))
                }
            }
            // ==================== ADR-11 Sandboxed Agent File-Ops ====================
            "fs_list" => {
                let stage = args.get("stage").and_then(|v| v.as_str()).unwrap_or("all");
                let rel_dir = args.get("rel_dir").and_then(|v| v.as_str());
                let entries = self.session.fs_list(stage, rel_dir)?;
                Ok(json!({
                    "stage": stage,
                    "count": entries.len(),
                    "entries": entries,
                }))
            }
            "fs_read" => {
                let rel_path = args
                    .get("rel_path")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'rel_path'")?;
                let max_bytes = args
                    .get("max_bytes")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize);
                let res = self.session.fs_read(rel_path, max_bytes)?;
                Ok(json!({
                    "file": res,
                }))
            }
            "fs_write" => {
                let rel_path = args
                    .get("rel_path")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'rel_path'")?;
                let content = args
                    .get("content")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'content'")?;
                let stage = args.get("stage").and_then(|v| v.as_str());
                let entry = self.session.fs_write(rel_path, content, stage)?;
                Ok(json!({
                    "entry": entry,
                    "status": self.session.project_status(),
                }))
            }
            "fs_import_asset" => {
                let source = args
                    .get("source_abs_path")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'source_abs_path'")?;
                let stage = args
                    .get("stage")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'stage'")?;
                let copy_mode = args
                    .get("copy_mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("copy");
                let rel_subpath = args.get("rel_subpath").and_then(|v| v.as_str());
                let entry = self.session.fs_import_asset(
                    Path::new(source),
                    stage,
                    copy_mode,
                    rel_subpath,
                    None,
                    None,
                )?;
                Ok(json!({
                    "entry": entry,
                    "status": self.session.project_status(),
                }))
            }
            "fs_move_or_copy" => {
                let src = args
                    .get("src_rel_path")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'src_rel_path'")?;
                let dst = args
                    .get("dst_rel_path")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'dst_rel_path'")?;
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("copy");
                let entry = self.session.fs_move_or_copy(src, dst, mode)?;
                Ok(json!({
                    "entry": entry,
                    "status": self.session.project_status(),
                }))
            }
            "fs_delete" => {
                let rel_path = args
                    .get("rel_path")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'rel_path'")?;
                let restore = args
                    .get("restore_from_trash")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let res = self.session.fs_delete(rel_path, restore)?;
                Ok(json!({
                    "result": res,
                    "status": self.session.project_status(),
                }))
            }
            // ==================== ADR-12 & ADR-13 Interactive 3D Viewport & Native OpenFOAM ====================
            "viewport_control" => {
                let camera_preset = study::text(args, "camera_preset")?;
                let projection = study::text(args, "projection")?;
                let section_axis = study::text(args, "section_axis")?;
                let section_ratio = study::optional_number(args, "section_ratio")?;
                let field_mode = study::text(args, "field_mode")?;
                let playback_ratio = study::optional_number(args, "playback_ratio")?;
                let candidate_id = study::text(args, "candidate_id")?;
                let vp = self.session.viewport_control(
                    camera_preset,
                    projection,
                    section_axis,
                    section_ratio,
                    field_mode,
                    playback_ratio,
                    candidate_id,
                )?;
                Ok(json!({
                    "viewport": vp,
                    "project_status": self.session.project_status(),
                }))
            }
            "moldflow_drag_gate" => {
                let resin_id = study::text(args, "resin_id")?.unwrap_or("pc_abs_pc345k");
                let candidate_id = study::text(args, "candidate_id")?.unwrap_or("G1");
                let gate_index = args["gate_index"].as_u64()
                    .filter(|n| (1..=5).contains(n)).ok_or("Expected gate_index from 1 to 5")? as usize;
                let pos_mm = study::vector(args, "pos_mm")?;
                let delta_mm = study::vector(args, "delta_mm")?;
                let apply_decision = study::flag(args, "apply_decision")?;
                let include_fields = study::flag(args, "include_fields")?;
                let part_id = study::text(args, "part_id")?;
                let mesh_path = study::text(args, "mesh_path")?;
                let member = part_id.is_some_and(|p| !matches!(p.to_ascii_lowercase().as_str(), "m02" | "m02_bottom_shell"));
                if mesh_path.is_some() || member {
                    use solid_moldflow::surface_fill::{Surface,Layout,METHOD};
                    if apply_decision{return Err("Surface estimates do not approve or modify a project".into());}
                    let path=if let Some(mesh)=mesh_path{
                        Path::new(mesh)
                    }else{
                        let p=self.session.assembly.as_ref().and_then(|a|a.parts.iter().find(|p|Some(p.part_id.as_str())==part_id))
                            .ok_or("Member not found in the active assembly")?;
                        Path::new(&p.meshbin_path)
                    };
                    let surface=Surface::from_path(path)?;
                    if args.get("mesh_sha256").is_some_and(|v|v!=&surface.mesh_sha256){
                        return Err("Filling mesh changed".into());
                    }
                    let mut layout=match args.get("layout"){
                        Some(val)=>serde_json::from_value::<Layout>(val.clone()).map_err(|e|e.to_string())?,
                        None=>surface.layout()?,
                    };
                    let i=match candidate_id{"G0"=>0,"G1"=>1,"G2"=>2,"G3"=>3,_=>return Err("Unsupported gate candidate".into())};
                    layout.selected=i;
                    let g=gate_index.checked_sub(1).and_then(|j|layout.gates[i].get_mut(j)).ok_or("Unknown gate number")?;
                    if args.get("delta_mm").is_some(){return Err("Surface edits require pos_mm and face".into());}
                    if args.get("pos_mm").is_some() || args.get("face").is_some(){
                        g.face=args["face"].as_u64().ok_or("Select the triangle using face")? as usize;
                        g.point_mm=pos_mm.ok_or("Missing or invalid pos_mm")?.map(|v|v as f32);
                    }
                    if let Some(d)=args.get("diameter_mm"){g.diameter_mm=d.as_f64().ok_or("Invalid diameter")? as f32;}
                    let cavities=args.get("cavities").map_or(Some(1),Value::as_u64).filter(|n|(1..=16).contains(n)).ok_or("Invalid cavities")? as u8;
                    let results=surface.compare(resin_id,cavities,&layout)?;
                    let mut v=json!({"method":METHOD,"verified_volume_solve":false,"mesh_sha256":surface.mesh_sha256,
                        "part_id":part_id,"layout":layout,"candidate_metrics":results.iter().map(|r|&r.metrics).collect::<Vec<_>>(),
                        "nodes":surface.nodes.len(),"thickness_mm":surface.thickness_mm,"area_mm2":surface.area_mm2});
                    if include_fields {
                        v["surface"]=json!({"vertices_mm":surface.nodes,"triangles":surface.triangles,
                            "fields":["arrival_s","front_temperature_c","cavity_pressure_mpa"],"solutions":results});
                    }
                    return Ok(v);
                }
                if include_fields || ["face", "layout", "cavities", "diameter_mm", "mesh_sha256"].iter()
                    .any(|key| args.get(*key).is_some())
                {
                    return Err("Surface options require a mesh_path or assembly member".into());
                }
                if pos_mm.is_some() == delta_mm.is_some() {
                    return Err("Reference moves need either pos_mm or delta_mm".into());
                }
                let res = self.session.moldflow_drag_gate(
                    resin_id,
                    candidate_id,
                    gate_index,
                    pos_mm,
                    delta_mm,
                    apply_decision,
                )?;
                Ok(json!({
                    "drag_result": res,
                    "project_status": self.session.project_status(),
                }))
            }
            "moldflow_solve_native_3d" => {
                let optional=|key:&str|args.get(key).map(|v|v.as_str().filter(|s|!s.trim().is_empty())
                    .ok_or_else(||format!("Expected {key} to be a nonempty string"))).transpose();
                let out_dir=optional("out_dir")?.map(PathBuf::from);
                let part_id=optional("part_id")?;
                let resin_id=optional("resin_id")?;
                if optional("mesh_level")?.is_some_and(|m|m!="standard") || args.get("mesh_path").is_some(){
                    return Err("Only the standard reference mesh is supported by this study".into())
                }
                let force_rerun=args.get("force_rerun").map(|v|v.as_bool().ok_or("Expected force_rerun to be a boolean")).transpose()?.unwrap_or(false);
                let candidates:Option<Vec<String>>=args.get("candidates").map(|v|serde_json::from_value(v.clone())).transpose().map_err(|e|e.to_string())?;
                let rep = self.session.moldflow_solve_native_3d(
                    out_dir.as_deref(),
                    force_rerun,
                    part_id,
                    resin_id,
                    candidates.as_deref(),
                )?;
                Ok(json!({
                    "reconciliation_3d": rep,
                    "openfoam_env": solid_moldflow::detect_openfoam_environment(),
                    "project_status": self.session.project_status(),
                }))
            }
            // ==================== ADR-14 Direct 3D Print Bay ====================
            "printer_list_devices" => {
                let include_virtual = args
                    .get("include_virtual")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let devices = self.session.printer_list_devices(include_virtual);
                Ok(json!({
                    "count": devices.len(),
                    "devices": devices,
                }))
            }
            "printer_slice_plate" => {
                let part_ids:Option<Vec<String>>=args.get("part_ids")
                    .map(|v|serde_json::from_value(v.clone())).transpose()
                    .map_err(|e|format!("Expected an array of distinct part IDs: {e}"))?;
                let text=|name:&str|args.get(name).map(|v|v.as_str().ok_or_else(||format!("Expected {name} as text"))).transpose();
                let printer_id=text("printer_id")?.unwrap_or("bambu_x1c_virtual");
                let material=text("material")?.unwrap_or("PETG");
                let layer_height_mm=args.get("layer_height_mm").map(|v|v.as_f64().ok_or("Expected a layer height in mm")).transpose()?.unwrap_or(0.2);
                let out_dir=text("out_dir")?.map(PathBuf::from);
                let manifest = self.session.printer_slice_plate(
                    part_ids.as_deref(),
                    printer_id,
                    material,
                    layer_height_mm,
                    out_dir.as_deref(),
                )?;
                Ok(json!({
                    "plate_manifest": manifest,
                    "project_status": self.session.project_status(),
                }))
            }
            "printer_send_and_start" => {
                let printer_id = args.get("printer_id").and_then(|v|v.as_str()).ok_or("Missing printer ID")?;
                let plate_job_path=args.get("plate_job_path").and_then(|v|v.as_str()).ok_or("Missing plate path")?;
                let ams_tray_index=args.get("ams_tray_index").map(|v|v.as_u64().ok_or("Expected an AMS tray number"))
                    .transpose()?.unwrap_or(1) as usize;
                let confirmed=args.get("confirmed").and_then(|v|v.as_bool()).unwrap_or(false);
                let approval=args["manifest_sha256"].as_str().zip(args["revision"].as_str());
                let job = self.session.printer_send_and_start(
                    printer_id,
                    plate_job_path,
                    ams_tray_index,
                    confirmed,
                    approval,
                )?;
                Ok(json!({
                    "job_status": job,
                }))
            }
            "printer_control_status" => {
                let printer_id=args.get("printer_id").and_then(|v|v.as_str()).ok_or("Missing printer ID")?;
                let action=args.get("action").and_then(|v|v.as_str()).ok_or("Missing printer action")?;
                let target_layer=args.get("target_layer").map(|v|v.as_u64().and_then(|n|u32::try_from(n).ok())
                    .filter(|&n|n>0).ok_or("Expected a positive layer number")).transpose()?;
                let job = self
                    .session
                    .printer_control_status(printer_id, action, target_layer)?;
                Ok(json!({
                    "job_status": job,
                }))
            }
            // ==================== ADR-15 Universal Zero-Hardcoding Assembly & Real Fab Beads ====================
            "cad_load_assembly" => {
                let path_str = args
                    .get("path")
                    .or_else(|| args.get("source_path"))
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'path' (or 'source_path')")?;
                let batch_qty = args
                    .get("batch_qty")
                    .or_else(|| args.get("batch_volume"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(200) as u32;
                let out_dir = args
                    .get("out_dir")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let asm_name = args
                    .get("assembly_name")
                    .or_else(|| args.get("project_name"))
                    .and_then(|v| v.as_str());
                let scale=match args.get("stl_unit_mm"){
                    Some(number)=>number.as_f64().ok_or("Invalid STL scale")?,
                    None=>1.,
                };
                let loaded = self.session.cad_load_assembly_units(
                    Path::new(path_str),
                    batch_qty,
                    out_dir.as_deref(),
                    asm_name,
                    scale,
                )?;
                Ok(json!({
                    "assembly": loaded.assembly,
                    "assembly_json_path": loaded.assembly_json_path.display().to_string(),
                    "meshes_dir": loaded.meshes_dir.display().to_string(),
                    "project_status": self.session.project_status(),
                }))
            }
            "assembly_peel_explode" => {
                let view_mode = args
                    .get("view_mode")
                    .or_else(|| args.get("mode"))
                    .and_then(|v| v.as_str())
                    .map(|s| {
                        PeelViewMode::from_str_loose(s)
                            .ok_or_else(|| format!("Invalid view_mode '{}'", s))
                    })
                    .transpose()?;
                let peel_factor = args
                    .get("peel_factor")
                    .or_else(|| args.get("ratio"))
                    .and_then(|v| v.as_f64())
                    .map(|f| f as f32);
                let toggle_ids: Option<Vec<String>> = args
                    .get("toggle_part_ids")
                    .or_else(|| args.get("peeled_node_ids"))
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    });
                let (vm, pf, peeled, offsets, rollup) = self.session.assembly_peel_explode(
                    view_mode,
                    peel_factor,
                    toggle_ids.as_deref(),
                )?;
                Ok(json!({
                    "view_mode": vm,
                    "peel_factor": pf,
                    "peeled_part_ids": peeled,
                    "offsets_mm": offsets,
                    "rollup": rollup,
                }))
            }
            "assembly_group_atomic" => {
                let unit_id = args.get("unit_id").and_then(|v| v.as_str());
                let unit_name = args
                    .get("unit_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Atomic Manufacturing Unit");
                let part_ids: Vec<String> = args
                    .get("part_ids")
                    .or_else(|| args.get("node_ids"))
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .ok_or("Missing required array 'part_ids' (or 'node_ids')")?;
                let locked = args
                    .get("locked_indivisible")
                    .and_then(|v| v.as_bool())
                    .unwrap_or_else(|| {
                        args.get("action")
                            .and_then(|v| v.as_str())
                            .map(|a| !a.eq_ignore_ascii_case("ungroup"))
                            .unwrap_or(true)
                    });
                let proc_opt = args
                    .get("process")
                    .or_else(|| args.get("locked_process"))
                    .and_then(|v| v.as_str())
                    .map(|s| {
                        ProcessKind::from_str_loose(s)
                            .ok_or_else(|| format!("Invalid process '{}'", s))
                    })
                    .transpose()?;
                let (unit, units, rollup, updated) = self.session.assembly_group_atomic(
                    unit_id,
                    unit_name,
                    &part_ids,
                    locked,
                    proc_opt,
                )?;
                Ok(json!({
                    "unit": unit,
                    "units": units,
                    "rollup": rollup,
                    "parts_updated": updated,
                }))
            }
            "assembly_set_color_code" => {
                let mode_str = args
                    .get("mode")
                    .or_else(|| args.get("scheme"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("process");
                let mode = ColorCodeMode::from_str_loose(mode_str)
                    .ok_or_else(|| format!("Invalid color mode '{}'", mode_str))?;
                let (m, part_colors, legend, rollup) = self.session.assembly_set_color_code(mode)?;
                Ok(json!({
                    "mode": m,
                    "part_colors": part_colors,
                    "legend": legend,
                    "rollup": rollup,
                }))
            }
            "node_explore_options" => {
                let part_id = args
                    .get("part_id")
                    .or_else(|| args.get("target_id"))
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'part_id' (or 'target_id')")?;
                let batch = args
                    .get("batch_qty")
                    .or_else(|| args.get("batch_volume"))
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u32);
                let (part, unit, dfm_flags, batch_used) =
                    self.session.node_explore_options(part_id, batch)?;
                Ok(json!({
                    "part": part,
                    "unit": unit,
                    "dfm_flags": dfm_flags,
                    "meshbin_path": part.meshbin_path,
                    "batch_qty": batch_used,
                }))
            }
            "node_commit_decision" => {
                let part_id = args
                    .get("part_id")
                    .or_else(|| args.get("target_id"))
                    .and_then(|v| v.as_str());
                let unit_id = args.get("unit_id").and_then(|v| v.as_str());
                let proc_str = args
                    .get("process")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'process'")?;
                let proc = ProcessKind::from_str_loose(proc_str)
                    .ok_or_else(|| format!("Invalid process '{}'", proc_str))?;
                let material = args.get("material").and_then(|v| v.as_str());
                let state_str = args
                    .get("state")
                    .or_else(|| args.get("status"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("committed");
                let state = DecisionState::from_str_loose(state_str)
                    .ok_or_else(|| format!("Invalid decision state '{}'", state_str))?;
                let (updated, units, rollup) = self
                    .session
                    .node_commit_decision(part_id, unit_id, proc, material, state)?;
                Ok(json!({
                    "updated_part_ids": updated,
                    "units": units,
                    "rollup": rollup,
                    "project_status": self.session.project_status(),
                }))
            }
            "fab_slice_beads" => {
                let part_id = args
                    .get("part_id")
                    .or_else(|| args.get("unit_id_or_node_id"))
                    .and_then(|v| v.as_str());
                let stl_path = args
                    .get("stl_path")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let layer_h = args
                    .get("layer_height_mm")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.20) as f32;
                let nozzle = args
                    .get("nozzle_mm")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.40) as f32;
                let infill_pct = args
                    .get("infill_pct")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(20.0) as f32;
                let infill_pattern = args
                    .get("infill_pattern")
                    .and_then(|v| v.as_str())
                    .unwrap_or("gyroid");
                let wall_loops = args
                    .get("wall_loops")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(2) as usize;
                let support_enabled = args
                    .get("support_enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let out_dir = args
                    .get("out_dir")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let rep = self.session.fab_slice_beads(
                    part_id,
                    stl_path.as_deref(),
                    layer_h,
                    nozzle,
                    infill_pct,
                    infill_pattern,
                    wall_loops,
                    support_enabled,
                    out_dir.as_deref(),
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "deliver_by_atomic_units" => {
                let out_dir = args
                    .get("out_dir")
                    .or_else(|| args.get("output_dir"))
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let unit_ids = args.get("unit_ids").map(|ids| {
                    let list = ids.as_array().filter(|v| !v.is_empty())
                        .ok_or("Specify a nonempty unit list or omit unit_ids")?;
                    list.iter().map(|id| id.as_str().filter(|s| !s.is_empty())
                        .map(str::to_owned).ok_or("Unit IDs must be nonempty strings"))
                        .collect::<Result<Vec<_>, _>>()
                }).transpose()?;
                let rep = self
                    .session
                    .deliver_by_atomic_units(out_dir.as_deref(), unit_ids.as_deref())?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            // ==================== ADR-17 & ADR-18 Universal Multi-Process Stages & Global Allocator (v2.1) ====================
            "mold_analyze_demold" => {
                let mesh_path = args.get("mesh_path").and_then(|v| v.as_str()).map(PathBuf::from);
                let part_id = args.get("part_id").and_then(|v| v.as_str());
                let pull_axis = args.get("pull_axis").and_then(|v| v.as_str());
                let batch_qty = args.get("batch_qty").and_then(|v| v.as_u64()).unwrap_or(200) as u32;
                let mold_steel = args.get("mold_steel").and_then(|v| v.as_str()).unwrap_or("al7075");
                let cavities = args.get("cavities").map(|v|v.as_u64().filter(|n|(1..=2).contains(n))
                    .ok_or("Unsupported cavity count")).transpose()?.unwrap_or(1) as u32;
                let rep = self.session.mold_analyze_demold(
                    mesh_path.as_deref(),
                    part_id,
                    pull_axis,
                    batch_qty,
                    mold_steel,
                    cavities,
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "mold_simulate_dfm_morph" => {
                let mesh_path = args.get("mesh_path").and_then(|v| v.as_str()).map(PathBuf::from);
                let part_id = args.get("part_id").and_then(|v| v.as_str());
                let step_path = args.get("step_path").and_then(|v| v.as_str()).map(PathBuf::from);
                let batch_qty = args.get("batch_qty").and_then(|v| v.as_u64()).unwrap_or(1000) as u32;
                let apply_fillet_mm = args.get("apply_fillet_mm").and_then(|v| v.as_f64()).unwrap_or(2.5);
                let apply_draft_deg = args.get("apply_draft_deg").and_then(|v| v.as_f64()).unwrap_or(1.5);
                let remove_undercuts = args.get("remove_undercuts").and_then(|v| v.as_bool()).unwrap_or(true);
                let uniform_wall_mm = args.get("uniform_wall_mm").and_then(|v| v.as_f64()).unwrap_or(2.2);
                let commit_step = args.get("commit_step").and_then(|v| v.as_bool()).unwrap_or(false);
                let out_dir = args.get("out_dir").and_then(|v| v.as_str()).map(PathBuf::from);
                let rep = self.session.mold_simulate_dfm_morph(
                    mesh_path.as_deref(),
                    part_id,
                    step_path.as_deref(),
                    batch_qty,
                    apply_fillet_mm,
                    apply_draft_deg,
                    remove_undercuts,
                    uniform_wall_mm,
                    commit_step,
                    out_dir.as_deref(),
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "cnc_analyze_toolpath" => {
                let mesh_path = args.get("mesh_path").and_then(|v| v.as_str()).map(PathBuf::from);
                let part_id = args.get("part_id").and_then(|v| v.as_str());
                let batch_qty = args.get("batch_qty").and_then(|v| v.as_u64()).unwrap_or(200) as u32;
                let material = args.get("material").and_then(|v| v.as_str()).unwrap_or("al6061");
                let cutter_diameter_mm = args.get("cutter_diameter_mm").and_then(|v| v.as_f64()).unwrap_or(6.0);
                let enlarge_fillet_mm = args.get("enlarge_fillet_mm").and_then(|v| v.as_f64()).unwrap_or(3.0);
                let rep = self.session.cnc_analyze_toolpath(
                    mesh_path.as_deref(),
                    part_id,
                    batch_qty,
                    material,
                    cutter_diameter_mm,
                    enlarge_fillet_mm,
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "sla_analyze_orientation" => {
                let mesh_path = args.get("mesh_path").and_then(|v| v.as_str()).map(PathBuf::from);
                let part_id = args.get("part_id").and_then(|v| v.as_str());
                let batch_qty = args.get("batch_qty").and_then(|v| v.as_u64()).unwrap_or(200) as u32;
                let layer_thickness_mm = args.get("layer_thickness_mm").and_then(|v| v.as_f64()).unwrap_or(0.05);
                let wall_thickness_mm = args.get("wall_thickness_mm").and_then(|v| v.as_f64()).unwrap_or(2.0);
                let resin_type = args
                    .get("resin_type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("tough_engineering");
                let rep = self.session.sla_analyze_orientation(
                    mesh_path.as_deref(),
                    part_id,
                    batch_qty,
                    layer_thickness_mm,
                    wall_thickness_mm,
                    resin_type,
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "assembly_optimize_process_mix"|"assembly_evaluate_dfm_delta"=>{
                let path=|k:&str|args.get(k).map(|v|v.as_str().filter(|s|!s.is_empty()).map(PathBuf::from)
                    .ok_or_else(||format!("Expected a nonempty {k}"))).transpose();
                let number=|k:&str|args.get(k).map(|v|v.as_f64().filter(|x|x.is_finite())
                    .ok_or_else(||format!("Expected a finite number for {k}"))).transpose();
                let file=path("assembly_json_path")?;
                let project=path("project_dir")?;
                let batch=args.get("batch_qty").or_else(||args.get("batch_volume")).map(|v|v.as_u64()
                    .filter(|n|(1..=1_000_000).contains(n)).map(|n|n as u32).ok_or("Invalid batch quantity")).transpose()?;
                let target=number("min_safety_factor")?.unwrap_or(1.8);
                let load=number("load_kg")?.unwrap_or(1.);
                if !(f64::from(0.01_f32)..=20.).contains(&load) || !(1.0..=10.).contains(&target){
                    return Err("Expected 0.01–20 kg and a safety target of 1–10".into())
                }
                let programs=args.get("mechanical_by_part").map(|v|serde_json::from_value(v.clone()))
                    .transpose().map_err(|e|e.to_string())?;
                if name=="assembly_optimize_process_mix"{
                    let strategy=args.get("strategy").map(|v|v.as_str().ok_or("Invalid strategy"))
                        .transpose()?.unwrap_or("balanced_optimal");
                    let budget=number("target_unit_budget_cny")?;
                    let report=self.session.allocate_checked(file.as_deref(),project.as_deref(),batch.unwrap_or(200),
                        strategy,budget,target,load,programs.as_ref())?;
                    Ok(serde_json::to_value(&report).map_err(|e|e.to_string())?)
                }else{
                    if args.get("applied_part_ids").is_some(){return Err("Supply geometry_changes, not a list of part IDs".into())}
                    let edits=args.get("geometry_changes").map(|v|serde_json::from_value(v.clone()))
                        .transpose().map_err(|e|e.to_string())?.unwrap_or_default();
                    let report=self.session.evaluate_changes(file.as_deref(),project.as_deref(),batch,load,target,
                        programs.as_ref(),&edits)?;
                    Ok(serde_json::to_value(&report).map_err(|e|e.to_string())?)
                }
            }
            // ==================== ADR-19 Mold Physics Depth (v2.2: Tools 46..49) ====================
            "mold_material_library" => {
                let action = args
                    .get("action")
                    .and_then(|v| v.as_str())
                    .unwrap_or("list");
                let material_id = args.get("material_id").and_then(|v| v.as_str());
                let category = args.get("category").and_then(|v| v.as_str());
                let query = args.get("query").and_then(|v| v.as_str());
                let min_yield_mpa = args.get("min_yield_mpa").and_then(|v| v.as_f64());
                let max_cost_cny_kg = args.get("max_cost_cny_kg").and_then(|v| v.as_f64());
                let process = args.get("process").and_then(|v| v.as_str());
                let rep = self.session.mold_material_library(
                    action,
                    material_id,
                    category,
                    query,
                    min_yield_mpa,
                    max_cost_cny_kg,
                    process,
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "mold_simulate_packing_cooling" | "mold_openfoam_pack_cool" => {
                check_mold_inputs(args,&["mold_inputs","packing_pressure_mpa","coolant_inlet_c","coolant_flow_lpm","cooling_layout",
                    "batch_qty","write_openfoam_case","run_openfoam","out_dir"])?;
                let mesh_path = args.get("mesh_path").and_then(|v| v.as_str()).map(PathBuf::from);
                let part_id = args.get("part_id").and_then(|v| v.as_str());
                let material_id = args.get("material_id").and_then(|v| v.as_str());
                let packing_pressure_mpa = args.get("packing_pressure_mpa").and_then(|v| v.as_f64());
                let coolant_inlet_c = args.get("coolant_inlet_c").and_then(|v| v.as_f64());
                let coolant_flow_lpm = args.get("coolant_flow_lpm").and_then(|v| v.as_f64());
                let batch_qty = args.get("batch_qty").and_then(|v| v.as_u64()).unwrap_or(1000) as u32;
                let write_openfoam_case = args
                    .get("write_openfoam_case")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let run_openfoam = args
                    .get("run_openfoam")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let out_dir = args.get("out_dir").and_then(|v| v.as_str()).map(PathBuf::from);
                let mut rep = self.session.mold_simulate_packing_cooling(
                    mesh_path.as_deref(),
                    part_id,
                    material_id,
                    packing_pressure_mpa,
                    coolant_inlet_c,
                    coolant_flow_lpm,
                    batch_qty,
                    write_openfoam_case,
                    run_openfoam,
                    out_dir.as_deref(),
                    mold_inputs(args)?,
                )?;
                let layout=args["cooling_layout"].as_str().unwrap_or("conformal");
                rep.select_layout(layout)?;
                if !rep.complete(){return Err("Incomplete cooling study".into())}
                let mut response=serde_json::to_value(&rep).map_err(|e|e.to_string())?;
                response["selected_layout"]=json!(layout);
                response["selected_cycle_s"]=response[layout]["total_cycle_s"].clone();
                Ok(response)
            }
            "mold_simulate_warpage_fea" | "mold_calculix_warpage" => {
                check_mold_inputs(args,&["mold_inputs","packing_pressure_mpa","coolant_inlet_c","coolant_flow_lpm","cooling_layout",
                    "tolerance_mm","run_calculix","export_calculix_inp","out_dir"])?;
                let mesh_path = args.get("mesh_path").and_then(|v| v.as_str()).map(PathBuf::from);
                let part_id = args.get("part_id").and_then(|v| v.as_str());
                let material_id = args.get("material_id").and_then(|v| v.as_str());
                let cooling_layout = args
                    .get("cooling_layout")
                    .and_then(|v| v.as_str())
                    .unwrap_or("conformal");
                let tolerance_mm = args.get("tolerance_mm").and_then(|v| v.as_f64());
                let export_calculix_inp = args
                    .get("export_calculix_inp")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let out_dir = args.get("out_dir").and_then(|v| v.as_str()).map(PathBuf::from);
                use solid_moldflow::warpage_fea::{simulate_warpage_controlled,WarpageFeaRequest,WarpageControls};
                let (mesh,id)=self.session.resolve_mesh_path_for_tool(mesh_path.as_deref(),part_id)?;
                let req=WarpageFeaRequest{mesh_path:&mesh,part_id:id.as_deref().unwrap_or("part"),material_id,
                    cooling_layout,tolerance_mm,export_calculix_inp,out_dir:out_dir.as_deref()};
                let rep=simulate_warpage_controlled(&req,&WarpageControls{
                    mold_inputs:mold_inputs(args)?,
                    run_calculix:args["run_calculix"].as_bool(),
                    packing_pressure_mpa:args["packing_pressure_mpa"].as_f64(),
                    coolant_inlet_c:args["coolant_inlet_c"].as_f64(),
                    coolant_flow_lpm:args["coolant_flow_lpm"].as_f64(),
                })?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "mold_verify_undercut_ejector" | "mold_bvh_undercut_ejection" => {
                check_mold_inputs(args,&["pull_axis","pin_diameter_mm","cooling_layout"])?;
                let mesh_path = args.get("mesh_path").and_then(|v| v.as_str()).map(PathBuf::from);
                let part_id = args.get("part_id").and_then(|v| v.as_str());
                let pull_axis = args.get("pull_axis").and_then(|v| v.as_str()).unwrap_or("z");
                let material_id = args.get("material_id").and_then(|v| v.as_str());
                let pin_diameter_mm = args.get("pin_diameter_mm").and_then(|v| v.as_f64());
                let rep=if let Some(layout)=args["cooling_layout"].as_str(){
                    let (path,id)=self.session.resolve_mesh_path_for_tool(mesh_path.as_deref(),part_id)?;
                    solid_moldflow::bvh_undercut::analyze_ejection_with_channels(&path,id.as_deref().unwrap_or("part"),
                        pull_axis,material_id,pin_diameter_mm,layout)?
                }else{
                    self.session.mold_verify_undercut_ejector(mesh_path.as_deref(),part_id,pull_axis,material_id,pin_diameter_mm)?
                };
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            // ==================== Phase 2 (v2.3 / v0.9.0): Tools 50..53 ====================
            "cad_import_step" => {
                let path_str = args
                    .get("path")
                    .or_else(|| args.get("step_path"))
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'path'")?;
                let deflection_mm=args.get("deflection_mm").map(|v|v.as_f64().ok_or("Expected a numeric deflection in mm"))
                    .transpose()?.unwrap_or(0.35);
                let batch_qty = args
                    .get("batch_qty")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(200) as u32;
                let out_dir=args.get("out_dir").map(|v|v.as_str().filter(|s|!s.trim().is_empty()).map(PathBuf::from)
                    .ok_or("Expected an output directory")).transpose()?;
                let rep = self.session.cad_import_step(
                    Path::new(path_str),
                    deflection_mm,
                    batch_qty,
                    out_dir.as_deref(),
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "cad_apply_dfm_brep" => {
                let input_str = args
                    .get("input_path")
                    .or_else(|| args.get("path"))
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'input_path'")?;
                let process=args.get("process").map(|v|v.as_str().ok_or("Expected a DFM process")).transpose()?.unwrap_or("mold");
                let number=|k:&str|args.get(k).map(|v|v.as_f64().ok_or_else(||format!("Expected a number for {k}"))).transpose();
                let draft_deg=number("draft_deg")?.unwrap_or(0.);
                let fillet_mm=number("fillet_mm")?.unwrap_or(0.);
                let shell_wall_mm=number("shell_wall_mm")?.unwrap_or(0.);
                let shrinkage_pct=number("shrinkage_pct")?.unwrap_or(0.);
                let cnc_corner_r_mm=number("cnc_corner_r_mm")?.unwrap_or(0.);
                let out_dir=args.get("out_dir").map(|v|v.as_str().filter(|s|!s.trim().is_empty()).map(PathBuf::from)
                    .ok_or("Expected an output directory")).transpose()?;
                let part = args.get("part_id").map(|v|v.as_str().ok_or("Expected a STEP part_id")).transpose()?;
                let sha = args.get("input_sha256").map(|v|v.as_str().ok_or("Expected input_sha256")).transpose()?;
                let input = solid_occt::dfm_input(Path::new(input_str), part, sha, self.session.assembly.as_ref())
                    .map_err(|e|e.to_string())?;
                let rep = self.session.cad_apply_dfm_brep(
                    &input,
                    process,
                    draft_deg,
                    fillet_mm,
                    shell_wall_mm,
                    shrinkage_pct,
                    cnc_corner_r_mm,
                    out_dir.as_deref(),
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "fea_analyze_load" => {
                if let Some(input)=args.get("mechanical_by_part") {
                    if ["mesh_path","part_id","material_id","load_case","load_axis","fixed_end","export_calculix_inp","out_dir"]
                        .iter().any(|k|args.get(*k).is_some()) {
                        return Err("Do not mix standalone inputs with mechanical_by_part".into());
                    }
                    let settings=serde_json::from_value(input.clone()).map_err(|e|e.to_string())?;
                    let g=self.session.assembly.as_ref().ok_or("No active assembly")?;
                    let study=solid_deliver::structural::Study::run(g,Some(&settings),
                        args["load_n"].as_f64().ok_or("Missing load_n")?,
                        args["target_fos"].as_f64().ok_or("Missing target_fos")?,false)?;
                    return Ok(study.status(g));
                }
                Ok(load::analysis(&self.session,args,false)?)
            }
            "fea_compare_materials" => Ok(load::analysis(&self.session,args,true)?),
            // ==================== Phase 3 (v2.4 / v1.0.0): Tools 54..57 ====================
            "export_process_deliverables" => {
                let assembly_path = args
                    .get("assembly_path")
                    .or_else(|| args.get("path"))
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let batch_qty = match args.get("batch_qty") {
                    None => 200,
                    Some(value) => value.as_u64().filter(|n|(1..=1_000_000).contains(n))
                        .ok_or("Expected a positive export batch up to 1,000,000")? as u32,
                };
                let out_dir = args.get("out_dir").and_then(|v| v.as_str()).map(PathBuf::from);
                let material_id = args.get("material_id").and_then(|v| v.as_str());
                let unit_overrides: Option<std::collections::HashMap<String, String>> = args
                    .get("unit_overrides")
                    .and_then(|v| v.as_object())
                    .map(|obj| {
                        obj.iter()
                            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                            .collect()
                    });
                if let Some(workspace) = args.get("workspace") {
                    let revision = serde_json::from_value(workspace.clone()).map_err(|e|e.to_string())?;
                    let req = solid_deliver::process_deliverables::ExportProcessDeliverablesRequest {
                        active_assembly: self.session.assembly.as_ref(), assembly_path:assembly_path.as_deref(),
                        batch_qty, out_dir:out_dir.as_deref(), unit_overrides:unit_overrides.as_ref(), material_id,
                    };
                    let rep = solid_deliver::process_deliverables::export_revision(&req,Some(&revision))?;
                    return Ok(serde_json::to_value(rep).map_err(|e|e.to_string())?);
                }
                let rep = self.session.export_process_deliverables(
                    assembly_path.as_deref(),
                    batch_qty,
                    out_dir.as_deref(),
                    unit_overrides.as_ref(),
                    material_id,
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "printer_dispatch_job" => {
                let file_path = args
                    .get("file_path")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'file_path'")?;
                let printer_profile = args
                    .get("printer_profile")
                    .and_then(|v| v.as_str())
                    .unwrap_or("bambu_x1c");
                let mode = args
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("virtual_queue");
                let endpoint_url = args.get("endpoint_url").and_then(|v| v.as_str());
                let jobs_db = args
                    .get("jobs_db_path")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let approved = solid_deliver::release::verify_job(
                    Path::new(args["manifest_path"].as_str().ok_or("Missing package manifest")?),
                    args["manifest_sha256"].as_str().ok_or("Missing manifest hash")?,
                    args["revision"].as_str().ok_or("Missing revision")?,
                    Path::new(file_path), printer_profile)?;
                let rep = solid_deliver::printer_dispatch::dispatch_checked(
                    Path::new(file_path),
                    printer_profile,
                    mode,
                    endpoint_url,
                    jobs_db.as_deref(),
                    Some(&approved),
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "octos_optimize_design" => {
                let assembly_path = args
                    .get("assembly_path")
                    .or_else(|| args.get("path"))
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let batch_qty = args
                    .get("batch_qty")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(200) as u32;
                let target_unit_cost_cny = args
                    .get("target_unit_cost_cny")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(10_000.0);
                let min_load_kg = args
                    .get("min_load_kg")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0);
                let min_fos = args
                    .get("min_fos")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(2.0);
                let locked_part_ids: Vec<String> = args
                    .get("locked_part_ids")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                if args.get("mechanical_by_part").is_some() || args.get("process_pool").is_some(){
                    use solid_deliver::octos_optimizer::{optimize_with_pool,OctosOptimizeRequest};
                    let settings=args.get("mechanical_by_part").map(|v|serde_json::from_value(v.clone()))
                        .transpose().map_err(|e|e.to_string())?;
                    let scale=args["scale_batch"].as_u64().unwrap_or(batch_qty.max(5000) as u64);
                    let report=optimize_with_pool(&OctosOptimizeRequest{assembly_path:assembly_path.as_deref(),
                        active_assembly:self.session.assembly.as_ref(),batch_qty,target_unit_cost_cny,min_load_kg,min_fos,
                        locked_part_ids:&locked_part_ids},settings.as_ref(),&args["studio_quotes"],
                        u32::try_from(scale).map_err(|_|"Invalid scale_batch")?,&args["process_pool"])?;
                    return Ok(json!(report));
                }
                let rep = self.session.octos_optimize_design(
                    assembly_path.as_deref(),
                    batch_qty,
                    target_unit_cost_cny,
                    min_load_kg,
                    min_fos,
                    &locked_part_ids,
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "project_lifecycle_op" => {
                let action = args
                    .get("action")
                    .and_then(|v| v.as_str())
                    .ok_or("Missing required field 'action'")?;
                let project_name = args.get("project_name").and_then(|v| v.as_str());
                let source_path = args
                    .get("source_path")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let project_dir = args
                    .get("project_dir")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let role = args.get("role").and_then(|v| v.as_str());
                let content = args.get("content").and_then(|v| v.as_str());
                let rep = self.session.project_lifecycle_op(
                    action,
                    project_name,
                    source_path.as_deref(),
                    project_dir.as_deref(),
                    role,
                    content,
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            // ==================== v2.6 (v1.1.0): Tool 58 ====================
            "sla_slice_tiles" => {
                let mesh_path = args
                    .get("mesh_path")
                    .or_else(|| args.get("path"))
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let part_id = args.get("part_id").and_then(|v| v.as_str());
                let printer_arch = args
                    .get("printer_arch")
                    .and_then(|v| v.as_str())
                    .unwrap_or("bottom_up_msla");
                let default_lh = if printer_arch.to_ascii_lowercase().contains("laser")
                    || printer_arch.to_ascii_lowercase().contains("top_down")
                {
                    0.10
                } else {
                    0.05
                };
                let tilt_deg = args.get("tilt_deg").and_then(|v| v.as_f64()).unwrap_or(35.0);
                let layer_height_mm = args
                    .get("layer_height_mm")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(default_lh);
                let hollow_enabled = args
                    .get("hollow_enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let wall_thickness_mm = args
                    .get("wall_thickness_mm")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(2.0);
                let lattice_infill = args
                    .get("lattice_infill")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let drain_holes_enabled = args
                    .get("drain_holes_enabled")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let out_sld_path = args
                    .get("out_sld_path")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let rep = self.session.sla_slice_tiles(
                    mesh_path.as_deref(),
                    part_id,
                    tilt_deg,
                    layer_height_mm,
                    hollow_enabled,
                    wall_thickness_mm,
                    lattice_infill,
                    drain_holes_enabled,
                    printer_arch,
                    out_sld_path.as_deref(),
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            // ==================== v3.0.0 (ADR-20..ADR-24): Tools 59..65 ====================
            "mdo_recommend_process_mix" => {
                let project_dir = args
                    .get("project_dir")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let assembly_path = args
                    .get("assembly_path")
                    .or_else(|| args.get("path"))
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let initial_batch = args
                    .get("initial_batch")
                    .or_else(|| args.get("batch_qty"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(100) as u32;
                let scale_batch = args
                    .get("scale_batch")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(5000) as u32;
                let scenario_template = args
                    .get("scenario_template")
                    .and_then(|v| v.as_str())
                    .unwrap_or("general");
                let load_kg = args.get("load_kg").and_then(|v| v.as_f64());
                let min_fos = args
                    .get("min_fos")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(2.0);
                let surface_grade = args
                    .get("surface_grade")
                    .and_then(|v| v.as_str())
                    .unwrap_or("industrial");
                let budget_cap_cny = args.get("budget_cap_cny").and_then(|v| v.as_f64());
                let locked_part_ids: Vec<String> = args
                    .get("locked_part_ids")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                if args.get("mechanical_by_part").is_some() || args.get("process_pool").is_some(){
                    use solid_deliver::mdo_advisor::{recommend_with_pool,MdoRecommendRequest};
                    let settings=args.get("mechanical_by_part").map(|v|serde_json::from_value(v.clone()))
                        .transpose().map_err(|e|e.to_string())?;
                    let report=recommend_with_pool(&MdoRecommendRequest{project_dir:project_dir.as_deref(),
                        assembly_path:assembly_path.as_deref(),active_assembly:self.session.assembly.as_ref(),
                        initial_batch,scale_batch,scenario_template,load_kg,min_fos,surface_grade,budget_cap_cny,
                        locked_part_ids:&locked_part_ids},settings.as_ref(),&args["studio_quotes"],&args["process_pool"])?;
                    return Ok(json!(report));
                }
                let rep = self.session.mdo_recommend_process_mix(
                    project_dir.as_deref(),
                    assembly_path.as_deref(),
                    initial_batch,
                    scale_batch,
                    scenario_template,
                    load_kg,
                    min_fos,
                    surface_grade,
                    budget_cap_cny,
                    &locked_part_ids,
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "fea_size_wall_anisotropic" => {
                let mesh_path = args
                    .get("mesh_path")
                    .or_else(|| args.get("path"))
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let part_id = args.get("part_id").and_then(|v| v.as_str());
                let scenario_template = args
                    .get("scenario_template")
                    .and_then(|v| v.as_str())
                    .unwrap_or("cantilever_load");
                let load_n = args
                    .get("load_n")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(19.62);
                let target_fos = args
                    .get("target_fos")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(2.0);
                let max_deflection_mm = args
                    .get("max_deflection_mm")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.5);
                let fixed_face_hint = args.get("fixed_face_hint").and_then(|v| v.as_str());
                let load_face_hint = args.get("load_face_hint").and_then(|v| v.as_str());
                let batch_qty = args
                    .get("batch_qty")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(200) as u32;
                if let Some(input)=args.get("mechanical"){
                    use solid_moldflow::structural_fea::{FeaSizeWallAnisotropicRequest,size_wall_with_spec};
                    let settings=serde_json::from_value(input.clone()).map_err(|e|e.to_string())?;
                    if fixed_face_hint.is_some() || load_face_hint.is_some(){
                        return Err("Use only the mechanical face selectors with explicit boundaries".into());
                    }
                    let report=size_wall_with_spec(&FeaSizeWallAnisotropicRequest{
                        mesh_path:mesh_path.as_deref().ok_or("Missing mesh_path")?,
                        part_id:part_id.ok_or("Missing part_id")?,scenario_template,load_n,target_fos,
                        max_deflection_mm,fixed_face_hint,load_face_hint,batch_qty},&settings)?;
                    let mut payload=json!(report);
                    payload["mechanical"]=json!(settings);
                    payload["batch_qty"]=json!(batch_qty);
                    return Ok(payload);
                }
                let rep = self.session.fea_size_wall_anisotropic(
                    mesh_path.as_deref(),
                    part_id,
                    scenario_template,
                    load_n,
                    target_fos,
                    max_deflection_mm,
                    fixed_face_hint,
                    load_face_hint,
                    batch_qty,
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "datum_lock_and_offset" => {
                let project_dir = args
                    .get("project_dir")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let assembly_path = args
                    .get("assembly_path")
                    .or_else(|| args.get("path"))
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let mut pins: Vec<SpatialPinInput> = Vec::new();
                if let Some(arr) = args.get("spatial_pins").and_then(|v| v.as_array()) {
                    for (idx, item) in arr.iter().enumerate() {
                        let pid = item
                            .get("part_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let comment = item
                            .get("comment")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let xyz = item
                            .get("xyz")
                            .and_then(|v| v.as_array())
                            .and_then(|a| {
                                if a.len() == 3 {
                                    Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
                                } else {
                                    None
                                }
                            })
                            .ok_or("Each spatial pin requires three measured coordinates")?;
                        let pin_id = item
                            .get("pin_id")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| format!("pin_{:02}", idx + 1));
                        let tolerance_override = item
                            .get("tolerance_override")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                        if !pid.is_empty() {
                            pins.push(SpatialPinInput {
                                pin_id,
                                part_id: pid,
                                xyz,
                                comment,
                                tolerance_override,
                            });
                        }
                    }
                }
                let mut rep = self.session.datum_lock_and_offset(
                    project_dir.as_deref(),
                    assembly_path.as_deref(),
                    &pins,
                )?;
                let finished=args["studio_finished"]==true;
                if finished {
                    if args.get("studio_processes").is_none(){return Err("Missing Studio revision".into());}
                    solid_deliver::release::finished_datums(&mut rep,&args["geometry_changes"]);
                }
                let mut result=serde_json::to_value(&rep).map_err(|e| e.to_string())?;
                result["studio_finished"]=json!(finished);
                Ok(result)
            }
            "assembly_verify_deformed_fit" | "assembly_monte_carlo_yield" => {
                use solid_moldflow::assembly_fit::{study,yield_from_fit};
                let project=args.get("project_dir").and_then(Value::as_str).map(PathBuf::from);
                let path=args.get("assembly_path").or_else(||args.get("path")).and_then(Value::as_str).map(PathBuf::from);
                let sampling=name=="assembly_monte_carlo_yield";
                let trials=args.get("trials").map(|v|v.as_u64().filter(|n|(100..=10000).contains(n))
                    .ok_or("Expected 100 to 10,000 assembly trials")).transpose()?;
                let seed=args.get("seed").map(|v|v.as_u64().ok_or("Expected a nonnegative integer seed"))
                    .transpose()?.unwrap_or(2026_0300);
                let advise=!sampling && args.get("auto_compensate").map(|v|v.as_bool()
                    .ok_or("Expected auto_compensate to be a boolean")).transpose()?.unwrap_or(true);
                let programs=args.get("mechanical_by_part").map(|v|serde_json::from_value(v.clone()))
                    .transpose().map_err(|e|e.to_string())?;
                let layout=args.get("cooling_layout").map(|v|v.as_str().filter(|s|matches!(*s,"straight"|"conformal"))
                    .ok_or("Unknown cooling layout")).transpose()?.unwrap_or("conformal");
                let (g,source)=solid_deliver::mdo_advisor::resolve_assembly_for_v30(project.as_deref(),
                    path.as_deref(),self.session.assembly.as_ref(),200,"manufactured_fit")?;
                let fit=study(&g,&source,advise,programs.as_ref(),layout,trials.unwrap_or(1000) as usize,seed)?;
                let mut result=if sampling{Value::Null}else{serde_json::to_value(&fit).map_err(|e|e.to_string())?};
                if sampling || trials.is_some(){
                    let sample=yield_from_fit(&g,&fit,trials.unwrap_or(1000)as usize,seed)?;
                    if !sample.matches_fit(&fit){return Err("Inconsistent assembly sample report".into())}
                    let data=serde_json::to_value(sample).map_err(|e|e.to_string())?;
                    if sampling{return Ok(data)}
                    result["sampling"]=data;
                }
                Ok(result)
            }
            "assembly_simulate_contact_fit" => {
                let project_dir = args
                    .get("project_dir")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let assembly_path = args
                    .get("assembly_path")
                    .or_else(|| args.get("path"))
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let joint=args.get("joint_name").map(|v|v.as_str().filter(|s|!s.is_empty()).ok_or("Expected a joint name")).transpose()?;
                let load_kg=args.get("load_kg").map(|v|v.as_f64().ok_or("Expected a numeric load in kg")).transpose()?.unwrap_or(1.);
                let intermediate_frames=args.get("intermediate_frames").map(|v|v.as_u64().filter(|f|(8..=48).contains(f))
                    .ok_or("Expected 8 to 48 intermediate frames")).transpose()?.unwrap_or(24) as usize;
                let translation=args.get("translations_mm").map(|v|serde_json::from_value(v.clone()))
                    .transpose().map_err(|e|e.to_string())?;
                let programs=args.get("mechanical_by_part").map(|v|serde_json::from_value(v.clone()))
                    .transpose().map_err(|e|e.to_string())?;
                let rep = self.session.contact_path(
                    project_dir.as_deref(),assembly_path.as_deref(),load_kg,intermediate_frames,
                    translation.as_ref(),programs.as_ref(),joint,
                    args.get("cooling_layout").map(|v|v.as_str().filter(|s|matches!(*s,"straight"|"conformal"))
                        .ok_or("Unknown cooling layout")).transpose()?.unwrap_or("conformal"),
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            "drawing_export_iso_2d_pdf" => {
                let input_path = args
                    .get("input_path")
                    .or_else(|| args.get("mesh_path"))
                    .or_else(|| args.get("path"))
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let part_id = args.get("part_id").and_then(|v| v.as_str());
                let out_pdf_path = args
                    .get("out_pdf_path")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from);
                let material_label = args.get("material_label").and_then(|v| v.as_str());
                let finish_spec = args.get("finish_spec").and_then(|v| v.as_str());
                let batch_qty = args
                    .get("batch_qty")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(200) as u32;
                let process_hint = args
                    .get("process_hint")
                    .and_then(|v| v.as_str())
                    .and_then(ProcessKind::from_str_loose);
                let rep = self.session.drawing_export_iso_2d_pdf(
                    input_path.as_deref(),
                    part_id,
                    out_pdf_path.as_deref(),
                    material_label,
                    finish_spec,
                    batch_qty,
                    process_hint,
                )?;
                Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
            }
            other => Err(format!("Unknown MCP tool '{}'", other).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_jsonrpc_full_31_tool_roundtrip_with_project_sandbox_3d_and_print_bay() {
        let mut srv = McpServer::default();
        let ws = std::env::temp_dir().join(format!("solid_mcp_v14_ws_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(&ws).unwrap();

        // 1. initialize
        let init = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {}
            }))
            .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "solid-mcp");
        assert_eq!(init["result"]["serverInfo"]["version"], "3.0.0");

        // 2. notification -> None
        assert!(srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized"
            }))
            .is_none());

        // 3. tools/list -> exact 65 v3.0.0 tools!
        let list = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/list"
            }))
            .unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 65);

        // 4. Security check: fs_write with no open project -> no_active_project
        let no_proj = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "fs_write",
                    "arguments": { "rel_path": "03_tune/a.txt", "content": "x" }
                }
            }))
            .unwrap();
        assert_eq!(no_proj["result"]["isError"], true);
        assert_eq!(
            no_proj["result"]["structuredContent"]["error_code"],
            "no_active_project"
        );

        // 5. project_new
        let pnew = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "project_new",
                    "arguments": { "name": "McpTestProj", "root_dir": ws.display().to_string(), "template": "adora_nano" }
                }
            }))
            .unwrap();
        assert_eq!(pnew["result"]["isError"], false);
        assert_eq!(pnew["result"]["structuredContent"]["status"]["open"], true);

        // 6. zoom_navigate + moldflow_run_fast(G1) -> marks active project dirty + delivery_stale
        let zm = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "zoom_navigate",
                    "arguments": { "level": "L2", "target_id": "left_shoulder_assembly", "fullscreen": true, "variant_id": "V2" }
                }
            }))
            .unwrap();
        assert_eq!(zm["result"]["isError"], false);
        assert_eq!(
            zm["result"]["structuredContent"]["zoom"]["bubble_up_chain"]["l0_whole_robot_tco_cny"],
            1914.0
        );

        let mf = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "moldflow_run_fast",
                    "arguments": { "resin_id": "pc_abs_pc345k", "candidate_id": "G1", "apply_decision": true }
                }
            }))
            .unwrap();
        assert_eq!(mf["result"]["isError"], false);
        assert_eq!(mf["result"]["structuredContent"]["bom_unit_tco_cny"], 1666.0);

        // 7. project_close without save -> dirty_guard_required!
        let close_blocked = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": {
                    "name": "project_close",
                    "arguments": { "save_before_close": false }
                }
            }))
            .unwrap();
        assert_eq!(close_blocked["result"]["isError"], true);
        assert_eq!(
            close_blocked["result"]["structuredContent"]["error_code"],
            "dirty_guard_required"
        );

        // 8. Sandbox violation: path traversal rejected!
        let escape = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 8,
                "method": "tools/call",
                "params": {
                    "name": "fs_read",
                    "arguments": { "rel_path": "../etc/passwd" }
                }
            }))
            .unwrap();
        assert_eq!(escape["result"]["isError"], true);
        assert_eq!(
            escape["result"]["structuredContent"]["error_code"],
            "sandbox_violation"
        );

        // 9. fs_write + fs_delete (.trash/) + restore + project_save + project_save_as
        let wr = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 9,
                "method": "tools/call",
                "params": {
                    "name": "fs_write",
                    "arguments": { "rel_path": "03_tune/note.md", "content": "G1 285T verified", "stage": "tune" }
                }
            }))
            .unwrap();
        assert_eq!(wr["result"]["isError"], false);

        let del = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "tools/call",
                "params": {
                    "name": "fs_delete",
                    "arguments": { "rel_path": "03_tune/note.md", "restore_from_trash": false }
                }
            }))
            .unwrap();
        assert_eq!(del["result"]["isError"], false);
        assert_eq!(del["result"]["structuredContent"]["result"]["recoverable"], true);

        let rest = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 11,
                "method": "tools/call",
                "params": {
                    "name": "fs_delete",
                    "arguments": { "rel_path": "03_tune/note.md", "restore_from_trash": true }
                }
            }))
            .unwrap();
        assert_eq!(rest["result"]["isError"], false);
        assert_eq!(
            rest["result"]["structuredContent"]["result"]["op"],
            "restored_from_trash"
        );

        let sv = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 12,
                "method": "tools/call",
                "params": {
                    "name": "project_save",
                    "arguments": { "snapshot_label": "v12_snap" }
                }
            }))
            .unwrap();
        assert_eq!(sv["result"]["isError"], false);
        assert_eq!(sv["result"]["structuredContent"]["status"]["dirty"], false);

        let fork_dir = ws.join("McpFork5k.solidproj");
        let svas = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 13,
                "method": "tools/call",
                "params": {
                    "name": "project_save_as",
                    "arguments": { "dest_path": fork_dir.display().to_string(), "new_name": "McpFork5k" }
                }
            }))
            .unwrap();
        assert_eq!(svas["result"]["isError"], false);

        let closed = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 14,
                "method": "tools/call",
                "params": {
                    "name": "project_close",
                    "arguments": { "save_before_close": false }
                }
            }))
            .unwrap();
        assert_eq!(closed["result"]["isError"], false);

        // 10. project_load verifies all SHA-256 and restores G1 TCO ¥1,666!
        let loaded = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 15,
                "method": "tools/call",
                "params": {
                    "name": "project_load",
                    "arguments": { "project_path": fork_dir.display().to_string() }
                }
            }))
            .unwrap();
        assert_eq!(loaded["result"]["isError"], false);
        assert_eq!(
            loaded["result"]["structuredContent"]["integrity"]["all_verified"],
            true
        );
        assert_eq!(
            loaded["result"]["structuredContent"]["status"]["unit_tco_cny"],
            1666.0
        );

        // 11. ADR-12 viewport_control + moldflow_drag_gate + ADR-13 moldflow_solve_native_3d
        let vp = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 16,
                "method": "tools/call",
                "params": {
                    "name": "viewport_control",
                    "arguments": {
                        "camera_preset": "section_front",
                        "projection": "ortho",
                        "section_axis": "x",
                        "section_ratio": 0.52,
                        "field_mode": "section_fill",
                        "playback_ratio": 0.74,
                        "candidate_id": "G1"
                    }
                }
            }))
            .unwrap();
        assert_eq!(vp["result"]["isError"], false);
        assert_eq!(vp["result"]["structuredContent"]["viewport"]["section_axis"], "x");

        let drag = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 17,
                "method": "tools/call",
                "params": {
                    "name": "moldflow_drag_gate",
                    "arguments": { "candidate_id": "G1", "gate_index": 2, "delta_mm": [0.0, 18.0, 0.0] }
                }
            }))
            .unwrap();
        assert_eq!(drag["result"]["isError"], false);
        assert_eq!(drag["result"]["structuredContent"]["drag_result"]["gate_index"], 2);
        assert!(drag["result"]["structuredContent"]["drag_result"]["mfield_size_bytes"].as_u64().unwrap() > 100);

        let of3d_dir = ws.join("of3d_portable");
        let s3d = srv
            .handle_message(&json!({
                "jsonrpc": "2.0",
                "id": 18,
                "method": "tools/call",
                "params": {
                    "name": "moldflow_solve_native_3d",
                    "arguments": { "out_dir": of3d_dir.display().to_string(), "force_rerun": false }
                }
            }))
            .unwrap();
        assert_eq!(s3d["result"]["isError"], false);
        assert_eq!(s3d["result"]["structuredContent"]["reconciliation_3d"]["zero_docker"], true);
        assert_eq!(
            s3d["result"]["structuredContent"]["reconciliation_3d"]["candidates"].as_array().unwrap().len(),
            4
        );

        let preview=&s3d["result"]["structuredContent"]["reconciliation_3d"];
        assert_eq!(preview["executed_now"],false);
        assert!(preview["layer1_vs_3d_match_pct"].is_null());
        assert_eq!(preview["solver_used"],"portable_surface_estimate");
        for candidate in preview["candidates"].as_array().unwrap(){
            assert_eq!(candidate["written_frames"],0);
            assert!(candidate["final_3d_fill_pct"].is_null());
            assert!(candidate["raw_openfoam_peak_p_mpa"].is_null());
        }
        for invalid in [json!({"resin_id":"unknown"}),json!({"part_id":"other"}),json!({"candidates":["G0","G0"]})]{
            let rejected=srv.handle_message(&json!({
                "jsonrpc":"2.0","id":180,"method":"tools/call",
                "params":{"name":"moldflow_solve_native_3d","arguments":invalid}
            })).unwrap();
            assert_eq!(rejected["result"]["isError"],true);
        }

        // A legacy design decision cannot approve a different manufacturing package.
        let _ = srv.handle_message(&json!({
            "jsonrpc": "2.0", "id": 19, "method": "tools/call",
            "params": { "name": "dfm_apply_decision", "arguments": { "finding_id": "m04_draft", "option_id": "auto_draft_2deg" } }
        }));
        let devs = srv
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 20, "method": "tools/call",
                "params": { "name": "printer_list_devices", "arguments": { "include_virtual": true } }
            }))
            .unwrap();
        assert_eq!(devs["result"]["isError"], false);
        assert_eq!(devs["result"]["structuredContent"]["count"], 1);
        assert_eq!(devs["result"]["structuredContent"]["devices"][0]["is_virtual"], true);

        let pb_dir = ws.join("print_bay_out");
        let sl = srv
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 21, "method": "tools/call",
                "params": {
                    "name": "printer_slice_plate",
                    "arguments": {
                        "printer_id": "bambu_x1c_virtual",
                        "material": "PETG",
                        "part_ids": ["head_pan", "unknown_member"],
                        "layer_height_mm": 0.20,
                        "out_dir": pb_dir.display().to_string()
                    }
                }
            }))
            .unwrap();
        assert_eq!(sl["result"]["isError"],true);
        assert!(!pb_dir.exists());
        let job_path=pb_dir.join("not-issued.gcode.3mf");

        // Safety gate: confirmed=false MUST fail with confirmation_required
        let blocked = srv
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 22, "method": "tools/call",
                "params": {
                    "name": "printer_send_and_start",
                    "arguments": { "printer_id": "bambu_x1c_virtual", "plate_job_path": job_path, "ams_tray_index": 1, "confirmed": false }
                }
            }))
            .unwrap();
        assert_eq!(blocked["result"]["isError"], true);
        assert_eq!(
            blocked["result"]["structuredContent"]["error_code"],
            "confirmation_required"
        );

        // Explicit confirmation cannot turn a missing or unsigned job into a release.
        let started = srv
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 23, "method": "tools/call",
                "params": {
                    "name": "printer_send_and_start",
                    "arguments": { "printer_id": "bambu_x1c_virtual", "plate_job_path": job_path, "ams_tray_index": 1, "confirmed": true }
                }
            }))
            .unwrap();
        assert_eq!(started["result"]["isError"],true);
        assert_eq!(started["result"]["structuredContent"]["error_code"],"eight_gates_not_passed");
        let adv = srv
            .handle_message(&json!({
                "jsonrpc": "2.0", "id": 24, "method": "tools/call",
                "params": {
                    "name": "printer_control_status",
                    "arguments": { "printer_id": "bambu_x1c_virtual", "action": "advance_sim", "target_layer": 84 }
                }
            }))
            .unwrap();
        assert_eq!(adv["result"]["isError"],true);

        let _ = std::fs::remove_dir_all(&ws);
    }
}
