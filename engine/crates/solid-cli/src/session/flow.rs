use crate::study_files;
use crate::EngineSession;
use solid_dfm_tco::adora_reference::DfmTcoModel;
use solid_domain::{
    GatePoint, MoldflowCandidateResult, MoldflowDragGateResult, MoldflowReconciliationReport,
    Native3dReconciliationReport, Stage, ViewportMode,
};
use solid_moldflow::fast_flow::GateCandidateConfig;
use std::path::Path;

impl EngineSession {
    fn check_reference_edit(&self, apply: bool) -> Result<(), String> {
        if apply
            && (self.is_blank_project || self.projects.has_workspace() || self.assembly.is_some())
        {
            return Err("Use an M02 reference project to apply a runner budget. On other parts use the member surface preview.".into());
        }
        Ok(())
    }

    fn select_reference_runner(&mut self, id: &str, model: DfmTcoModel) {
        self.active_stage = Stage::Tune;
        self.viewport_mode = ViewportMode::Dfm;
        self.model = model;
        self.viewport.candidate_id = id.to_string();
        if let Some(manifest) = &mut self.projects.manifest {
            manifest
                .ui_compat
                .insert("m02_runner_budget".into(), serde_json::json!(id));
            manifest.ui_compat.insert(
                "reference_viewport".into(),
                serde_json::json!(&self.viewport),
            );
        }
    }

    /// Screen one M02 runner. Preview calls leave the active project alone.
    pub fn run_moldflow_fast(
        &mut self,
        resin_id: &str,
        candidate_id: &str,
        custom_gates: Option<Vec<GatePoint>>,
        runner_kind: Option<&str>,
        apply_decision: bool,
    ) -> Result<MoldflowCandidateResult, String> {
        self.check_reference_edit(apply_decision)?;
        if apply_decision && custom_gates.is_some() {
            return Err("Custom reference gates do not have an approved M02 budget".into());
        }
        let custom_cfg = custom_gates.map(|gates| {
            let rk = runner_kind.unwrap_or("hot_runner_custom").to_string();
            let is_hot = !rk.to_ascii_lowercase().contains("cold");
            GateCandidateConfig {
                id: candidate_id.to_string(),
                name: format!("{} · 自定义浇口布局", candidate_id),
                runner_kind: rk,
                is_hot_runner: is_hot,
                sprue_diam_mm: if is_hot { 0.0 } else { 8.5 },
                fill_time_s: if is_hot { 2.40 } else { 3.10 },
                gates,
            }
        });

        let baseline_tco = 1680.0;
        let res = solid_moldflow::run_fast_flow_candidate(
            resin_id,
            candidate_id,
            None,
            custom_cfg,
            baseline_tco,
        )?;
        if apply_decision {
            let price = res.m02_piece_cost_cny.ok_or("Missing reference price")?;
            let mut model = self.model.clone();
            model
                .apply_moldflow_gate_decision(&res.candidate_id)
                .map_err(|e| e.to_string())?;
            self.select_reference_runner(&res.candidate_id, model);
            self.sync_active_project_dirty(
                &format!(
                    "采纳模流方案 {} (M02 单件 ¥{:.0} -> 整机 TCO ¥{:.0})",
                    res.candidate_id,
                    price,
                    self.model.compute_bom_ledger().unit_tco_cny
                ),
                true,
            );
        }
        Ok(res)
    }

    /// ADR-10 Part B Layer 2: Full reconciliation + OpenFOAM 3D case generation.
    pub fn run_moldflow_3d_batch(
        &mut self,
        resin_id: &str,
        openfoam_out_dir: Option<&Path>,
    ) -> Result<MoldflowReconciliationReport, String> {
        solid_moldflow::run_full_moldflow_reconciliation(
            resin_id,
            None,
            None,
            openfoam_out_dir,
            1680.0,
        )
    }

