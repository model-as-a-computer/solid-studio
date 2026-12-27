use crate::EngineSession;
use solid_deliver::mdo_advisor::{mdo_recommend_process_mix, MdoRecommendRequest};
use solid_deliver::octos_optimizer::{octos_optimize_design, OctosOptimizeRequest};
use solid_dfm_tco::ledger;
use solid_dfm_tco::process_stages::{
    analyze_cnc_toolpath, analyze_mold_demold, analyze_sla_orientation,
};
use solid_domain::{
    AssemblyDfmDeltaReport, AssemblyGraph, CncToolpathReport, MdoRecommendProcessMixReport,
    MoldDemoldReport, MoldDfmMorphReport, OctosOptimizationReport, ProcessMixOptimizationReport,
    SlaOrientationReport,
};
use solid_moldflow::mechanics::Programs;
use std::path::{Path, PathBuf};

impl EngineSession {
    pub(crate) fn resolve_mesh_path_for_tool(
        &self,
        mesh_path_opt: Option<&Path>,
        part_id_opt: Option<&str>,
    ) -> Result<(PathBuf, Option<String>), String> {
        if let Some(mp) = mesh_path_opt {
            let pid = part_id_opt
                .map(|s| s.to_string())
                .or_else(|| mp.file_stem().map(|s| s.to_string_lossy().to_string()));
            return Ok((mp.to_path_buf(), pid));
        }
        if let Some(pid) = part_id_opt {
            let asm = self
                .assembly
                .as_ref()
                .ok_or("Missing 'mesh_path' and no active assembly loaded")?;
            let part = asm
                .parts
                .iter()
                .find(|p| p.part_id == pid)
                .ok_or_else(|| format!("Part '{}' not found in active assembly", pid))?;
            let mp = if Path::new(&part.meshbin_path).is_file() {
                PathBuf::from(&part.meshbin_path)
            } else {
                PathBuf::from(&part.source_mesh_path)
            };
            return Ok((mp, Some(part.part_id.clone())));
        }
        Err("Missing required field 'mesh_path' (or 'part_id')".to_string())
    }

