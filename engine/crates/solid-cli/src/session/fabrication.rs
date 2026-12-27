use crate::EngineSession;
use solid_deliver::fab_beads::{slice_part_to_sbd1_beads, FabSliceRequest};
use solid_deliver::print_bay::{default_print_bay_out_dir, slice_review_plate, PlateSource, PrintBayError, PrintResult};
use solid_deliver::printer_dispatch::printer_dispatch_job;
use solid_deliver::process_deliverables::{
    export_process_deliverables, ExportProcessDeliverablesRequest,
};
use solid_deliver::unit_delivery::export_deliverables_by_atomic_units;
use solid_domain::{
    AtomicUnitsDeliveryReport, FabSliceBeadsReport, PrintPlateManifest, PrinterDeviceInfo,
    PrinterDispatchJobReport, PrinterJobStatus, ProcessDeliverablesReport, SlaSliceTilesReport,
    Stage,
};
use solid_moldflow::sla_slicer::{slice_sla_tiles, SlaSliceTilesRequest};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

impl EngineSession {
    pub fn printer_list_devices(&self, include_virtual: bool) -> Vec<PrinterDeviceInfo> {
        self.print_bay.list_devices(include_virtual)
    }

    pub fn printer_slice_plate(
        &mut self,
        part_ids: Option<&[String]>,
        printer_id: &str,
        material: &str,
        layer_height_mm: f64,
        out_dir_opt: Option<&Path>,
    ) -> PrintResult<PrintPlateManifest> {
        let out_dir = out_dir_opt
            .map(|p| p.to_path_buf())
            .unwrap_or_else(default_print_bay_out_dir);
        let source = match self.assembly.as_ref() {
            Some(graph) => PlateSource::Assembly(graph),
            None if self.require_reference().is_ok() => PlateSource::AdoraExample,
            None => return Err(PrintBayError::Slice(
                "Load a CAD design before slicing, or select the adora_nano example explicitly.".into(),
            )),
        };
        slice_review_plate(
            &out_dir,
            printer_id,
            material,
            layer_height_mm,
            part_ids,
            source,
        )
    }

    pub fn printer_send_and_start(
        &mut self,
        printer_id: &str,
        plate_job_path: &str,
        ams_tray_index: usize,
        confirmed: bool,
        approval: Option<(&str, &str)>,
    ) -> PrintResult<PrinterJobStatus> {
        self.print_bay.send_and_start(
            printer_id,
            plate_job_path,
            ams_tray_index,
            confirmed,
            approval,
        )
    }

    pub fn printer_control_status(
        &mut self,
        printer_id: &str,
        action: &str,
        target_layer: Option<u32>,
    ) -> PrintResult<PrinterJobStatus> {
        self.print_bay
            .control_status(printer_id, action, target_layer)
    }

    /// Tool 38: `fab_slice_beads` — Run REAL Makepad Fab slicer/toolpath/gcode/package to emit `SBD1` + `.gcode.3mf`.
    #[allow(clippy::too_many_arguments)]
    pub fn fab_slice_beads(
        &mut self,
        part_id_opt: Option<&str>,
        stl_path_opt: Option<&Path>,
        layer_height_mm: f32,
        nozzle_mm: f32,
        infill_pct: f32,
        infill_pattern: &str,
        wall_loops: usize,
        support_enabled: bool,
        out_dir_opt: Option<&Path>,
    ) -> Result<FabSliceBeadsReport, String> {
        let mut member = None;
        let (resolved_part_id, input_mesh_path): (String, PathBuf) = if let Some(stl) = stl_path_opt
        {
            let pid = part_id_opt.map(|s| s.to_string()).unwrap_or_else(|| {
                stl.file_stem()
                    .map(|x| x.to_string_lossy().to_string())
                    .unwrap_or_else(|| "part".to_string())
            });
            (pid, stl.to_path_buf())
        } else if let Some(pid) = part_id_opt {
            let asm = self.assembly.as_ref().ok_or(
                "No active assembly loaded; pass stl_path or call cad_load_assembly first",
            )?;
            let part = if let Some(p) = asm.parts.iter().find(|p| p.part_id == pid) {
                p
            } else {
                let mut members = asm.parts.iter().filter(|p| p.unit_id == pid);
                let p = members
                    .next()
                    .ok_or_else(|| format!("Unknown part or unit '{pid}'"))?;
                if members.next().is_some() {
                    return Err(
                        "Select one part or use deliver_by_atomic_units for the complete unit"
                            .into(),
                    );
                }
                p
            };
            if solid_ingest::assembly::source_sha256(Path::new(&asm.source_path))
                .map_err(|e| e.to_string())?
                != asm.loaded_source_sha256
            {
                return Err("Source changed. Reload the assembly before slicing.".into());
            }
            member = Some(part);
            (part.part_id.clone(), PathBuf::from(&part.meshbin_path))
        } else {
            return Err("Either 'part_id' or 'stl_path' must be provided".to_string());
        };

        let out_dir = out_dir_opt
            .map(|p| p.to_path_buf())
            .or_else(|| self.assembly_out_dir.as_ref().map(|d| d.join("fab_beads")))
            .unwrap_or_else(|| solid_domain::resolve_solidworks_home().join("out/fab_beads"));

        let request = FabSliceRequest {
            part_id: &resolved_part_id,
            input_mesh_path: &input_mesh_path,
            out_dir: &out_dir,
            layer_height_mm,
            nozzle_mm,
            infill_pct,
            infill_pattern,
            wall_loops,
            support_enabled,
        };
        let rep = if let Some(part) = member {
            solid_deliver::fab_beads::slice_member(&request, part)?
        } else {
            slice_part_to_sbd1_beads(&request)?
        };

        if self.projects.is_open() {
            let _ = self.projects.fs_import_asset(
                Path::new(&rep.beads_path),
                "ship",
                "copy",
                Some(&format!("{}.beads", resolved_part_id)),
                Some("Makepad Fab 真 3D 挤出丝路径 (.beads SBD1)"),
                Some(&format!(
                    "{} 层 · {} 移动 · {} 填充 · {:.1} g",
                    rep.layer_count, rep.total_moves, rep.infill_pattern, rep.filament_g
                )),
            );
            let _ = self.projects.fs_import_asset(
                Path::new(&rep.gcode_3mf_path),
                "ship",
                "copy",
                Some(&format!("{}.gcode.3mf", resolved_part_id)),
                Some("Makepad Fab 真切片打印包 (.gcode.3mf)"),
                Some(&format!(
                    "{:.1} min · {:.1} g · 外墙 {} / 填充 {}",
                    rep.print_time_min,
                    rep.filament_g,
                    rep.role_counts.outer_wall,
                    rep.role_counts.infill
                )),
            );
        }

        Ok(rep)
    }

