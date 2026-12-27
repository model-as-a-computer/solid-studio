use super::*;

#[derive(Deserialize)]
struct Export<'a> {
    #[serde(alias = "path")]
    assembly_path: Option<PathBuf>,
    batch_qty: Option<u32>,
    out_dir: Option<PathBuf>,
    material_id: Option<&'a str>,
    unit_overrides: Option<std::collections::HashMap<String, String>>,
    workspace: Option<solid_deliver::release::Revision>,
}
#[derive(Deserialize)]
struct Dispatch<'a> {
    file_path: PathBuf,
    printer_profile: Option<&'a str>,
    mode: Option<&'a str>,
    endpoint_url: Option<&'a str>,
    jobs_db_path: Option<PathBuf>,
    manifest_path: Option<PathBuf>,
    manifest_sha256: Option<&'a str>,
    revision: Option<&'a str>,
}
#[derive(Deserialize)]
struct Lifecycle<'a> {
    action: &'a str,
    project_name: Option<&'a str>,
    source_path: Option<PathBuf>,
    project_dir: Option<PathBuf>,
    role: Option<&'a str>,
    content: Option<&'a str>,
}

#[derive(Deserialize)]
struct OctosOptimizeDesign {
    #[serde(alias = "path")]
    assembly_path: Option<PathBuf>,
    batch_qty: Option<u32>,
    target_unit_cost_cny: Option<f64>,
    min_load_kg: Option<f64>,
    min_fos: Option<f64>,
    locked_part_ids: Option<Vec<String>>,
}
#[derive(Deserialize)]
struct SlaSliceTiles<'a> {
    #[serde(alias = "path")]
    mesh_path: Option<PathBuf>,
    part_id: Option<&'a str>,
    printer_arch: Option<&'a str>,
    tilt_deg: Option<f64>,
    layer_height_mm: Option<f64>,
    hollow_enabled: Option<bool>,
    wall_thickness_mm: Option<f64>,
    lattice_infill: Option<bool>,
    drain_holes_enabled: Option<bool>,
    out_sld_path: Option<PathBuf>,
}

impl McpServer {
    pub(super) fn export_process_deliverables(&mut self, args: &Value) -> Result<Value, ToolError> {
        let Export {
            assembly_path,
            batch_qty,
            out_dir,
            material_id,
            unit_overrides,
            workspace,
        } = input(args)?;
        let batch_qty = batch_qty.unwrap_or(200);
        if args.get("workspace").is_some() {
            let revision = workspace.ok_or("Invalid workspace revision")?;
            let req = solid_deliver::process_deliverables::ExportProcessDeliverablesRequest {
                active_assembly: self.session.assembly.as_ref(),
                assembly_path: assembly_path.as_deref(),
                batch_qty,
                out_dir: out_dir.as_deref(),
                unit_overrides: unit_overrides.as_ref(),
                material_id,
            };
            let rep = solid_deliver::process_deliverables::export_revision(&req, Some(&revision))?;
            return Ok(serde_json::to_value(rep).map_err(|e| e.to_string())?);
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

    pub(super) fn printer_dispatch_job(&mut self, args: &Value) -> Result<Value, ToolError> {
        let req: Dispatch = input(args)?;
        let printer_profile = req.printer_profile.unwrap_or("bambu_x1c");
        let approved = solid_deliver::release::verify_job(
            req.manifest_path
                .as_deref()
                .ok_or("Missing package manifest")?,
            req.manifest_sha256.ok_or("Missing manifest hash")?,
            req.revision.ok_or("Missing revision")?,
            &req.file_path,
            printer_profile,
        )?;
        let rep = solid_deliver::printer_dispatch::dispatch_checked(
            &req.file_path,
            printer_profile,
            req.mode.unwrap_or("virtual_queue"),
            req.endpoint_url,
            req.jobs_db_path.as_deref(),
            Some(&approved),
        )?;
        Ok(serde_json::to_value(&rep).map_err(|e| e.to_string())?)
    }

    pub(super) fn octos_optimize_design(&mut self, args: &Value) -> Result<Value, ToolError> {
        let OctosOptimizeDesign {
            assembly_path,
            batch_qty,
            target_unit_cost_cny,
            min_load_kg,
            min_fos,
            locked_part_ids,
        } = input(args)?;
        let batch_qty = batch_qty.unwrap_or(200);
        let target_unit_cost_cny = target_unit_cost_cny.unwrap_or(10_000.0);
        let min_load_kg = min_load_kg.unwrap_or(1.0);
        let min_fos = min_fos.unwrap_or(2.0);
        let locked_part_ids = locked_part_ids.unwrap_or_default();

        if args.get("mechanical_by_part").is_some() || args.get("process_pool").is_some() {
            use solid_deliver::octos_optimizer::{optimize_with_pool, OctosOptimizeRequest};
            let settings = args
                .get("mechanical_by_part")
                .map(|v| serde_json::from_value(v.clone()))
                .transpose()
                .map_err(|e| e.to_string())?;
            let scale = args["scale_batch"]
                .as_u64()
                .unwrap_or(batch_qty.max(5000) as u64);
            let report = optimize_with_pool(
                &OctosOptimizeRequest {
                    assembly_path: assembly_path.as_deref(),
                    active_assembly: self.session.assembly.as_ref(),
                    batch_qty,
                    target_unit_cost_cny,
                    min_load_kg,
                    min_fos,
                    locked_part_ids: &locked_part_ids,
                },
                settings.as_ref(),
                &args["studio_quotes"],
                u32::try_from(scale).map_err(|_| "Invalid scale_batch")?,
                &args["process_pool"],
            )?;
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

    pub(super) fn project_lifecycle_op(&mut self, args: &Value) -> Result<Value, ToolError> {
        let Lifecycle {
            action,
            project_name,
            source_path,
            project_dir,
            role,
            content,
        } = input(args)?;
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

    pub(super) fn sla_slice_tiles(&mut self, args: &Value) -> Result<Value, ToolError> {
        let SlaSliceTiles {
            mesh_path,
            part_id,
            printer_arch,
            tilt_deg,
            layer_height_mm,
            hollow_enabled,
            wall_thickness_mm,
            lattice_infill,
            drain_holes_enabled,
            out_sld_path,
        } = input(args)?;
        let printer_arch = printer_arch.unwrap_or("bottom_up_msla");
        let tilt_deg = tilt_deg.unwrap_or(35.0);
        let hollow_enabled = hollow_enabled.unwrap_or(true);
        let wall_thickness_mm = wall_thickness_mm.unwrap_or(2.0);
        let lattice_infill = lattice_infill.unwrap_or(true);
        let drain_holes_enabled = drain_holes_enabled.unwrap_or(true);
        let arch = printer_arch.to_ascii_lowercase();
        let layer_height_mm =
            layer_height_mm.unwrap_or(if arch.contains("laser") || arch.contains("top_down") {
                0.1
            } else {
                0.05
            });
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
}