    fn resolve_assembly_for_v21(
        &self,
        assembly_json_path: Option<&Path>,
        project_dir: Option<&Path>,
    ) -> Result<AssemblyGraph, String> {
        // Reading an explicit candidate must not change the active project.
        let file = match (assembly_json_path, project_dir) {
            (Some(_), Some(_)) => {
                return Err("Specify either assembly_json_path or project_dir".into())
            }
            (Some(p), None) => p.to_owned(),
            (None, Some(p)) => p.join("01_brief/assembly_graph.json"),
            (None, None) => return self.assembly.clone().ok_or("No active assembly".into()),
        };
        let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("Failed to parse AssemblyGraph {}: {e}", file.display()))
    }

    /// Tool 40: `mold_analyze_demold` (`ADR-17` View A).
    pub fn mold_analyze_demold(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        pull_axis: Option<&str>,
        batch_qty: u32,
        mold_steel: &str,
        cavities: u32,
    ) -> Result<MoldDemoldReport, String> {
        let (mp, _) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        analyze_mold_demold(&mp, pull_axis, batch_qty, mold_steel, cavities)
    }

    /// Tool 41: `mold_simulate_dfm_morph` (`ADR-17` View B).
    #[allow(clippy::too_many_arguments)]
    pub fn mold_simulate_dfm_morph(
        &mut self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        step_path: Option<&Path>,
        batch_qty: u32,
        apply_fillet_mm: f64,
        apply_draft_deg: f64,
        remove_undercuts: bool,
        uniform_wall_mm: f64,
        commit_step: bool,
        out_dir: Option<&Path>,
    ) -> Result<MoldDfmMorphReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let steel = resolved_pid
            .as_ref()
            .and_then(|id| {
                self.assembly.as_ref()?.parts.iter().find(|p| {
                    p.part_id == *id
                        && Path::new(&p.meshbin_path) == mp
                        && p.assigned_process == solid_domain::ProcessKind::Mold
                })
            })
            .and_then(|p| p.selected_quote())
            .and_then(|q| q.steel_tool)
            .unwrap_or(false);
        let (mut report, finished) = solid_dfm_tco::morph::preview_for_tool(
            &mp,
            batch_qty,
            apply_fillet_mm,
            apply_draft_deg,
            remove_undercuts,
            uniform_wall_mm,
            steel,
        )?;
        if !commit_step {
            return Ok(report);
        }
        let geometry = finished.ok_or_else(|| {
            report
                .blocked_reason
                .clone()
                .unwrap_or_else(|| "No measured geometry to export".to_string())
        })?;
        let source = solid_occt::dfm_mesh::read_triangles_mm(&mp)?;
        if let Some(file) = step_path {
            let selected = if self.assembly.as_ref().is_some_and(|a| {
                std::fs::canonicalize(&a.source_path)
                    .ok()
                    .is_some_and(|p| Some(p) == std::fs::canonicalize(file).ok())
            }) {
                solid_occt::dfm_input(file, part_id, None, self.assembly.as_ref())
                    .map_err(|e| e.to_string())?
            } else {
                file.to_owned()
            };
            if !solid_deliver::release::same_step_surfaces(&selected, &source) {
                return Err("The STEP input does not match the selected mesh".into());
            }
        }
        let root = out_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| solid_domain::resolve_solidworks_home().join("out/dfm_exports"));
        let id = report
            .finished_mesh_sha256
            .as_ref()
            .ok_or("Missing edited mesh digest")?;
        let name = format!("mold-{id}");
        let file = root.join(format!("{name}.step"));
        std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let verify = |p: &Path| {
            let Ok(v) = solid_occt::inspect_step_brep(p) else {
                return false;
            };
            v.brep_valid
                && v.solid_count == 1
                && v.volume_cm3 > 0.
                && (v.volume_cm3 - report.after_volume_cm3.unwrap_or(0.)).abs() < 0.0001
                && solid_deliver::release::same_step_surfaces(p, &geometry)
        };
        if file.exists() {
            if !verify(&file) {
                return Err("Existing STEP differs from the requested geometry".into());
            }
        } else {
            let time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos();
            let stage = root.join(format!(".{name}-{}-{time}.step", std::process::id()));
            let result = (|| -> Result<(), String> {
                solid_deliver::step::write_faceted_brep_step(
                    &stage,
                    &name,
                    "Solid Studio measured mold preview",
                    &[(name.clone(), geometry.clone())],
                )?;
                if !verify(&stage) {
                    return Err("STEP failed topology, volume or surface verification".into());
                }
                std::fs::hard_link(&stage, &file).map_err(|e| e.to_string())
            })();
            let _ = std::fs::remove_file(&stage);
            result?;
        }
        report.committed_step_path = Some(file.display().to_string());
        report.occt_verified = true;
        if let Some(pid) = resolved_pid.filter(|id| {
            part_id == Some(id.as_str())
                && self
                    .assembly
                    .as_ref()
                    .and_then(|asm| asm.parts.iter().find(|p| p.part_id == *id))
                    .is_some_and(|p| Path::new(&p.meshbin_path) == mp)
        }) {
            if report.source_mesh_sha256 != *id {
                self.issued_edits.insert(
                    pid,
                    ledger::IssuedEdit {
                        original: report.source_mesh_sha256.clone(),
                        finished: id.clone(),
                        mesh: geometry,
                        path: file,
                        process: solid_domain::ProcessKind::Mold,
                    },
                );
            }
        }
        Ok(report)
    }

    /// Tool 42: `cnc_analyze_toolpath` (`ADR-17` Standalone 5-Axis vs 3-Axis CNC).
    pub fn cnc_analyze_toolpath(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        batch_qty: u32,
        material: &str,
        cutter_diameter_mm: f64,
        enlarge_fillet_mm: f64,
    ) -> Result<CncToolpathReport, String> {
        let (mp, _) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        analyze_cnc_toolpath(
            &mp,
            batch_qty,
            material,
            cutter_diameter_mm,
            enlarge_fillet_mm,
        )
    }

    /// Tool 43: `sla_analyze_orientation` (`ADR-17` Standalone SLA Vat Orientation).
    pub fn sla_analyze_orientation(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        batch_qty: u32,
        layer_thickness_mm: f64,
        wall_thickness_mm: f64,
        resin_type: &str,
    ) -> Result<SlaOrientationReport, String> {
        let (mp, _) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        analyze_sla_orientation(
            &mp,
            batch_qty,
            layer_thickness_mm,
            wall_thickness_mm,
            resin_type,
        )
    }

    /// Tool 44: `assembly_optimize_process_mix` (`ADR-18` Global Batch & Cost-Driven Allocator).
    pub fn assembly_optimize_process_mix(
        &mut self,
        assembly_json_path: Option<&Path>,
        project_dir: Option<&Path>,
        batch_qty: u32,
        strategy: &str,
        target_unit_budget_cny: Option<f64>,
        min_safety_factor: f64,
    ) -> Result<ProcessMixOptimizationReport, String> {
        self.allocate_checked(
            assembly_json_path,
            project_dir,
            batch_qty,
            strategy,
            target_unit_budget_cny,
            min_safety_factor,
            1.,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn allocate_checked(
        &mut self,
        file: Option<&Path>,
        project: Option<&Path>,
        batch: u32,
        strategy: &str,
        cap: Option<f64>,
        target: f64,
        load: f64,
        programs: Option<&Programs>,
    ) -> Result<ProcessMixOptimizationReport, String> {
        let mut candidate = self.resolve_assembly_for_v21(file, project)?;
        let mut report = solid_dfm_tco::allocation::optimize(
            &mut candidate,
            batch,
            strategy,
            cap,
            target,
            load,
            programs,
        )?;
        // An external assembly is a quote request and is never written to an
        // unrelated open project. Failed guardrails leave state untouched.
        if file.is_some() || project.is_some() {
            report.applied = false;
        }
        if report.applied {
            self.assembly = Some(candidate);
            self.sync_assembly_to_project(&format!(
                "全局成本工艺重排 ({}, N={} 台, 单台 ¥{:.2})",
                report.strategy, report.batch_qty, report.total_unit_tco_cny
            ))?;
        }
        Ok(report)
    }

    /// Tool 45: `assembly_evaluate_dfm_delta` (`ADR-18` Before-vs-After DFM Ledger).
    pub fn assembly_evaluate_dfm_delta(
        &mut self,
        project_dir: Option<&Path>,
        assembly_json_path: Option<&Path>,
        batch_qty_opt: Option<u32>,
    ) -> Result<AssemblyDfmDeltaReport, String> {
        self.evaluate_changes(
            assembly_json_path,
            project_dir,
            batch_qty_opt,
            1.,
            1.8,
            None,
            &ledger::Proposed::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_changes(
        &self,
        file: Option<&Path>,
        project: Option<&Path>,
        batch: Option<u32>,
        load: f64,
        target: f64,
        programs: Option<&Programs>,
        proposals: &ledger::Proposed,
    ) -> Result<AssemblyDfmDeltaReport, String> {
        let asm = self.resolve_assembly_for_v21(file, project)?;
        let mut active = ledger::Issued::new();
        if project.is_none() && file.is_none() {
            for (id, edit) in &self.issued_edits {
                if !asm
                    .parts
                    .iter()
                    .any(|p| p.part_id == *id && p.assigned_process == edit.process)
                {
                    continue;
                }
                if !solid_deliver::release::same_step_surfaces(&edit.path, &edit.mesh) {
                    return Err(format!("Issued geometry is missing or stale for {id}"));
                }
                active.insert(id.clone(), edit.clone());
            }
        }
        ledger::evaluate(
            &asm,
            batch.unwrap_or(asm.batch_qty),
            load,
            target,
            programs,
            &active,
            proposals,
        )
    }

    /// Tool 56: `octos_optimize_design` — autonomous 3-stage FEA + Pareto TCO + DFM optimizer.
    pub fn octos_optimize_design(
        &self,
        assembly_path: Option<&Path>,
        batch_qty: u32,
        target_unit_cost_cny: f64,
        min_load_kg: f64,
        min_fos: f64,
        locked_part_ids: &[String],
    ) -> Result<OctosOptimizationReport, String> {
        octos_optimize_design(&OctosOptimizeRequest {
            assembly_path,
            active_assembly: self.assembly.as_ref(),
            batch_qty,
            target_unit_cost_cny,
            min_load_kg,
            min_fos,
            locked_part_ids,
        })
    }

    /// Tool 59 (`ADR-20`): `mdo_recommend_process_mix` — 6-dim MDO allocator with 5th process `SLS/MJF PA12-GF`.
    #[allow(clippy::too_many_arguments)]
    pub fn mdo_recommend_process_mix(
        &self,
        project_dir: Option<&Path>,
        assembly_path: Option<&Path>,
        initial_batch: u32,
        scale_batch: u32,
        scenario_template: &str,
        load_kg: Option<f64>,
        min_fos: f64,
        surface_grade: &str,
        budget_cap_cny: Option<f64>,
        locked_part_ids: &[String],
    ) -> Result<MdoRecommendProcessMixReport, String> {
        mdo_recommend_process_mix(&MdoRecommendRequest {
            project_dir,
            assembly_path,
            active_assembly: self.assembly.as_ref(),
            initial_batch,
            scale_batch,
            scenario_template,
            load_kg,
            min_fos,
            surface_grade,
            budget_cap_cny,
            locked_part_ids,
        })
    }
}
