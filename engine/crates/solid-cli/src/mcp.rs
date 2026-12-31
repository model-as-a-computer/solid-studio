//! JSON-RPC transport, shared validation and routing for Solid Studio.
mod access;
mod analysis;
mod assembly;
mod catalog;
mod design;
mod devices;
mod fit;
mod load;
mod manufacturing;
mod phase_kernels;
mod production;
mod projects;
mod study;
use crate::EngineSession;
use serde::Deserialize;
use serde_json::{json, Value};
use solid_deliver::print_bay::PrintBayError;
use solid_dfm_tco::adora_reference::INFLECTION_VOLUME;
use solid_domain::{
    ColorCodeMode, DecisionState, GatePoint, OcctDfmEditRequest, PeelViewMode, ProcessKind, Stage,
    ViewportMode, ZoneKind, ZoomLevel,
};
use solid_moldflow::datum_lock::SpatialPinInput;
use solid_project::{default_projects_root, list_projects_in_workspace, ProjectError};
use std::path::{Path, PathBuf};

/// Decode tool fields without coercing invalid input into optional defaults.
fn input<'a, T: Deserialize<'a>>(args: &'a Value) -> Result<T, ToolError> {
    T::deserialize(args).map_err(|e| format!("Invalid tool arguments: {e}").into())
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
/// for all 77 v3.0 (`v3.0.0`) tools (65 core + 12 Phase 1-9 pure-Rust CAD/CAM/DFM/Interop/B-Rep/Kinematics/Live-Twin kernels).
#[derive(Default)]
pub struct McpServer {
    pub session: EngineSession,
}

impl McpServer {
    fn studio_analysis(name: &str) -> bool {
        matches!(
            name,
            "fea_analyze_load"
                | "octos_optimize_design"
                | "mdo_recommend_process_mix"
                | "datum_lock_and_offset"
                | "assembly_verify_deformed_fit"
                | "assembly_monte_carlo_yield"
                | "assembly_simulate_contact_fit"
                | "drawing_export_iso_2d_pdf"
        )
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
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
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

    fn dispatch_tool(&mut self, name: &str, args: &Value) -> Result<Value, ToolError> {
        let name = match name {
            "mold_openfoam_pack_cool" => "mold_simulate_packing_cooling",
            "mold_calculix_warpage" => "mold_simulate_warpage_fea",
            "mold_bvh_undercut_ejection" => "mold_verify_undercut_ejector",
            other => other,
        };
        access::validate(name, args).map_err(ProjectError::SandboxViolation)?;
        // Validate at the shared boundary before conversion to u32. A bad
        // quantity must never wrap around or silently use another schedule.
        for key in ["batch_qty", "batch_volume", "initial_batch", "scale_batch"] {
            if let Some(value) = args.get(key) {
                if !value.as_u64().is_some_and(|n| (1..=1_000_000).contains(&n)) {
                    return Err(format!("Expected {key} between 1 and 1,000,000").into());
                }
            }
        }
        if let Some(q) = args.get("batch_qty") {
            if ["initial_batch", "batch_volume"]
                .iter()
                .any(|k| args.get(*k).is_some_and(|v| v != q))
            {
                return Err("Contradictory assembly quantities".into());
            }
        }
        if matches!(
            name,
            "mold_simulate_packing_cooling"
                | "mold_simulate_warpage_fea"
                | "mold_verify_undercut_ejector"
        ) && (args.get("mesh_sha256").is_some() || args.get("studio_revision").is_some())
        {
            let mut body = args.clone();
            let meta = body.as_object_mut().ok_or("Expected mold inputs")?;
            let digest = meta.remove("mesh_sha256").ok_or("Missing mold mesh hash")?;
            let revision = meta
                .remove("studio_revision")
                .filter(|s| s.as_str().is_some_and(|id| !id.is_empty()))
                .ok_or("Missing mold study revision")?;
            let mesh = Path::new(body["mesh_path"].as_str().ok_or("Missing mold mesh path")?);
            let matches = || -> Result<(), String> {
                if digest
                    != solid_ingest::sha256_file(mesh)
                        .map_err(|e| e.to_string())?
                        .1
                {
                    return Err(
                        "The selected mold mesh changed. Reload the model and retry.".into(),
                    );
                }
                Ok(())
            };
            matches()?;
            let mut result = self.run_tool(name, &body)?;
            matches()?;
            result["studio_revision"] = revision;
            result["mesh_sha256"] = digest;
            return Ok(result);
        }
        if !Self::studio_analysis(name) || args.get("studio_processes").is_none() {
            return self.run_tool(name, args);
        }
        if name == "drawing_export_iso_2d_pdf"
            && ["input_path", "path", "mesh_path"]
                .iter()
                .any(|k| args.get(*k).is_some())
        {
            return Err("Studio drawings require the selected assembly part".into());
        }
        if args.get("assembly_path").is_some() || args.get("project_dir").is_some() {
            return Err("Use the bound active assembly for Studio analysis".into());
        }
        use solid_deliver::release::{bind_assignments, Revision};
        let mut snapshot = self
            .session
            .assembly
            .clone()
            .ok_or("Missing active assembly")?;
        snapshot.batch_qty = args["batch_qty"].as_u64().unwrap_or(200) as u32;
        let revision = Revision {
            revision: args["studio_revision"]
                .as_str()
                .ok_or("Missing revision")?
                .into(),
            source_sha256: args["studio_source_sha256"]
                .as_str()
                .ok_or("Missing source identity")?
                .into(),
            committed: Vec::new(),
            units: serde_json::from_value(args["studio_units"].clone())
                .map_err(|e| e.to_string())?,
            powder: "PA12".into(),
            fdm: Default::default(),
            load_kg: args["load_kg"].as_f64().unwrap_or(1.),
            settings: json!({"geometry_changes":args["geometry_changes"]}),
        };
        let processes =
            serde_json::from_value(args["studio_processes"].clone()).map_err(|e| e.to_string())?;
        bind_assignments(&mut snapshot, Some(&processes), Some(&revision))?;
        if let Some(mesh_map) = args
            .get("studio_mesh_overrides")
            .and_then(|v| v.as_object())
        {
            for (part_id, path_val) in mesh_map {
                let Some(path_str) = path_val.as_str() else {
                    continue;
                };
                if let Some(part) = snapshot.parts.iter_mut().find(|p| p.part_id == *part_id) {
                    let tris = solid_ingest::indexed_mesh::read_mm(Path::new(path_str))?;
                    let mut m = solid_ingest::assembly::compute_part_metrics(
                        &tris,
                        &part.part_id,
                        &part.source_mesh_path,
                    );
                    m.mesh_sha256 = Some(solid_ingest::indexed_mesh::mesh_digest(&tris));
                    part.meshbin_path = path_str.to_string();
                    part.metrics = m;
                }
            }
        }
        solid_deliver::release::apply_quotes(&mut snapshot, &args["studio_quotes"])?;
        let saved = self.session.assembly.replace(snapshot);
        // A revision-bound request is an inspection. In particular, the
        // legacy datum tool must not persist a preview over the last saved
        // pin recipe, even while looking at a project awaiting migration.
        let project = std::mem::take(&mut self.session.projects);
        let result = self.run_tool(name, args);
        self.session.projects = project;
        self.session.assembly = saved;
        result.map(|mut v| {
            v["studio_revision"] = json!(revision.revision);
            v
        })
    }

    fn run_tool(&mut self, name: &str, args: &Value) -> Result<Value, ToolError> {
        if matches!(
            name,
            "explore_pareto"
                | "proposal_review"
                | "dfm_inspect"
                | "dfm_apply_decision"
                | "bom_switch_process"
                | "deliver_export_pack"
        ) {
            self.session.require_reference()?;
        }
        match name {
            "brief_ingest" => self.brief_ingest(args),
            "zones_update" => self.zones_update(args),
            "explore_pareto" => self.explore_pareto(args),
            "proposal_review" => self.proposal_review(args),
            "dfm_inspect" => self.dfm_inspect(args),
            "dfm_apply_decision" => self.dfm_apply_decision(args),
            "bom_switch_process" => self.bom_switch_process(args),
            "deliver_export_pack" => self.deliver_export_pack(args),
            "zoom_navigate" => self.zoom_navigate(args),
            "occt_apply_dfm_edit" => self.occt_apply_dfm_edit(args),
            "moldflow_run_fast" => self.moldflow_run_fast(args),
            "moldflow_verify_3d_batch" => self.moldflow_verify_3d_batch(args),
            "project_new" => self.project_new(args),
            "project_load" => self.project_load(args),
            "project_save" => self.project_save(args),
            "project_save_as" => self.project_save_as(args),
            "project_close" => self.project_close(args),
            "project_status" => self.project_status(args),
            "fs_list" => self.fs_list(args),
            "fs_read" => self.fs_read(args),
            "fs_write" => self.fs_write(args),
            "fs_import_asset" => self.fs_import_asset(args),
            "fs_move_or_copy" => self.fs_move_or_copy(args),
            "fs_delete" => self.fs_delete(args),
            "viewport_control" => self.viewport_control(args),
            "moldflow_drag_gate" => self.moldflow_drag_gate(args),
            "moldflow_solve_native_3d" => self.moldflow_solve_native_3d(args),
            "printer_list_devices" => self.printer_list_devices(args),
            "printer_slice_plate" => self.printer_slice_plate(args),
            "printer_send_and_start" => self.printer_send_and_start(args),
            "printer_control_status" => self.printer_control_status(args),
            "cad_load_assembly" => self.cad_load_assembly(args),
            "assembly_peel_explode" => self.assembly_peel_explode(args),
            "assembly_group_atomic" => self.assembly_group_atomic(args),
            "assembly_set_color_code" => self.assembly_set_color_code(args),
            "node_explore_options" => self.node_explore_options(args),
            "node_commit_decision" => self.node_commit_decision(args),
            "fab_slice_beads" => self.fab_slice_beads(args),
            "deliver_by_atomic_units" => self.deliver_by_atomic_units(args),
            "mold_analyze_demold" => self.mold_analyze_demold(args),
            "mold_simulate_dfm_morph" => self.mold_simulate_dfm_morph(args),
            "cnc_analyze_toolpath" => self.cnc_analyze_toolpath(args),
            "sla_analyze_orientation" => self.sla_analyze_orientation(args),
            "assembly_optimize_process_mix" | "assembly_evaluate_dfm_delta" => {
                self.assembly_optimize_process_mix(name, args)
            }
            "mold_material_library" => self.mold_material_library(args),
            "mold_simulate_packing_cooling" => self.mold_simulate_packing_cooling(args),
            "mold_simulate_warpage_fea" => self.mold_simulate_warpage_fea(args),
            "mold_verify_undercut_ejector" => self.mold_verify_undercut_ejector(args),
            "cad_import_step" => self.cad_import_step(args),
            "cad_apply_dfm_brep" => self.cad_apply_dfm_brep(args),
            "fea_analyze_load" => self.fea_analyze_load(args),
            "fea_compare_materials" => self.fea_compare_materials(args),
            "export_process_deliverables" => self.export_process_deliverables(args),
            "printer_dispatch_job" => self.printer_dispatch_job(args),
            "octos_optimize_design" => self.octos_optimize_design(args),
            "project_lifecycle_op" => self.project_lifecycle_op(args),
            "sla_slice_tiles" => self.sla_slice_tiles(args),
            "mdo_recommend_process_mix" => self.mdo_recommend_process_mix(args),
            "fea_size_wall_anisotropic" => self.fea_size_wall_anisotropic(args),
            "datum_lock_and_offset" => self.datum_lock_and_offset(args),
            "assembly_verify_deformed_fit" | "assembly_monte_carlo_yield" => {
                self.assembly_verify_deformed_fit(name, args)
            }
            "assembly_simulate_contact_fit" => self.assembly_simulate_contact_fit(args),
            "drawing_export_iso_2d_pdf" => self.drawing_export_iso_2d_pdf(args),
            "geometry_repair_watertight" => self.geometry_repair_watertight(args),
            "geometry_measure_and_interference" => self.geometry_measure_and_interference(args),
            "geometry_direct_edit" => self.geometry_direct_edit(args),
            "cnc_afr_and_gcode" => self.cnc_afr_and_gcode(args),
            "mold_deep_dfm_audit" => self.mold_deep_dfm_audit(args),
            "sheet_metal_unfold_dxf" => self.sheet_metal_unfold_dxf(args),
            "vacuum_cast_crossover" => self.vacuum_cast_crossover(args),
            "drawing_gdt_and_interop_export" => self.drawing_gdt_and_interop_export(args),
            "brep_export_analytic_step" => self.brep_export_analytic_step(args),
            "kinematics_urdf_collision_sweep" => self.kinematics_urdf_collision_sweep(args),
            "kinematics_pose_gravity_fea" => self.kinematics_pose_gravity_fea(args),
            "studio_live_twin_call" => self.studio_live_twin_call(args),
            other => Err(format!("Unknown MCP tool '{}'", other).into()),
        }
    }
}

#[cfg(test)]
mod tests;