    /// Recompute the reference field. A preview owns an isolated output.
    /// A committed edit changes the model only after a successful import.
    pub fn moldflow_drag_gate(
        &mut self,
        resin_id: &str,
        candidate_id: &str,
        gate_index: usize,
        pos_mm: Option<[f64; 3]>,
        delta_mm: Option<[f64; 3]>,
        apply_decision: bool,
    ) -> Result<MoldflowDragGateResult, String> {
        self.check_reference_edit(apply_decision)?;
        let scratch = study_files::StudyFiles::new()?;
        let tmp_mfield = scratch.path().join("preview.mfield");
        let id = candidate_id.trim().to_ascii_uppercase();
        if solid_domain::m02_reference_quote(&id).is_none() {
            return Err("Unknown reference runner".into());
        }
        let key = format!("m02_gates_{id}");
        let previous = self
            .projects
            .manifest
            .as_ref()
            .and_then(|m| m.ui_compat.get(&key))
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|e| format!("Unreadable saved gate positions: {e}"))?;
        let (mut res, locations) = solid_moldflow::move_reference_gate(
            resin_id,
            &id,
            gate_index,
            pos_mm,
            delta_mm,
            1680.0,
            None,
            Some(&tmp_mfield),
            previous,
        )?;

        if !apply_decision {
            scratch.persist();
            return Ok(res);
        }
        let mut model = self.model.clone();
        model
            .apply_moldflow_gate_decision(&res.candidate_id)
            .map_err(|e| e.to_string())?;
        if self.projects.is_open() {
            let root = self
                .projects
                .active_root()
                .map_err(|e| e.to_string())?
                .to_path_buf();
            let rel_sub = format!(
                "moldflow_3d_fields/m02_{}_field.mfield",
                res.candidate_id.to_ascii_lowercase()
            );
            let entry = self
                .projects
                .fs_import_asset(
                    &tmp_mfield,
                    "tune",
                    "copy",
                    Some(&rel_sub),
                    Some(&format!(
                        "M02 {} 交互拖浇口 3D 顶点场 (.mfield)",
                        res.candidate_id
                    )),
                    Some(&format!(
                        "浇口 #{} -> ({:.1}, {:.1}, {:.1}) mm · 锁模 {:.1}T",
                        res.gate_index,
                        res.snapped_pos_mm[0],
                        res.snapped_pos_mm[1],
                        res.snapped_pos_mm[2],
                        res.after_clamping_ton
                    )),
                )
                .map_err(|e| e.to_string())?;
            res.mfield_path = Some(root.join(&entry.path).display().to_string());
            if let Some(manifest) = &mut self.projects.manifest {
                manifest.ui_compat.insert(key, serde_json::json!(locations));
            }
        } else {
            scratch.persist();
        }
        self.select_reference_runner(&res.candidate_id, model);
        self.sync_active_project_dirty(
            &format!(
                "拖动浇口 {} #{} 至 ({:.1},{:.1},{:.1}) mm -> 锁模 {:.1}T",
                res.candidate_id,
                res.gate_index,
                res.snapped_pos_mm[0],
                res.snapped_pos_mm[1],
                res.snapped_pos_mm[2],
                res.after_clamping_ton
            ),
            true,
        );
        Ok(res)
    }

    /// ADR-13 Tool 27: Execute or inspect a separate M02 reference study
    /// with independent source and method labels.
    pub fn moldflow_solve_native_3d(
        &mut self,
        out_dir_opt: Option<&Path>,
        force_rerun: bool,
        part_id_opt: Option<&str>,
        resin_id_opt: Option<&str>,
        candidates_opt: Option<&[String]>,
    ) -> Result<Native3dReconciliationReport, String> {
        let rep = solid_moldflow::solve_native_3d_openfoam(
            out_dir_opt,
            force_rerun,
            part_id_opt,
            resin_id_opt,
            candidates_opt,
        )?;
        // A reference study has no membership in the active document.
        // Return its explicit paths without altering the project, viewport
        // or saved files. Issued work uses the selected member study.
        Ok(rep)
    }
}