    /// Tool 39: `deliver_by_atomic_units` — Package downstream outputs strictly grouped by `ManufacturingUnit`.
    pub fn deliver_by_atomic_units(
        &mut self,
        out_dir_opt: Option<&Path>,
        unit_ids_filter: Option<&[String]>,
    ) -> Result<AtomicUnitsDeliveryReport, String> {
        let asm = self
            .assembly
            .as_ref()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;
        let out_dir = out_dir_opt
            .map(|p| p.to_path_buf())
            .or_else(|| self.assembly_out_dir.as_ref().map(|d| d.join("units")))
            .unwrap_or_else(|| solid_domain::resolve_solidworks_home().join("out/units"));

        let out_dir = if out_dir_opt.is_none() && out_dir.exists() {
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos();
            out_dir.with_file_name(format!("units-{time}"))
        } else {
            out_dir
        };
        let report = export_deliverables_by_atomic_units(asm, &out_dir, unit_ids_filter)?;
        self.active_stage = Stage::Ship;

        if self.projects.is_open() {
            let _ = self.projects.fs_import_asset(
                Path::new(&report.manifest_path),
                "ship",
                "copy",
                Some("units_manifest.json"),
                Some("按不可分制造单元分桶交付清单 (.json)"),
                Some(&format!(
                    "{} · {} 制造单元 · {} 文件 · SHA-256",
                    if report.status == "inspection_only" {
                        "仅供检查"
                    } else {
                        "草案"
                    },
                    report.total_units,
                    report.total_files
                )),
            );
        }
        Ok(report)
    }

    /// Tool 54: `export_process_deliverables` — complete 4-process factory manufacturing pack.
    pub fn export_process_deliverables(
        &self,
        assembly_path: Option<&Path>,
        batch_qty: u32,
        out_dir: Option<&Path>,
        unit_overrides: Option<&HashMap<String, String>>,
        material_id: Option<&str>,
    ) -> Result<ProcessDeliverablesReport, String> {
        export_process_deliverables(&ExportProcessDeliverablesRequest {
            assembly_path,
            active_assembly: self.assembly.as_ref(),
            batch_qty,
            out_dir,
            unit_overrides,
            material_id,
        })
    }

    /// Tool 55: `printer_dispatch_job` — multi-printer validator, build-volume checker & queue.
    pub fn printer_dispatch_job(
        &self,
        file_path: &Path,
        printer_profile: &str,
        mode: &str,
        endpoint_url: Option<&str>,
        jobs_db_override: Option<&Path>,
    ) -> Result<PrinterDispatchJobReport, String> {
        printer_dispatch_job(
            file_path,
            printer_profile,
            mode,
            endpoint_url,
            jobs_db_override,
        )
    }

    /// Tool 58 (`v2.6` / `v1.1.0`): `sla_slice_tiles` — Pure-Rust True `SLD1` SLA Tile & Laser Hatch Slicer.
    #[allow(clippy::too_many_arguments)]
    pub fn sla_slice_tiles(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        tilt_deg: f64,
        layer_height_mm: f64,
        hollow_enabled: bool,
        wall_thickness_mm: f64,
        lattice_infill: bool,
        drain_holes_enabled: bool,
        printer_arch: &str,
        out_sld_path: Option<&Path>,
    ) -> Result<SlaSliceTilesReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        slice_sla_tiles(&SlaSliceTilesRequest {
            mesh_path: mp,
            part_id: resolved_pid,
            tilt_deg,
            layer_height_mm,
            hollow_enabled,
            wall_thickness_mm,
            lattice_infill,
            drain_holes_enabled,
            printer_arch: printer_arch.to_string(),
            out_sld_path: out_sld_path.map(|p| p.to_path_buf()),
        })
    }
}
