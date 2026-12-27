#![recursion_limit = "512"]

pub mod mcp;
mod study_files;
pub mod seed;

use solid_deliver::adora_reference::export_delivery_pack;
use solid_deliver::fab_beads::{slice_part_to_sbd1_beads, FabSliceRequest};
use solid_deliver::iso_drawing_pdf::{drawing_export_iso_2d_pdf, Iso2dDrawingRequest};
use solid_deliver::mdo_advisor::{
    mdo_recommend_process_mix, resolve_assembly_for_v30, MdoRecommendRequest,
};
use solid_deliver::octos_optimizer::{octos_optimize_design, OctosOptimizeRequest};
use solid_deliver::print_bay::{
    default_print_bay_out_dir, slice_review_plate, PrintResult, VirtualPrinterSession,
};
use solid_deliver::printer_dispatch::printer_dispatch_job;
use solid_deliver::process_deliverables::{
    export_process_deliverables, ExportProcessDeliverablesRequest,
};
use solid_deliver::unit_delivery::export_deliverables_by_atomic_units;
use solid_dfm_tco::process_stages::{
    analyze_cnc_toolpath, analyze_mold_demold, analyze_sla_orientation,
};
use solid_dfm_tco::ledger;
use solid_dfm_tco::adora_reference::{default_proposal_snapshot, DfmTcoModel};
use solid_moldflow::mechanics::Programs;
use solid_domain::{
    default_spatial_zones, AssemblyContactFitReport, AssemblyDeformedFitReport,
    AssemblyDfmDeltaReport, AssemblyGraph, AssemblyMonteCarloYieldReport, AssemblyRollup,
    AtomicUnitsDeliveryReport, BubbleUpLedger, CadApplyDfmBrepReport, CadImportStepReport,
    CncToolpathReport, ColorCodeMode, DatumLockAndOffsetReport, DecisionState, DesignBrief,
    FabSliceBeadsReport, FeaCompareMaterialsReport, FeaLoadReport, FeaSizeWallAnisotropicReport,
    GatePoint, Iso2dDrawingPdfReport, ManufacturingProcess, ManufacturingUnit,
    MaterialLibraryResponse, MdoRecommendProcessMixReport, MoldDemoldReport, MoldDfmMorphReport,
    MoldflowCandidateResult, MoldflowDragGateResult, MoldflowReconciliationReport,
    Native3dReconciliationReport, OcctDfmEditRequest, OcctDfmEditResult, OcctInspectReport,
    OctosOptimizationReport, PackingCoolingReport, PartNode, PeelViewMode, PrintPlateManifest,
    PrinterDeviceInfo, PrinterDispatchJobReport, PrinterJobStatus, ProcessDeliverablesReport,
    ProcessKind, ProcessMixOptimizationReport, ProjectLifecycleOpReport, ProposalSnapshot,
    ProposalStatus, SlaOrientationReport, SlaSliceTilesReport, SpatialZone, Stage, StudioState,
    UndercutEjectorReport, ViewportControlState, ViewportMode, WarpageFeaReport, ZoomBreadcrumb,
    ZoomLevel, ZoomScopeState, ZoneKind,
};
use solid_ingest::assembly::{
    default_unit_id, default_unit_name, quote_part_options,
    LoadedAssemblyOutput,
};
use solid_ingest::{default_refs_dirs, ingest_workspace};
use solid_moldflow::assembly_fit::{
    assembly_monte_carlo_yield, assembly_simulate_contact_fit, assembly_verify_deformed_fit,
};
use solid_moldflow::bvh_undercut::analyze_undercut_and_ejector;
use solid_moldflow::datum_lock::{datum_lock_and_offset, DatumLockRequest, SpatialPinInput};
use solid_moldflow::fast_flow::GateCandidateConfig;
use solid_moldflow::materials_db::query_material_library;
use solid_moldflow::packing_cooling::{simulate_packing_and_cooling, PackingCoolingRequest};
use solid_moldflow::sla_slicer::{slice_sla_tiles, SlaSliceTilesRequest};
use solid_moldflow::structural_fea::{
    fea_analyze_load, fea_compare_materials, fea_size_wall_anisotropic, FeaLoadRequest,
    FeaSizeWallAnisotropicRequest,
};
use solid_moldflow::warpage_fea::{simulate_warpage_fea, WarpageFeaRequest};
use solid_occt::{cad_apply_dfm_brep, import_step_assembly, CadApplyDfmBrepRequest};
use solid_physics::adora_reference::solve_variant_physics;
use solid_project::lifecycle_op::{project_lifecycle_op, ProjectLifecycleOpRequest};
use solid_project::{
    FsDeleteResult, FsListEntry, FsReadResult, ManifestEntry, ProjectCloseReport,
    ProjectIntegritySummary, ProjectManager, ProjectManifest, ProjectStatusReport,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Return payload for `EngineSession::assembly_peel_explode`.
pub type PeelExplodeResult = (
    PeelViewMode,
    f32,
    Vec<String>,
    BTreeMap<String, [f32; 3]>,
    AssemblyRollup,
);

/// Return payload for `EngineSession::assembly_set_color_code`.
pub type ColorCodeResult = (
    ColorCodeMode,
    BTreeMap<String, [f32; 4]>,
    Vec<serde_json::Value>,
    AssemblyRollup,
);

/// Stateful engine session shared between `solid-gen` and `solid-mcp` (v2.0: ADR-01..ADR-15).
#[derive(Debug, Clone)]
pub struct EngineSession {
    pub active_stage: Stage,
    pub viewport_mode: ViewportMode,
    pub selected_plan_id: String,
    pub zoom_level: ZoomLevel,
    pub zoom_target_id: String,
    pub zoom_fullscreen: bool,
    pub zoom_selected_variant: Option<String>,
    pub brief: DesignBrief,
    pub zones: Vec<SpatialZone>,
    pub proposal: ProposalSnapshot,
    pub model: DfmTcoModel,
    pub adora_dir: PathBuf,
    pub so102_dir: PathBuf,
    pub last_delivery: Option<solid_domain::DeliveryManifest>,
    /// ADR-11 active `.solidproj/` project bundle & sandboxed file-ops manager.
    pub projects: ProjectManager,
    /// ADR-12 interactive 3D viewport camera / section / field / playback state.
    pub viewport: ViewportControlState,
    /// ADR-14 Direct 3D Print Bay virtual/LAN printer session & slice manifest.
    pub print_bay: VirtualPrinterSession,
    /// ADR-15 Universal Zero-Hardcoding CAD Assembly Graph (`.urdf` / `.stl` / `.stp`).
    pub assembly: Option<AssemblyGraph>,
    /// ADR-15 Directory where per-part `.meshbin` and `assembly_graph.json` were baked.
    pub assembly_out_dir: Option<PathBuf>,
    /// ADR-18 Parts whose DFM adaptations have been applied in this session.
    issued_edits:ledger::Issued,
    /// True when the active project was created from a blank/universal template (zero legacy Adora strings).
    pub is_blank_project: bool,
}

impl Default for EngineSession {
    fn default() -> Self {
        let (adora_dir, so102_dir) = default_refs_dirs();
        Self {
            active_stage: Stage::Brief,
            viewport_mode: ViewportMode::Model,
            selected_plan_id: "plan_b".to_string(),
            zoom_level: ZoomLevel::L0System,
            zoom_target_id: "adora_nano_robot".to_string(),
            zoom_fullscreen: false,
            zoom_selected_variant: None,
            brief: DesignBrief::default(),
            zones: default_spatial_zones(),
            proposal: default_proposal_snapshot(),
            model: DfmTcoModel::default(),
            adora_dir,
            so102_dir,
            last_delivery: None,
            projects: ProjectManager::default(),
            viewport: ViewportControlState::default(),
            print_bay: VirtualPrinterSession::default(),
            assembly: None,
            assembly_out_dir: None,
            issued_edits:ledger::Issued::new(),
            is_blank_project: false,
        }
    }
}

impl EngineSession {
    fn require_reference(&self)->Result<(),String>{
        if self.assembly.is_some() || self.is_blank_project || self.projects.has_workspace(){
            return Err("Adora reference only. Use assembly or member tools with the active design.".into());
        }
        Ok(())
    }

    pub fn snapshot_state(&self) -> StudioState {
        if self.is_blank_project || self.assembly.is_some() || self.projects.has_workspace() {
            let mut st = solid_project::blank_studio_state(&self.brief.project_name);
            st.active_stage = self.active_stage;
            st.viewport_mode = self.viewport_mode;
            st.batch_volume = self.model.batch_volume;
            st.brief = self.brief.clone();
            st.zones = self.zones.clone();
            st.active_proposal = self.proposal.clone();
            st.last_delivery = self.last_delivery.clone();
            if let Some(ref asm) = self.assembly {
                if !self.is_blank_project {
                    st.brief=DesignBrief::blank(&asm.assembly_name);
                    st.zones.clear();
                    st.active_proposal=Self::empty_proposal_snapshot();
                }
                st.last_delivery=None;
                st.bom.unit_tco_cny = asm.rollup.total_unit_cost_cny;
                st.bom.batch_volume = asm.batch_qty;
                st.batch_volume = asm.batch_qty;
            }
            return st;
        }
        let baseline_physics = solve_variant_physics(
            "orig_10_31",
            self.model.constraints.min_payload_g,
            &self.model.constraints,
        );
        let candidates = self.model.explore_pareto(
            self.model.constraints.min_payload_g,
            self.model.constraints.max_deflection_mm,
        );
        let zoom = self.model.zoom_scope(
            self.zoom_level,
            &self.zoom_target_id,
            self.zoom_fullscreen,
            self.zoom_selected_variant.as_deref(),
        );
        let dfm = self.model.dfm_inspect(&self.selected_plan_id);
        let bom = self.model.compute_bom_ledger();
        let gates = self.model.reference_checks();

        StudioState {
            active_stage: self.active_stage,
            viewport_mode: self.viewport_mode,
            batch_volume: self.model.batch_volume,
            selected_plan_id: self.selected_plan_id.clone(),
            brief: self.brief.clone(),
            zones: self.zones.clone(),
            zoom,
            baseline_physics,
            candidates,
            active_proposal: self.proposal.clone(),
            dfm,
            bom,
            gates,
            last_delivery: self.last_delivery.clone(),
        }
    }

    /// Restore in-memory engine session faithfully from a loaded `.solidproj/` manifest.
    pub fn sync_session_from_manifest(&mut self, manifest: &ProjectManifest) {
        let st = &manifest.studio_state;
        self.viewport = manifest.ui_compat.get("reference_viewport")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        self.active_stage = manifest.active_stage;
        self.viewport_mode = st.viewport_mode;
        self.selected_plan_id = st.selected_plan_id.clone();
        self.zoom_level = manifest.zoom_level;
        self.zoom_target_id = manifest.zoom_target_id.clone();
        self.zoom_fullscreen = manifest.fullscreen;
        self.zoom_selected_variant = if st.zoom.selected_variant_id.is_empty() {
            None
        } else {
            Some(st.zoom.selected_variant_id.clone())
        };
        self.brief = st.brief.clone();
        self.zones = st.zones.clone();
        self.proposal = st.active_proposal.clone();
        self.last_delivery = st.last_delivery.clone();

        let mut model = DfmTcoModel {
            constraints: st.brief.constraints.clone(),
            ..Default::default()
        };
        if manifest.ui_compat.contains_key("workspace_revision") {
            // The original template model only accepts 20–10k. This is a
            // loaded workspace, whose independently validated range is wider.
            model.batch_volume = st.batch_volume;
        }else{
            let _ = model.set_batch_volume(st.batch_volume);
        }

        // Restore per-line process overrides & M02 decision from BOM
        for grp in &st.bom.groups {
            for item in &grp.items {
                model.process_overrides.insert(item.id.clone(), item.process);
                if item.id == "m02_bottom_shell" {
                    model.m02_decision = if item.process == ManufacturingProcess::SteelMold718H {
                        "steel_718h".to_string()
                    } else {
                        "alu_steel_insert".to_string()
                    };
                }
            }
        }

        // An absent report does not certify any decision.
        let approved = |id: &str| {
            !st.dfm.action_required.iter().any(|f| f.id == id)
                && st.dfm.passed.iter().any(|f| f.id == id && f.resolved && !f.action_required
                    && f.selected_option.as_deref().is_some_and(|s| !s.is_empty()))
        };
        model.m02_confirmed = approved("m02_sliders");
        model.m04_draft_fixed = approved("m04_draft");

        // A reference budget can be selected before G7 signoff. Older
        // manifests only recorded the runner name in the signed G7 text.
        if let Some(id) = manifest.ui_compat.get("m02_runner_budget").and_then(|v| v.as_str()) {
            let _ = model.apply_moldflow_gate_decision(id);
        } else if let Some(g7) = st.gates.iter().find(|g| g.id == "G7") {
            for gid in ["G1", "G2", "G3", "G0"] {
                if g7.detail.contains(&format!("模流浇口 {}", gid)) {
                    let prev_confirmed = model.m02_confirmed;
                    let _ = model.apply_moldflow_gate_decision(gid);
                    model.m02_confirmed = prev_confirmed;
                    break;
                }
            }
        }

        self.model = model;
    }

    fn sync_active_project_dirty(&mut self, summary_note: &str, affects_delivery: bool) {
        if self.projects.is_open() {
            let state = self.snapshot_state();
            self.projects
                .mark_state_mutated(summary_note, affects_delivery, state);
        }
    }

    fn is_blank_template(template: &str) -> bool {
        matches!(
            template.trim().to_ascii_lowercase().as_str(),
            "empty" | "blank" | "universal" | "v3"
        )
    }

    fn empty_proposal_snapshot() -> ProposalSnapshot {
        ProposalSnapshot {
            proposal_id: String::new(),
            version: 0,
            title: String::new(),
            status: ProposalStatus::Pending,
            ghost_enabled: false,
            temp_tab_active: false,
            camera_follow_anchor: String::new(),
            deltas: Vec::new(),
        }
    }

    /// Reset all in-memory session state cleanly (prevents cross-project leakage across close/new).
    fn reset_session_state(&mut self, blank: bool, project_name: &str) {
        self.active_stage = Stage::Brief;
        self.viewport = ViewportControlState::default();
        self.viewport_mode = ViewportMode::Model;
        self.selected_plan_id = if blank { String::new() } else { "plan_b".to_string() };
        self.zoom_level = ZoomLevel::L0System;
        self.zoom_fullscreen = false;
        self.zoom_selected_variant = None;
        self.model = DfmTcoModel::default();
        self.last_delivery = None;
        self.assembly = None;
        self.assembly_out_dir = None;
        self.issued_edits.clear();
        self.is_blank_project = blank;
        if blank {
            self.brief = DesignBrief::blank(project_name);
            self.zoom_target_id = project_name.to_string();
            self.zones = Vec::new();
            self.proposal = Self::empty_proposal_snapshot();
        } else {
            self.brief = DesignBrief::default();
            self.zoom_target_id = "adora_nano_robot".to_string();
            self.zones = default_spatial_zones();
            self.proposal = default_proposal_snapshot();
        }
    }

    // =========================================================================
    // ADR-11 Project Lifecycle & Sandboxed File-Ops
    // =========================================================================

    pub fn project_new(
        &mut self,
        name: &str,
        root_dir: &Path,
        template: &str,
        force_discard_dirty: bool,
    ) -> solid_project::Result<ProjectManifest> {
        // P1-09 & P1-17: Blank/universal templates ALWAYS start from clean domain-neutral state
        // (zero legacy product strings); never mutate `self` unless `self.projects.project_new` succeeds!
        let blank = Self::is_blank_template(template);
        let switching = self.projects.is_open();
        let initial = if blank {
            solid_project::blank_studio_state(name)
        } else if switching {
            Self::default().snapshot_state()
        } else {
            self.snapshot_state()
        };
        let manifest = self
            .projects
            .project_new(name, root_dir, template, initial, force_discard_dirty)?;
        if blank || switching {
            self.reset_session_state(blank, name);
        } else {
            self.is_blank_project = false;
            self.assembly = None;
            self.assembly_out_dir = None;
            self.issued_edits.clear();
        }
        Ok(manifest)
    }

    pub fn project_load(
        &mut self,
        project_path: &Path,
        force_discard_dirty: bool,
    ) -> solid_project::Result<(ProjectManifest, ProjectIntegritySummary)> {
        let (manifest, integrity) = self
            .projects
            .project_load(project_path, force_discard_dirty)?;
        self.sync_session_from_manifest(&manifest);
        self.is_blank_project = Self::is_blank_template(&manifest.template);
        // P1-09: Always mirror loaded project's assembly (clearing any stale previous assembly!).
        self.assembly = self.projects.active_assembly.clone();
        self.assembly_out_dir = self
            .projects
            .active_root
            .as_ref()
            .map(|r| r.join("01_brief/assembly_cache"));
        self.issued_edits.clear();
        Ok((manifest, integrity))
    }

    pub fn project_save(
        &mut self,
        snapshot_label: Option<&str>,
    ) -> solid_project::Result<ProjectManifest> {
        if self.projects.is_open() && !self.projects.has_workspace() {
            let st = self.snapshot_state();
            self.projects.sync_studio_state(st);
            self.projects.active_assembly = self.assembly.clone();
        }
        self.projects.project_save(snapshot_label)
    }

    pub fn project_save_as(
        &mut self,
        dest_path: &Path,
        new_name: &str,
    ) -> solid_project::Result<ProjectManifest> {
        if self.projects.is_open() && !self.projects.has_workspace() {
            let st = self.snapshot_state();
            self.projects.sync_studio_state(st);
            self.projects.active_assembly = self.assembly.clone();
        }
        let saved = self.projects.project_save_as(dest_path, new_name)?;
        self.last_delivery = None;
        self.issued_edits.clear();
        self.assembly = self.projects.active_assembly.clone();
        self.assembly_out_dir = self.projects.active_root.as_ref().map(|r| r.join("01_brief/assembly_cache"));
        Ok(saved)
    }

    pub fn project_close(
        &mut self,
        save_before_close: bool,
        force_discard: bool,
    ) -> solid_project::Result<ProjectCloseReport> {
        if save_before_close && self.projects.is_open() && !self.projects.has_workspace() {
            let st = self.snapshot_state();
            self.projects.sync_studio_state(st);
            self.projects.active_assembly = self.assembly.clone();
        }
        let report = self.projects.project_close(save_before_close, force_discard)?;
        // P1-09: Clear all session state when project closes so nothing leaks into next project!
        self.reset_session_state(false, "");
        Ok(report)
    }

    pub fn project_status(&self) -> ProjectStatusReport {
        self.projects.project_status()
    }

    pub fn fs_list(
        &self,
        stage_filter: &str,
        rel_dir: Option<&str>,
    ) -> solid_project::Result<Vec<FsListEntry>> {
        self.projects.fs_list(stage_filter, rel_dir)
    }

    pub fn fs_read(
        &self,
        rel_path: &str,
        max_bytes: Option<usize>,
    ) -> solid_project::Result<FsReadResult> {
        self.projects.fs_read(rel_path, max_bytes)
    }

    pub fn fs_write(
        &mut self,
        rel_path: &str,
        content: &str,
        stage_opt: Option<&str>,
    ) -> solid_project::Result<ManifestEntry> {
        self.projects.fs_write(rel_path, content, stage_opt)
    }

    pub fn fs_import_asset(
        &mut self,
        source_abs_path: &Path,
        stage: &str,
        copy_mode: &str,
        custom_rel_subpath: Option<&str>,
        display_title: Option<&str>,
        display_sub: Option<&str>,
    ) -> solid_project::Result<ManifestEntry> {
        self.projects.fs_import_asset(
            source_abs_path,
            stage,
            copy_mode,
            custom_rel_subpath,
            display_title,
            display_sub,
        )
    }

    pub fn fs_move_or_copy(
        &mut self,
        src_rel_path: &str,
        dst_rel_path: &str,
        mode: &str,
    ) -> solid_project::Result<ManifestEntry> {
        self.projects
            .fs_move_or_copy(src_rel_path, dst_rel_path, mode)
    }

    pub fn fs_delete(
        &mut self,
        rel_path: &str,
        restore_from_trash: bool,
    ) -> solid_project::Result<FsDeleteResult> {
        self.projects.fs_delete(rel_path, restore_from_trash)
    }

    // =========================================================================
    // ADR-01..ADR-10 Engineering Operations
    // =========================================================================

    /// ADR-09 Semantic Zoom navigation across `L0 -> L1 -> L2 -> L3` + per-level fullscreen focus.
    /// P1-17: Strictly validates `target_id` against the loaded assembly when an external assembly is active.
    pub fn zoom_navigate(
        &mut self,
        level: ZoomLevel,
        target_id: Option<&str>,
        fullscreen: bool,
        variant_id: Option<&str>,
    ) -> Result<ZoomScopeState, String> {
        let requested_target = target_id.map(str::trim).unwrap_or("");

        if let Some(ref asm) = self.assembly {
            // Grounded assembly zoom (zero hardcoded Adora Nano fallback!)
            let part_unit_cost = |p: &PartNode| -> f64 {
                p.options
                    .iter()
                    .find(|o| o.process == p.assigned_process)
                    .or_else(|| p.options.first())
                    .map(|o| o.unit_cost_cny)
                    .unwrap_or(0.0)
            };
            let (resolved_id, resolved_label, part_cost) = match level {
                ZoomLevel::L0System => (
                    asm.assembly_name.clone(),
                    asm.assembly_name.clone(),
                    asm.rollup.total_unit_cost_cny,
                ),
                ZoomLevel::L1Module | ZoomLevel::L2SubAssembly => {
                    if requested_target.is_empty() {
                        if let Some(u) = asm.units.first() {
                            (u.unit_id.clone(), u.display_name.clone(), u.unit_cost_cny)
                        } else {
                            (
                                asm.assembly_name.clone(),
                                asm.assembly_name.clone(),
                                asm.rollup.total_unit_cost_cny,
                            )
                        }
                    } else if let Some(u) = asm.units.iter().find(|u| u.unit_id == requested_target)
                    {
                        (u.unit_id.clone(), u.display_name.clone(), u.unit_cost_cny)
                    } else if let Some(p) = asm.parts.iter().find(|p| p.part_id == requested_target)
                    {
                        (
                            p.part_id.clone(),
                            p.display_name.clone(),
                            part_unit_cost(p),
                        )
                    } else {
                        return Err(format!(
                            "E_PART_NOT_FOUND: Target '{}' not found in active assembly '{}'",
                            requested_target, asm.assembly_name
                        ));
                    }
                }
                ZoomLevel::L3Part => {
                    if requested_target.is_empty() {
                        let p = asm
                            .parts
                            .first()
                            .ok_or_else(|| "E_PART_NOT_FOUND: Active assembly has no parts".to_string())?;
                        (
                            p.part_id.clone(),
                            p.display_name.clone(),
                            part_unit_cost(p),
                        )
                    } else if let Some(p) = asm.parts.iter().find(|p| p.part_id == requested_target)
                    {
                        (
                            p.part_id.clone(),
                            p.display_name.clone(),
                            part_unit_cost(p),
                        )
                    } else {
                        return Err(format!(
                            "E_PART_NOT_FOUND: Part '{}' not found in active assembly '{}'",
                            requested_target, asm.assembly_name
                        ));
                    }
                }
            };

            let scope = ZoomScopeState {
                current_level: level,
                target_id: resolved_id.clone(),
                target_label: resolved_label.clone(),
                fullscreen,
                ghost_opacity: if level == ZoomLevel::L0System { 1.0 } else { 0.15 },
                breadcrumbs: vec![
                    ZoomBreadcrumb {
                        level: ZoomLevel::L0System,
                        target_id: asm.assembly_name.clone(),
                        label: asm.assembly_name.clone(),
                    },
                    ZoomBreadcrumb {
                        level,
                        target_id: resolved_id.clone(),
                        label: resolved_label.clone(),
                    },
                ],
                frozen_interfaces: Vec::new(),
                local_variants: Vec::new(),
                selected_variant_id: variant_id.unwrap_or("").to_string(),
                bubble_up_chain: BubbleUpLedger {
                    l3_part_name: resolved_label.clone(),
                    l3_part_cost_cny: part_cost,
                    l2_subassembly_name: resolved_label.clone(),
                    l2_per_side_cost_cny: part_cost,
                    l2_dual_arm_cost_cny: part_cost,
                    l1_module_name: asm.assembly_name.clone(),
                    l1_module_cost_cny: asm.rollup.total_unit_cost_cny,
                    l0_whole_robot_tco_cny: asm.rollup.total_unit_cost_cny,
                    delta_vs_baseline_plan_b_cny: 0.0,
                    symmetric_dual_arm: false,
                    reconciled: true,
                },
            };

            self.zoom_level = level;
            self.zoom_target_id = resolved_id;
            self.zoom_fullscreen = fullscreen;
            self.zoom_selected_variant = variant_id.map(|s| s.to_string());
            self.active_stage = Stage::Explore;
            self.sync_active_project_dirty(
                &format!("切换语义缩放视图 {} ({})", level.code(), self.zoom_target_id),
                false,
            );
            return Ok(scope);
        }

        self.zoom_level = level;
        self.zoom_target_id = requested_target.to_string();
        self.zoom_fullscreen = fullscreen;
        self.zoom_selected_variant = variant_id.map(|s| s.to_string());
        self.active_stage = Stage::Explore;
        let scope = self.model.zoom_scope(
            self.zoom_level,
            &self.zoom_target_id,
            self.zoom_fullscreen,
            self.zoom_selected_variant.as_deref(),
        );
        self.zoom_target_id = scope.target_id.clone();
        self.sync_active_project_dirty(
            &format!("切换语义缩放视图 {} ({})", level.code(), self.zoom_target_id),
            false,
        );
        Ok(scope)
    }

    pub fn run_brief_ingest(
        &mut self,
        adora_dir: Option<&str>,
        so102_dir: Option<&str>,
        intent_text: Option<&str>,
    ) -> Result<DesignBrief, String> {
        self.require_reference()?;
        let adora=adora_dir.map(PathBuf::from).unwrap_or_else(||self.adora_dir.clone());
        let reference=so102_dir.map(PathBuf::from).unwrap_or_else(||self.so102_dir.clone());
        if adora_dir.is_some() || so102_dir.is_some() || (adora.exists() && reference.exists()) {
            // Stage both inputs. A bad second path must not install half a
            // template or mix the previous ingest report with a new brief.
            let report = ingest_workspace(&adora, &reference).map_err(|e| e.to_string())?;
            self.adora_dir=adora;
            self.so102_dir=reference;
            self.brief.constraints.arm_length_locked_mm = report.urdf.arm_reach_mm;
            self.brief.constraints.base_spacing_locked_mm = report.urdf.dual_arm_spacing_mm;
            self.model.constraints = self.brief.constraints.clone();
            self.brief.ingest_report = Some(report);
        }
        if let Some(t)=intent_text.map(str::trim).filter(|t|!t.is_empty()){
            self.brief.intent_text=t.to_owned();
        }
        self.active_stage = Stage::Brief;
        self.sync_active_project_dirty("更新 Brief 工程输入与约束基线", true);
        Ok(self.brief.clone())
    }

    pub fn update_zone(
        &mut self,
        zone_kind: ZoneKind,
        part_ids: Vec<String>,
        anchor: String,
        rule_text: String,
    ) -> Result<Vec<SpatialZone>, String> {
        let locked = matches!(zone_kind, ZoneKind::Preserve | ZoneKind::Avoid);
        let anchor_note = anchor.clone();

        // P1-17: When an assembly is loaded, strictly validate every part_id and compute real bbox center!
        let mut computed_world_pos: Option<[f64; 3]> = None;
        if let Some(ref asm) = self.assembly {
            let mut sum = [0.0_f64; 3];
            let mut matched = 0usize;
            for pid in &part_ids {
                let Some(part) = asm.parts.iter().find(|p| p.part_id == *pid) else {
                    return Err(format!(
                        "E_PART_NOT_FOUND: Part '{}' not found in active assembly '{}'",
                        pid, asm.assembly_name
                    ));
                };
                for k in 0..3 {
                    sum[k] += 0.5
                        * (part.metrics.bbox_min_mm[k] as f64 + part.metrics.bbox_max_mm[k] as f64);
                }
                matched += 1;
            }
            if matched > 0 {
                computed_world_pos = Some([
                    (sum[0] / matched as f64 * 100.0).round() / 100.0,
                    (sum[1] / matched as f64 * 100.0).round() / 100.0,
                    (sum[2] / matched as f64 * 100.0).round() / 100.0,
                ]);
            } else {
                computed_world_pos = Some([
                    ((asm.bbox_min_mm[0] as f64 + asm.bbox_max_mm[0] as f64) * 50.0).round() / 100.0,
                    ((asm.bbox_min_mm[1] as f64 + asm.bbox_max_mm[1] as f64) * 50.0).round() / 100.0,
                    ((asm.bbox_min_mm[2] as f64 + asm.bbox_max_mm[2] as f64) * 50.0).round() / 100.0,
                ]);
            }
        }

        if let Some(existing) = self.zones.iter_mut().find(|z| z.anchor == anchor) {
            existing.kind = zone_kind;
            if !part_ids.is_empty() {
                existing.part_ids = part_ids;
            }
            if !rule_text.is_empty() {
                existing.rule_text = rule_text;
            }
            if let Some(pos) = computed_world_pos {
                existing.world_pos_mm = pos;
            }
            existing.locked = locked;
        } else {
            self.zones.push(SpatialZone {
                id: format!("zone_custom_{}", self.zones.len() + 1),
                kind: zone_kind,
                label: anchor.clone(),
                anchor,
                part_ids,
                locked,
                rule_text,
                world_pos_mm: computed_world_pos.unwrap_or([111.1, 230.0, 266.15]),
            });
        }
        self.viewport_mode = ViewportMode::Zones;
        self.sync_active_project_dirty(&format!("更新空间约束区 {}", anchor_note), true);
        Ok(self.zones.clone())
    }

    pub fn review_proposal(
        &mut self,
        proposal_id: &str,
        action: &str,
    ) -> Result<ProposalSnapshot, String> {
        self.require_reference()?;
        let req_id = proposal_id.trim();
        // P1-17: Never fabricate or silently accept an unknown/absent proposal ID!
        if self.proposal.proposal_id.is_empty() {
            return Err(format!(
                "E_PROPOSAL_NOT_FOUND: No active proposal exists in the current session (requested '{}')",
                req_id
            ));
        }
        if !req_id.is_empty() && req_id != self.proposal.proposal_id {
            return Err(format!(
                "E_PROPOSAL_NOT_FOUND: Proposal '{}' does not match active proposal '{}'",
                req_id, self.proposal.proposal_id
            ));
        }
        match action.trim().to_ascii_lowercase().as_str() {
            "preview_ghost" | "ghost" => {
                self.proposal.status = ProposalStatus::GhostPreview;
                self.proposal.ghost_enabled = true;
                self.proposal.temp_tab_active = true;
            }
            "accept" => {
                // P1-17: Make `accept` idempotent so repeated accepts do not keep incrementing version!
                if self.proposal.status != ProposalStatus::Accepted {
                    self.proposal.status = ProposalStatus::Accepted;
                    self.proposal.version += 1;
                    self.proposal.temp_tab_active = false;
                    self.selected_plan_id = "plan_b".to_string();
                    self.active_stage = Stage::Tune;
                    self.sync_active_project_dirty(
                        &format!("采纳结构增强提案 {}", self.proposal.proposal_id),
                        true,
                    );
                }
            }
            "decline" | "reject" => {
                self.proposal.status = ProposalStatus::Declined;
                self.proposal.ghost_enabled = false;
                self.proposal.temp_tab_active = false;
            }
            other => {
                return Err(format!(
                    "Unsupported proposal_review action '{}'; expected preview_ghost | accept | decline",
                    other
                ));
            }
        }
        Ok(self.proposal.clone())
    }

    pub fn dfm_apply_decision(
        &mut self,
        finding_id: &str,
        option_id: &str,
    ) -> Result<solid_domain::DfmInspectionReport, String> {
        self.require_reference()?;
        let rep = self
            .model
            .dfm_apply_decision(finding_id, option_id)
            .map_err(|e| e.to_string())?;
        self.active_stage = Stage::Tune;
        self.sync_active_project_dirty(
            &format!("DFM 拍板 {} -> {}", finding_id, option_id),
            true,
        );
        Ok(rep)
    }

    /// ADR-10 Part A: Inspect real STEP B-Rep via native OCCT CLI.
    pub fn run_occt_inspect(&self, step_path: &str) -> Result<OcctInspectReport, String> {
        solid_occt::inspect_step_brep(Path::new(step_path)).map_err(|e| e.to_string())
    }

    /// ADR-10 Part A: Apply real Open CASCADE B-Rep DFM edits.
    pub fn run_occt_dfm_edit(
        &mut self,
        req: &OcctDfmEditRequest,
    ) -> Result<OcctDfmEditResult, String> {
        let res = solid_occt::apply_dfm_edit(req).map_err(|e| e.to_string())?;
        self.active_stage = Stage::Tune;
        self.sync_active_project_dirty(
            &format!("OCCT B-Rep 修改 {}", req.output_step),
            true,
        );
        Ok(res)
    }

    fn check_reference_edit(&self, apply: bool) -> Result<(), String> {
        if apply && (self.is_blank_project || self.projects.has_workspace() || self.assembly.is_some()) {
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
            manifest.ui_compat.insert("m02_runner_budget".into(), serde_json::json!(id));
            manifest.ui_compat.insert("reference_viewport".into(), serde_json::json!(&self.viewport));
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
        if apply_decision && custom_gates.is_some(){
            return Err("Custom reference gates do not have an approved M02 budget".into())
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
            model.apply_moldflow_gate_decision(&res.candidate_id).map_err(|e| e.to_string())?;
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

    /// ADR-12 Tool 25: Synchronize interactive 3D viewport camera, projection, section plane,
    /// scalar field mode, playback ratio, and active gate candidate (persisting to active `.solidproj`).
    #[allow(clippy::too_many_arguments)]
    pub fn viewport_control(
        &mut self,
        camera_preset: Option<&str>,
        projection: Option<&str>,
        section_axis: Option<&str>,
        section_ratio: Option<f64>,
        field_mode: Option<&str>,
        playback_ratio: Option<f64>,
        candidate_id: Option<&str>,
    ) -> Result<ViewportControlState, String> {
        let mut next = self.viewport.clone();
        if let Some(cp) = camera_preset {
            let norm = cp.trim().to_ascii_lowercase();
            match norm.as_str() {
                "iso" | "front" | "side" | "top" | "back_wall" | "section_front" => {
                    next.camera_preset = norm;
                }
                _ => {
                    return Err(format!(
                        "Invalid camera_preset '{}'; expected iso|front|side|top|back_wall|section_front",
                        cp
                    ))
                }
            }
        }
        if let Some(pr) = projection {
            let norm = pr.trim().to_ascii_lowercase();
            match norm.as_str() {
                "perspective" | "ortho" => next.projection = norm,
                _ => {
                    return Err(format!(
                        "Invalid projection '{}'; expected perspective|ortho",
                        pr
                    ))
                }
            }
        }
        if let Some(ax) = section_axis {
            let norm = ax.trim().to_ascii_lowercase();
            match norm.as_str() {
                "none" | "x" | "y" | "z" => next.section_axis = norm,
                _ => {
                    return Err(format!(
                        "Invalid section_axis '{}'; expected none|x|y|z",
                        ax
                    ))
                }
            }
        }
        if let Some(sr) = section_ratio {
            if !(0.0..=1.0).contains(&sr) { return Err("section_ratio must be between 0 and 1".into()); }
            next.section_ratio = sr;
        }
        if let Some(fm) = field_mode {
            let norm = fm.trim().to_ascii_lowercase();
            match norm.as_str() {
                "solid" | "section_fill" | "wavefront" | "temp" | "pressure" | "weld" => {
                    next.field_mode = norm;
                }
                _ => {
                    return Err(format!(
                        "Invalid field_mode '{}'; expected solid|section_fill|wavefront|temp|pressure|weld",
                        fm
                    ))
                }
            }
        }
        if let Some(pb) = playback_ratio {
            if !(0.0..=1.0).contains(&pb) { return Err("playback_ratio must be between 0 and 1".into()); }
            next.playback_ratio = pb;
        }
        if let Some(cid) = candidate_id {
            let up = cid.trim().to_ascii_uppercase();
            match up.as_str() {
                "G0" | "G1" | "G2" | "G3" => next.candidate_id = up,
                _ => {
                    return Err(format!(
                        "Invalid candidate_id '{}'; expected G0|G1|G2|G3",
                        cid
                    ))
                }
            }
        }

        if self.projects.is_open() {
            let vp_json = serde_json::to_string_pretty(&next).map_err(|e| e.to_string())?;
            self.projects.fs_write("03_tune/viewport_state.json", &vp_json, Some("tune"))
                .map_err(|e| e.to_string())?;
            if let Some(manifest) = &mut self.projects.manifest {
                manifest.ui_compat.insert("reference_viewport".into(), serde_json::json!(&next));
            }
        }
        self.viewport = next;
        Ok(self.viewport.clone())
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
        let previous = self.projects.manifest.as_ref().and_then(|m| m.ui_compat.get(&key))
            .map(|value| serde_json::from_value(value.clone())).transpose()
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
        model.apply_moldflow_gate_decision(&res.candidate_id).map_err(|e| e.to_string())?;
        if self.projects.is_open() {
            let root = self.projects.active_root().map_err(|e| e.to_string())?.to_path_buf();
            let rel_sub = format!(
                "moldflow_3d_fields/m02_{}_field.mfield",
                res.candidate_id.to_ascii_lowercase()
            );
            let entry = self.projects.fs_import_asset(
                &tmp_mfield,
                "tune",
                "copy",
                Some(&rel_sub),
                Some(&format!("M02 {} 交互拖浇口 3D 顶点场 (.mfield)", res.candidate_id)),
                Some(&format!(
                    "浇口 #{} -> ({:.1}, {:.1}, {:.1}) mm · 锁模 {:.1}T",
                    res.gate_index,
                    res.snapped_pos_mm[0],
                    res.snapped_pos_mm[1],
                    res.snapped_pos_mm[2],
                    res.after_clamping_ton
                )),
            ).map_err(|e| e.to_string())?;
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

    // =========================================================================
    // ADR-14 Direct 3D Print Bay (Tools 28..31)
    // =========================================================================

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
        slice_review_plate(&out_dir,printer_id,material,layer_height_mm,part_ids,self.assembly.as_ref())
    }

    pub fn printer_send_and_start(
        &mut self,
        printer_id: &str,
        plate_job_path: &str,
        ams_tray_index: usize,
        confirmed: bool,
        approval: Option<(&str,&str)>,
    ) -> PrintResult<PrinterJobStatus> {
        self.print_bay.send_and_start(printer_id,plate_job_path,ams_tray_index,confirmed,approval)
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

    // =========================================================================
    // ADR-15 Universal Zero-Hardcoding Assembly Engine & Real Fab Beads (Tools 32..39)
    // =========================================================================

    fn sync_assembly_to_project(&mut self, note: &str) -> Result<(), String> {
        if let Some(ref asm) = self.assembly {
            if self.projects.is_open() {
                self.projects.set_assembly_graph(Some(asm.clone()), note);
            }
            if let Some(ref dir) = self.assembly_out_dir {
                let bytes = serde_json::to_vec_pretty(asm).map_err(|e|e.to_string())?;
                solid_domain::storage::atomic_write(&dir.join("assembly_graph.json"), &bytes)
                    .map_err(|e|format!("Cannot save assembly cache: {e}"))?;
            }
        }
        Ok(())
    }

    /// Tool 32: `cad_load_assembly` — zero-hardcoding `.urdf` / `.stl` / `.stp` universal loader.
    pub fn cad_load_assembly(
        &mut self,
        source_path: &Path,
        batch_qty: u32,
        out_dir_opt: Option<&Path>,
        assembly_name_override: Option<&str>,
    ) -> Result<LoadedAssemblyOutput, String> {
        self.cad_load_assembly_units(source_path,batch_qty,out_dir_opt,assembly_name_override,1.)
    }

    pub fn cad_load_assembly_units(&mut self, source_path:&Path, batch_qty:u32,
            out_dir_opt:Option<&Path>, assembly_name_override:Option<&str>,stl_unit_mm:f64) -> Result<LoadedAssemblyOutput,String> {
        let out_dir = out_dir_opt
            .map(|p| p.to_path_buf())
            .or_else(|| {
                self.projects
                    .active_root
                    .as_ref()
                    .map(|r| r.join("01_brief/assembly_cache"))
            })
            .unwrap_or_else(|| {
                solid_domain::resolve_solidworks_home().join("out/assembly_v2")
            });
        let loaded = solid_ingest::assembly::load_assembly_with_units(source_path,batch_qty,&out_dir,assembly_name_override,stl_unit_mm)
            .map_err(|e| e.to_string())?;
        self.issued_edits.clear();
        self.assembly = Some(loaded.assembly.clone());
        self.assembly_out_dir = Some(out_dir);
        self.active_stage = Stage::Brief;
        self.sync_assembly_to_project(&format!(
            "载入通用装配体 '{}' ({} 件, {} 制造单元, N={})",
            loaded.assembly.assembly_name,
            loaded.assembly.rollup.total_parts,
            loaded.assembly.rollup.unit_count,
            loaded.assembly.batch_qty
        ))?;
        Ok(loaded)
    }

    /// Tool 33: `assembly_peel_explode` — Click-to-Peel / Explode animated offset computation.
    pub fn assembly_peel_explode(
        &mut self,
        view_mode: Option<PeelViewMode>,
        peel_factor: Option<f32>,
        toggle_part_ids: Option<&[String]>,
    ) -> Result<PeelExplodeResult, String> {
        let asm = self
            .assembly
            .as_mut()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;
        if let Some(vm) = view_mode {
            asm.view_mode = vm;
        }
        if let Some(pf) = peel_factor {
            asm.peel_factor = pf.clamp(0.0, 1.0);
        }
        if let Some(ids) = toggle_part_ids {
            for pid in ids {
                if let Some(p) = asm.parts.iter_mut().find(|p| p.part_id == *pid) {
                    p.peeled = !p.peeled;
                }
            }
        }
        let peeled_ids: Vec<String> = asm
            .parts
            .iter()
            .filter(|p| p.peeled)
            .map(|p| p.part_id.clone())
            .collect();
        let offsets = asm.compute_peel_offsets_mm();
        let out = (asm.view_mode, asm.peel_factor, peeled_ids, offsets, asm.rollup.clone());
        self.sync_assembly_to_project("更新装配体动感展开/掀开状态")?;
        Ok(out)
    }

    /// Tool 34: `assembly_group_atomic` — Create/update/lock/unlock indivisible `ManufacturingUnit`.
    pub fn assembly_group_atomic(
        &mut self,
        unit_id_opt: Option<&str>,
        unit_name: &str,
        part_ids: &[String],
        locked_indivisible: bool,
        process_opt: Option<ProcessKind>,
    ) -> Result<(ManufacturingUnit, Vec<ManufacturingUnit>, AssemblyRollup, Vec<String>), String> {
        let asm = self
            .assembly
            .as_mut()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;
        if part_ids.is_empty() {
            return Err("part_ids must contain at least one part_id".to_string());
        }

        let target_unit_id = unit_id_opt
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                let slug: String = unit_name
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() {
                            c.to_ascii_lowercase()
                        } else {
                            '_'
                        }
                    })
                    .collect();
                let cleaned = slug.trim_matches('_').to_string();
                if cleaned.is_empty() {
                    format!("unit_atomic_{}", asm.units.len() + 1)
                } else {
                    format!("unit_atomic_{}", cleaned)
                }
            });

        if part_ids.iter().collect::<HashSet<_>>().len() != part_ids.len()
            || part_ids.iter().any(|id| !asm.parts.iter().any(|p| p.part_id == *id))
        {
            return Err("Every requested member must be a distinct loaded part".into());
        }
        if let Some(existing) = asm.units.iter().find(|u| u.unit_id == target_unit_id) {
            if (existing.locked_indivisible || locked_indivisible || process_opt.is_some())
                && !existing.part_ids.iter().all(|id| part_ids.contains(id))
            {
                return Err("Include all current members when changing the unit process or lock".into());
            }
        }
        // P1-11: Reject stealing any part from ANOTHER locked indivisible ManufacturingUnit!
        let locked_units: HashSet<String> = asm
            .units
            .iter()
            .filter(|u| u.locked_indivisible && u.unit_id != target_unit_id)
            .map(|u| u.unit_id.clone())
            .collect();
        for p in &asm.parts {
            if part_ids.iter().any(|id| id == &p.part_id) && locked_units.contains(&p.unit_id) {
                return Err(format!(
                    "E_UNIT_LOCKED: Part '{}' belongs to locked indivisible unit '{}'; unlock it before reassigning",
                    p.part_id, p.unit_id
                ));
            }
        }

        // Infer unit process from explicit arg or majority of selected parts.
        let inferred_proc = process_opt.unwrap_or_else(|| {
            asm.parts
                .iter()
                .find(|p| part_ids.contains(&p.part_id))
                .map(|p| p.assigned_process)
                .unwrap_or(ProcessKind::Mold)
        });

        let mut updated_parts = Vec::new();
        for p in &mut asm.parts {
            if part_ids.iter().any(|id| id == &p.part_id) {
                p.unit_id = target_unit_id.clone();
                if locked_indivisible || process_opt.is_some() {
                    if p.assigned_process != inferred_proc {
                        p.decision_state = DecisionState::Pending;
                    }
                    p.assigned_process = inferred_proc;
                }
                p.refresh_colors();
                updated_parts.push(p.part_id.clone());
            }
        }
        if updated_parts.is_empty() {
            return Err(format!("None of part_ids {:?} matched loaded assembly parts", part_ids));
        }

        if let Some(existing) = asm.units.iter_mut().find(|u| u.unit_id == target_unit_id) {
            if !unit_name.trim().is_empty() {
                existing.display_name = unit_name.trim().to_string();
            }
            existing.locked_indivisible = locked_indivisible;
            existing.process = inferred_proc;
        } else {
            asm.units.push(ManufacturingUnit {
                unit_id: target_unit_id.clone(),
                display_name: if unit_name.trim().is_empty() {
                    target_unit_id.clone()
                } else {
                    unit_name.trim().to_string()
                },
                locked_indivisible,
                process: inferred_proc,
                part_ids: updated_parts.clone(),
                committed_count: 0,
                total_count: 0,
                unit_cost_cny: 0.0,
                tooling_cost_cny: 0.0,
                deliverable_label: inferred_proc.deliverable_label().to_string(),
                deliverable_ready: false,
            });
        }

        asm.recompute_rollup();
        let unit = asm
            .units
            .iter()
            .find(|u| u.unit_id == target_unit_id)
            .cloned()
            .ok_or("Failed to locate updated atomic unit")?;
        let units = asm.units.clone();
        let rollup = asm.rollup.clone();
        self.sync_assembly_to_project(&format!(
            "编组制造单元 '{}' ({} 件, locked={})",
            unit.display_name,
            updated_parts.len(),
            unit.locked_indivisible
        ))?;
        Ok((unit, units, rollup, updated_parts))
    }

    /// Tool 35: `assembly_set_color_code` — Switch 5-color Process / 3-color Progress / Material overlay.
    pub fn assembly_set_color_code(
        &mut self,
        mode: ColorCodeMode,
    ) -> Result<ColorCodeResult, String> {
        let asm = self
            .assembly
            .as_mut()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;
        asm.color_mode = mode;
        asm.recompute_rollup();

        let mut part_colors = BTreeMap::new();
        for p in &asm.parts {
            part_colors.insert(p.part_id.clone(), p.active_rgba(mode));
        }

        let legend = match mode {
            ColorCodeMode::Process => {
                let procs = [
                    ProcessKind::Mold,
                    ProcessKind::Cnc,
                    ProcessKind::SlsMjf,
                    ProcessKind::Fdm,
                    ProcessKind::Sla,
                    ProcessKind::StandardHardware,
                ];
                procs
                    .iter()
                    .map(|&pk| {
                        let count = asm
                            .parts
                            .iter()
                            .filter(|p| p.assigned_process == pk)
                            .count();
                        serde_json::json!({
                            "key": pk.as_str(),
                            "label": pk.display_zh(),
                            "rgba": pk.rgba(),
                            "count": count,
                        })
                    })
                    .collect()
            }
            ColorCodeMode::Progress => {
                let states = [
                    (DecisionState::Pending, "pending", "待定"),
                    (DecisionState::Exploring, "exploring", "权衡中"),
                    (DecisionState::Committed, "committed", "已定型"),
                ];
                states
                    .iter()
                    .map(|&(ds, key, lbl)| {
                        let count = asm.parts.iter().filter(|p| p.decision_state == ds).count();
                        serde_json::json!({
                            "key": key,
                            "label": lbl,
                            "rgba": ds.rgba(),
                            "count": count,
                        })
                    })
                    .collect()
            }
            ColorCodeMode::Material => vec![serde_json::json!({
                "key": "material",
                "label": "原始 CAD 材质着色",
                "rgba": [0.76, 0.79, 0.84, 1.0],
                "count": asm.parts.len(),
            })],
        };

        let rollup = asm.rollup.clone();
        self.sync_assembly_to_project(&format!("切换整机着色模式 -> {:?}", mode))?;
        Ok((mode, part_colors, legend, rollup))
    }

    /// Tool 36: `node_explore_options` — Real-geometry multi-process exploration for ANY part (even tiny washers).
    pub fn node_explore_options(
        &mut self,
        part_id: &str,
        batch_qty_opt: Option<u32>,
    ) -> Result<(PartNode, ManufacturingUnit, Vec<String>, u32), String> {
        let asm = self
            .assembly
            .as_mut()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;
        let batch = batch_qty_opt.unwrap_or(asm.batch_qty).clamp(1, 1_000_000);
        asm.batch_qty = batch;

        let part = asm
            .parts
            .iter_mut()
            .find(|p| p.part_id == part_id)
            .ok_or_else(|| format!("Part '{}' not found in loaded assembly", part_id))?;

        let (rec, opts) = quote_part_options(&part.metrics, batch);
        part.recommended_process = rec;
        part.options = opts;
        if part.decision_state == DecisionState::Pending {
            part.decision_state = DecisionState::Exploring;
        }
        part.refresh_colors();

        let mut dfm_flags = Vec::new();
        if part.metrics.is_tiny_hardware {
            dfm_flags.push(format!(
                "标准外购五金/垫片识别：体积 {:.2} cm³，建议直接标准件采购免定制",
                part.metrics.volume_cm3
            ));
        }
        if part.metrics.overhang_ratio > 0.15 {
            dfm_flags.push(format!(
                "悬垂面占比 {:.1}%：FDM 切片将自动启用 Makepad Fab 支撑或建议旋转摆放",
                part.metrics.overhang_ratio * 100.0
            ));
        }
        if part.metrics.is_thin_shell {
            dfm_flags.push("大面积薄壳特征：注塑开模需校核拔模角 ≥1.5° 与浇口平衡".to_string());
        }
        let max_dim = part.metrics.bbox_size_mm[0]
            .max(part.metrics.bbox_size_mm[1])
            .max(part.metrics.bbox_size_mm[2]);
        if max_dim > 256.0 {
            dfm_flags.push(format!(
                "最大尺寸 {:.1} mm 超出 256×256 mm 标准热床，优先注塑/CNC 或分件",
                max_dim
            ));
        }
        if dfm_flags.is_empty() {
            dfm_flags.push("几何特征良好：无严重悬垂或超尺寸风险，所有候选工艺可行".to_string());
        }

        let part_clone = part.clone();
        let unit_id = part_clone.unit_id.clone();
        asm.recompute_rollup();
        let unit = asm
            .units
            .iter()
            .find(|u| u.unit_id == unit_id)
            .cloned()
            .ok_or_else(|| format!("Unit '{}' not found", unit_id))?;

        self.sync_assembly_to_project(&format!("探索零件 '{}' 工艺方案 (N={})", part_id, batch))?;
        Ok((part_clone, unit, dfm_flags, batch))
    }

    /// Tool 37: `node_commit_decision` — Commit process decision on a part or entire atomic unit and rollup immediately.
    pub fn node_commit_decision(
        &mut self,
        part_id_opt: Option<&str>,
        unit_id_opt: Option<&str>,
        process: ProcessKind,
        _material: Option<&str>,
        state: DecisionState,
    ) -> Result<(Vec<String>, Vec<ManufacturingUnit>, AssemblyRollup), String> {
        let asm = self
            .assembly
            .as_mut()
            .ok_or("No active assembly loaded; call cad_load_assembly first")?;

        let mut updated = Vec::new();
        if let Some(uid) = unit_id_opt {
            if let Some(u) = asm.units.iter_mut().find(|u| u.unit_id == uid) {
                u.process = process;
                let pids = u.part_ids.clone();
                for p in &mut asm.parts {
                    if pids.contains(&p.part_id) || p.unit_id == uid {
                        p.assigned_process = process;
                        p.decision_state = state;
                        p.refresh_colors();
                        updated.push(p.part_id.clone());
                    }
                }
            } else {
                return Err(format!("Unit '{}' not found", uid));
            }
        } else if let Some(pid) = part_id_opt {
            let mut target_unit_locked = None;
            if let Some(p) = asm.parts.iter().find(|p| p.part_id == pid) {
                let old_unit_id = p.unit_id.clone();
                if let Some(u) = asm.units.iter().find(|u| u.unit_id == old_unit_id) {
                    if u.locked_indivisible {
                        target_unit_locked = Some(old_unit_id);
                    }
                }
            } else {
                return Err(format!("Part '{}' not found", pid));
            }

            if let Some(locked_uid) = target_unit_locked {
                // Locked atomic unit: apply process consistently to the indivisible unit!
                if let Some(u) = asm.units.iter_mut().find(|u| u.unit_id == locked_uid) {
                    u.process = process;
                }
                for p in &mut asm.parts {
                    if p.unit_id == locked_uid {
                        p.assigned_process = process;
                        p.decision_state = state;
                        p.refresh_colors();
                        updated.push(p.part_id.clone());
                    }
                }
            } else {
                // Unlocked part: move into matching default process unit cleanly.
                let new_uid = default_unit_id(process);
                if !asm.units.iter().any(|u| u.unit_id == new_uid) {
                    asm.units.push(ManufacturingUnit {
                        unit_id: new_uid.clone(),
                        display_name: default_unit_name(process).to_string(),
                        locked_indivisible: false,
                        process,
                        part_ids: Vec::new(),
                        committed_count: 0,
                        total_count: 0,
                        unit_cost_cny: 0.0,
                        tooling_cost_cny: 0.0,
                        deliverable_label: process.deliverable_label().to_string(),
                        deliverable_ready: false,
                    });
                }
                if let Some(p) = asm.parts.iter_mut().find(|p| p.part_id == pid) {
                    p.assigned_process = process;
                    p.decision_state = state;
                    p.unit_id = new_uid;
                    p.refresh_colors();
                    updated.push(p.part_id.clone());
                }
            }
        } else {
            return Err("Either 'part_id' or 'unit_id' is required".to_string());
        }

        asm.recompute_rollup();
        let units = asm.units.clone();
        let rollup = asm.rollup.clone();
        self.sync_assembly_to_project(&format!(
            "定型工艺 {} -> {} 件 (整机进度 {}%, TCO ¥{:.0})",
            process.display_zh(),
            updated.len(),
            rollup.progress_pct,
            rollup.total_unit_cost_cny
        ))?;
        Ok((updated, units, rollup))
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
        let (resolved_part_id, input_mesh_path): (String, PathBuf) = if let Some(stl) = stl_path_opt {
            let pid = part_id_opt
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    stl.file_stem()
                        .map(|x| x.to_string_lossy().to_string())
                        .unwrap_or_else(|| "part".to_string())
                });
            (pid, stl.to_path_buf())
        } else if let Some(pid) = part_id_opt {
            let asm = self
                .assembly
                .as_ref()
                .ok_or("No active assembly loaded; pass stl_path or call cad_load_assembly first")?;
            let part = if let Some(p) = asm.parts.iter().find(|p| p.part_id == pid) {
                p
            } else {
                let mut members = asm.parts.iter().filter(|p| p.unit_id == pid);
                let p = members.next().ok_or_else(|| format!("Unknown part or unit '{pid}'"))?;
                if members.next().is_some() {
                    return Err("Select one part or use deliver_by_atomic_units for the complete unit".into());
                }
                p
            };
            if solid_ingest::assembly::source_sha256(Path::new(&asm.source_path))
                .map_err(|e| e.to_string())? != asm.loaded_source_sha256 {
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
                    rep.print_time_min, rep.filament_g, rep.role_counts.outer_wall, rep.role_counts.infill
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
            let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?.as_nanos();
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
                    if report.status == "inspection_only" { "仅供检查" } else { "草案" },
                    report.total_units, report.total_files
                )),
            );
        }
        Ok(report)
    }

    // =========================================================================
    // ADR-17 & ADR-18 Universal Multi-Process Stages & Global Allocator (Tools 40..45)
    // =========================================================================

    fn resolve_mesh_path_for_tool(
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

    fn resolve_assembly_for_v21(&self,assembly_json_path:Option<&Path>,project_dir:Option<&Path>)->Result<AssemblyGraph,String>{
        // Reading an explicit candidate must not change the active project.
        let file=match (assembly_json_path,project_dir){
            (Some(_),Some(_))=>return Err("Specify either assembly_json_path or project_dir".into()),
            (Some(p),None)=>p.to_owned(),
            (None,Some(p))=>p.join("01_brief/assembly_graph.json"),
            (None,None)=>return self.assembly.clone().ok_or("No active assembly".into()),
        };
        let bytes=std::fs::read(&file).map_err(|e|format!("{}: {e}",file.display()))?;
        serde_json::from_slice(&bytes).map_err(|e|format!("Failed to parse AssemblyGraph {}: {e}",file.display()))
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
        let steel=resolved_pid.as_ref().and_then(|id|self.assembly.as_ref()?.parts.iter()
            .find(|p|p.part_id==*id && Path::new(&p.meshbin_path)==mp && p.assigned_process==solid_domain::ProcessKind::Mold))
            .and_then(|p|p.selected_quote()).and_then(|q|q.steel_tool).unwrap_or(false);
        let (mut report,finished)=solid_dfm_tco::morph::preview_for_tool(
            &mp,batch_qty,apply_fillet_mm,apply_draft_deg,remove_undercuts,uniform_wall_mm,steel)?;
        if !commit_step {return Ok(report)}
        let geometry=finished.ok_or_else(||report.blocked_reason.clone()
            .unwrap_or_else(||"No measured geometry to export".to_string()))?;
        let source=solid_occt::dfm_mesh::read_triangles_mm(&mp)?;
        if let Some(file)=step_path {
            let selected=if self.assembly.as_ref().is_some_and(|a|
                std::fs::canonicalize(&a.source_path).ok().is_some_and(|p| Some(p)==std::fs::canonicalize(file).ok())){
                solid_occt::dfm_input(file,part_id,None,self.assembly.as_ref()).map_err(|e|e.to_string())?
            } else { file.to_owned() };
            if !solid_deliver::release::same_step_surfaces(&selected,&source){
                return Err("The STEP input does not match the selected mesh".into());
            }
        }
        let root=out_dir.map(Path::to_path_buf).unwrap_or_else(||
            solid_domain::resolve_solidworks_home().join("out/dfm_exports"));
        let id=report.finished_mesh_sha256.as_ref().ok_or("Missing edited mesh digest")?;
        let name=format!("mold-{id}");
        let file=root.join(format!("{name}.step"));
        std::fs::create_dir_all(&root).map_err(|e|e.to_string())?;
        let verify=|p:&Path| {
            let Ok(v)=solid_occt::inspect_step_brep(p) else{return false};
            v.brep_valid && v.solid_count==1 && v.volume_cm3>0. &&
                (v.volume_cm3-report.after_volume_cm3.unwrap_or(0.)).abs()<0.0001 &&
                solid_deliver::release::same_step_surfaces(p,&geometry)
        };
        if file.exists(){
            if !verify(&file){return Err("Existing STEP differs from the requested geometry".into());}
        }else{
            let time=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .map_err(|e|e.to_string())?.as_nanos();
            let stage=root.join(format!(".{name}-{}-{time}.step",std::process::id()));
            let result=(|| -> Result<(),String>{
                solid_deliver::step::write_faceted_brep_step(&stage,&name,
                    "Solid Studio measured mold preview", &[(name.clone(),geometry.clone())])?;
                if !verify(&stage){return Err("STEP failed topology, volume or surface verification".into());}
                std::fs::hard_link(&stage,&file).map_err(|e|e.to_string())
            })();
            let _=std::fs::remove_file(&stage);
            result?;
        }
        report.committed_step_path=Some(file.display().to_string());
        report.occt_verified=true;
        if let Some(pid)=resolved_pid.filter(|id|part_id==Some(id.as_str()) && self.assembly.as_ref()
            .and_then(|asm|asm.parts.iter().find(|p|p.part_id==*id))
            .is_some_and(|p|Path::new(&p.meshbin_path)==mp)){
            if report.source_mesh_sha256!=*id{
                self.issued_edits.insert(pid,ledger::IssuedEdit{original:report.source_mesh_sha256.clone(),
                    finished:id.clone(),mesh:geometry,path:file,process:solid_domain::ProcessKind::Mold});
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
        analyze_cnc_toolpath(&mp, batch_qty, material, cutter_diameter_mm, enlarge_fillet_mm)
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
        analyze_sla_orientation(&mp, batch_qty, layer_thickness_mm, wall_thickness_mm, resin_type)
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
        self.allocate_checked(assembly_json_path,project_dir,batch_qty,strategy,target_unit_budget_cny,
            min_safety_factor,1.,None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn allocate_checked(&mut self,file:Option<&Path>,project:Option<&Path>,batch:u32,strategy:&str,
        cap:Option<f64>,target:f64,load:f64,programs:Option<&Programs>)->Result<ProcessMixOptimizationReport,String>{
        let mut candidate=self.resolve_assembly_for_v21(file,project)?;
        let mut report=solid_dfm_tco::allocation::optimize(&mut candidate,batch,strategy,cap,target,load,programs)?;
        // An external assembly is a quote request and is never written to an
        // unrelated open project. Failed guardrails leave state untouched.
        if file.is_some() || project.is_some(){report.applied=false;}
        if report.applied{
            self.assembly=Some(candidate);
            self.sync_assembly_to_project(&format!("全局成本工艺重排 ({}, N={} 台, 单台 ¥{:.2})",
                report.strategy,report.batch_qty,report.total_unit_tco_cny))?;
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
        self.evaluate_changes(assembly_json_path,project_dir,batch_qty_opt,1.,1.8,None,&ledger::Proposed::new())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_changes(&self,file:Option<&Path>,project:Option<&Path>,batch:Option<u32>,load:f64,target:f64,
            programs:Option<&Programs>,proposals:&ledger::Proposed)->Result<AssemblyDfmDeltaReport,String>{
        let asm=self.resolve_assembly_for_v21(file,project)?;
        let mut active=ledger::Issued::new();
        if project.is_none() && file.is_none(){
            for (id,edit) in &self.issued_edits{
                if !asm.parts.iter().any(|p|p.part_id==*id && p.assigned_process==edit.process){continue}
                if !solid_deliver::release::same_step_surfaces(&edit.path,&edit.mesh){
                    return Err(format!("Issued geometry is missing or stale for {id}"))
                }
                active.insert(id.clone(),edit.clone());
            }
        }
        ledger::evaluate(&asm,batch.unwrap_or(asm.batch_qty),load,target,programs,&active,proposals)
    }

    // =========================================================================
    // ADR-19 Mold Physics Depth: 50-Material DB, Packing/Cooling, Hex8 Warpage FEA & BVH Ejection (Tools 46..49)
    // =========================================================================

    /// Tool 46: `mold_material_library` — query/filter/recommend across 50 real engineering materials.
    #[allow(clippy::too_many_arguments)]
    pub fn mold_material_library(
        &self,
        action: &str,
        material_id: Option<&str>,
        category: Option<&str>,
        query: Option<&str>,
        min_yield_mpa: Option<f64>,
        max_cost_cny_kg: Option<f64>,
        process: Option<&str>,
    ) -> Result<MaterialLibraryResponse, String> {
        query_material_library(
            action,
            material_id,
            category,
            query,
            min_yield_mpa,
            max_cost_cny_kg,
            process,
        )
    }

    /// Tool 47: `mold_simulate_packing_cooling` — real packing, sink marks & conformal vs straight cooling.
    #[allow(clippy::too_many_arguments)]
    pub fn mold_simulate_packing_cooling(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        material_id: Option<&str>,
        packing_pressure_mpa: Option<f64>,
        coolant_inlet_c: Option<f64>,
        coolant_flow_lpm: Option<f64>,
        batch_qty: u32,
        write_openfoam_case: bool,
        run_openfoam: bool,
        out_dir: Option<&Path>,
        mold_inputs:solid_domain::mold_inputs::MoldInputs,
    ) -> Result<PackingCoolingReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        simulate_packing_and_cooling(&PackingCoolingRequest {
            mold_inputs,
            mesh_path: &mp,
            part_id: &pid,
            material_id,
            packing_pressure_mpa,
            coolant_inlet_c,
            coolant_flow_lpm,
            batch_qty,
            write_openfoam_case,
            run_openfoam,
            out_dir,
        })
    }

    /// Tool 48: `mold_simulate_warpage_fea` — pure-Rust 3D Hex8 thermo-elastic FEM + Jacobi-PCG warpage solver.
    #[allow(clippy::too_many_arguments)]
    pub fn mold_simulate_warpage_fea(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        material_id: Option<&str>,
        cooling_layout: &str,
        tolerance_mm: Option<f64>,
        export_calculix_inp: bool,
        out_dir: Option<&Path>,
    ) -> Result<WarpageFeaReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        simulate_warpage_fea(&WarpageFeaRequest {
            mesh_path: &mp,
            part_id: &pid,
            material_id,
            cooling_layout,
            tolerance_mm,
            export_calculix_inp,
            out_dir,
        })
    }

    /// Tool 49: `mold_verify_undercut_ejector` — real BVH dual-raycast undercut & ejector whitening stress audit.
    pub fn mold_verify_undercut_ejector(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        pull_axis: &str,
        material_id: Option<&str>,
        pin_diameter_mm: Option<f64>,
    ) -> Result<UndercutEjectorReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        analyze_undercut_and_ejector(&mp, &pid, pull_axis, material_id, pin_diameter_mm)
    }

    // =========================================================================
    // Phase 2 (v2.3 / v0.9.0): Native OCCT STEP Import, True B-Rep DFM & 3D Structural FEA (Tools 50..53)
    // =========================================================================

    /// Tool 50: `cad_import_step` — Native OCCT STEP import with verified content and converter identities,
    /// per-part `.meshbin` baking, and universal `AssemblyGraph` activation.
    pub fn cad_import_step(
        &mut self,
        step_path: &Path,
        deflection_mm: f64,
        batch_qty: u32,
        out_dir: Option<&Path>,
    ) -> Result<CadImportStepReport, String> {
        let (rep, asm_opt) = import_step_assembly(step_path, deflection_mm, batch_qty, out_dir)
            .map_err(|e| e.to_string())?;
        if let Some(asm) = asm_opt {
            self.issued_edits.clear();
            self.assembly = Some(asm);
            self.assembly_out_dir = Some(PathBuf::from(&rep.out_dir));
            self.active_stage = Stage::Brief;
            self.sync_assembly_to_project(&format!(
                "原生 OCCT 导入 STEP ({} 件, {:.2} cm³, cache_hit={})",
                rep.part_count, rep.total_volume_cm3, rep.cache_hit
            ))?;
        }
        Ok(rep)
    }

    /// Tool 51: `cad_apply_dfm_brep` — True OCCT B-Rep DFM export + lossless STEP round-trip
    /// re-read (for `.stp`/`.step`) OR pure-Rust mesh DFM transform (for `.stl`/`.meshbin`).
    #[allow(clippy::too_many_arguments)]
    pub fn cad_apply_dfm_brep(
        &mut self,
        input_path: &Path,
        process: &str,
        draft_deg: f64,
        fillet_mm: f64,
        shell_wall_mm: f64,
        shrinkage_pct: f64,
        cnc_corner_r_mm: f64,
        out_dir: Option<&Path>,
    ) -> Result<CadApplyDfmBrepReport, String> {
        let rep = cad_apply_dfm_brep(&CadApplyDfmBrepRequest {
            input_path,
            process,
            draft_deg,
            fillet_mm,
            shell_wall_mm,
            shrinkage_pct,
            cnc_corner_r_mm,
            out_dir,
        })
        .map_err(|e| e.to_string())?;
        Ok(rep)
    }

    /// Tool 52: `fea_analyze_load` — Pure-Rust 3D Hex8 linear elastic structural load FEA.
    #[allow(clippy::too_many_arguments)]
    pub fn fea_analyze_load(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        material_id: Option<&str>,
        load_n: f64,
        load_axis: &str,
        fixed_end: &str,
        export_calculix_inp: bool,
        out_dir: Option<&Path>,
    ) -> Result<FeaLoadReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        fea_analyze_load(&FeaLoadRequest {
            mesh_path: &mp,
            part_id: &pid,
            material_id,
            load_n,
            load_axis,
            fixed_end,
            export_calculix_inp,
            out_dir,
        })
    }

    /// Tool 53: `fea_compare_materials` — Multi-material structural strength-vs-cost comparison.
    #[allow(clippy::too_many_arguments)]
    pub fn fea_compare_materials(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        materials: Option<&[String]>,
        load_n: f64,
        load_axis: &str,
        fixed_end: &str,
        batch_qty: u32,
        min_fos_req: f64,
    ) -> Result<FeaCompareMaterialsReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        fea_compare_materials(
            &mp,
            &pid,
            materials,
            load_n,
            load_axis,
            fixed_end,
            batch_qty,
            min_fos_req,
        )
    }

    // =========================================================================
    // Phase 3 (v2.4 / v1.0.0): Full 4-Process Deliverables, Printer Queue,
    // Autonomous Multi-Step Optimizer & Project Lifecycle (Tools 54..57)
    // =========================================================================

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
        printer_dispatch_job(file_path, printer_profile, mode, endpoint_url, jobs_db_override)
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

    /// Tool 57: `project_lifecycle_op` — create / save_as / list / append_chat / read_chat.
    pub fn project_lifecycle_op(
        &self,
        action: &str,
        project_name: Option<&str>,
        source_path: Option<&Path>,
        project_dir: Option<&Path>,
        role: Option<&str>,
        content: Option<&str>,
    ) -> Result<ProjectLifecycleOpReport, String> {
        project_lifecycle_op(&ProjectLifecycleOpRequest {
            action,
            project_name,
            source_path,
            project_dir,
            role,
            content,
        })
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

    // =========================================================================
    // Solid Studio v3.0.0: Tools 59..65 (ADR-20..ADR-24)
    // =========================================================================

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

    /// Tool 60 (`ADR-21`): `fea_size_wall_anisotropic` — Reverse anisotropic & creep wall/rib sizing FEA.
    #[allow(clippy::too_many_arguments)]
    pub fn fea_size_wall_anisotropic(
        &self,
        mesh_path: Option<&Path>,
        part_id: Option<&str>,
        scenario_template: &str,
        load_n: f64,
        target_fos: f64,
        max_deflection_mm: f64,
        fixed_face_hint: Option<&str>,
        load_face_hint: Option<&str>,
        batch_qty: u32,
    ) -> Result<FeaSizeWallAnisotropicReport, String> {
        let (mp, resolved_pid) = self.resolve_mesh_path_for_tool(mesh_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        fea_size_wall_anisotropic(&FeaSizeWallAnisotropicRequest {
            mesh_path: &mp,
            part_id: &pid,
            scenario_template,
            load_n,
            target_fos,
            max_deflection_mm,
            fixed_face_hint,
            load_face_hint,
            batch_qty,
        })
    }

    /// Tool 61 (`ADR-22`): `datum_lock_and_offset` — Pure-geometry coaxial H7 bore / flange / insert / snap-fit lock.
    pub fn datum_lock_and_offset(
        &self,
        project_dir: Option<&Path>,
        assembly_path: Option<&Path>,
        spatial_pins: &[SpatialPinInput],
    ) -> Result<DatumLockAndOffsetReport, String> {
        let (asm, src) = resolve_assembly_for_v30(
            project_dir,
            assembly_path,
            self.assembly.as_ref(),
            200,
            "datum_lock",
        )?;
        let pdir = project_dir.or(self.projects.active_root.as_deref());
        datum_lock_and_offset(&DatumLockRequest {
            assembly: &asm,
            source_path: &src,
            project_dir: pdir,
            spatial_pins,
        })
    }

    /// Tool 62 (`ADR-23` L1): `assembly_verify_deformed_fit` — Deformed 3D static interference + non-datum relief.
    pub fn assembly_verify_deformed_fit(
        &self,
        project_dir: Option<&Path>,
        assembly_path: Option<&Path>,
        auto_compensate: bool,
    ) -> Result<AssemblyDeformedFitReport, String> {
        let (asm, src) = resolve_assembly_for_v30(
            project_dir,
            assembly_path,
            self.assembly.as_ref(),
            200,
            "deformed_fit",
        )?;
        assembly_verify_deformed_fit(&asm, &src, auto_compensate)
    }

    /// Tool 63 (`ADR-23` L2): `assembly_monte_carlo_yield` — 1,000-trial 3D tolerance stackup batch yield + Cpk.
    pub fn assembly_monte_carlo_yield(
        &self,
        project_dir: Option<&Path>,
        assembly_path: Option<&Path>,
        trials: usize,
        seed: u64,
    ) -> Result<AssemblyMonteCarloYieldReport, String> {
        let (asm, src) = resolve_assembly_for_v30(
            project_dir,
            assembly_path,
            self.assembly.as_ref(),
            200,
            "mc_yield",
        )?;
        assembly_monte_carlo_yield(&asm, &src, trials, seed)
    }

    /// Tool 64 (`ADR-23` L3): `assembly_simulate_contact_fit` — Snap-fit force + assembled/exploded/24-frame path audit.
    pub fn assembly_simulate_contact_fit(
        &self,
        project_dir: Option<&Path>,
        assembly_path: Option<&Path>,
        load_kg: f64,
        intermediate_frames: usize,
    ) -> Result<AssemblyContactFitReport, String> {
        self.contact_path(project_dir,assembly_path,load_kg,intermediate_frames,None,None,None,"conformal")
    }

    pub fn contact_path(&self,project_dir:Option<&Path>,assembly_path:Option<&Path>,
        load_kg:f64,intermediate_frames:usize,translations:Option<&std::collections::BTreeMap<String,[f64;3]>>,
        programs:Option<&solid_moldflow::mechanics::Programs>,joint:Option<&str>,cooling:&str
    )->Result<AssemblyContactFitReport,String>{
        if translations.is_some() && joint.is_some(){return Err("Choose a joint or a set of translations for one sweep".into())}
        if !(8..=48).contains(&intermediate_frames) || !(0.0..=20.0).contains(&load_kg){
            return Err("Expected 8 to 48 intermediate frames and a load of 0 to 20 kg".into());
        }
        let (asm, src) = resolve_assembly_for_v30(
            project_dir,
            assembly_path,
            self.assembly.as_ref(),
            200,
            "contact_fit",
        )?;
        if cooling=="conformal" && joint.is_none() && translations.is_none() && programs.is_none(){return assembly_simulate_contact_fit(&asm,&src,load_kg,intermediate_frames)}
        let deltas=solid_moldflow::assembly_fit::drift::solve(&asm,programs,load_kg)?;
        solid_moldflow::assembly_fit::audit_assembly(&asm,&src,load_kg,intermediate_frames,translations,&deltas,programs,joint,cooling,None)
    }

    /// Tool 65 (`ADR-24`): `drawing_export_iso_2d_pdf` — Real vector ISO 128 3-view + Section A-A 2D PDF drawing.
    #[allow(clippy::too_many_arguments)]
    pub fn drawing_export_iso_2d_pdf(
        &self,
        input_path: Option<&Path>,
        part_id: Option<&str>,
        out_pdf_path: Option<&Path>,
        material_label: Option<&str>,
        finish_spec: Option<&str>,
        batch_qty: u32,
        process_hint: Option<ProcessKind>,
    ) -> Result<Iso2dDrawingPdfReport, String> {
        let (mut mp, resolved_pid) = self.resolve_mesh_path_for_tool(input_path, part_id)?;
        let pid = resolved_pid.unwrap_or_else(|| "part".to_string());
        if input_path.is_some() && part_id.is_some() && mp.extension().and_then(|s|s.to_str())
            .is_some_and(|s|s.eq_ignore_ascii_case("stp") || s.eq_ignore_ascii_case("step")) {
            let inspection=solid_occt::inspect_step_brep(&mp).map_err(|e|e.to_string())?;
            if inspection.solid_count!=1 {
                mp=solid_occt::dfm_input(&mp,part_id,None,self.assembly.as_ref()).map_err(|e|e.to_string())?;
            }
        }
        let out_pdf = out_pdf_path.map(|p| p.to_path_buf()).unwrap_or_else(|| {
            let slug:String=pid.chars().map(|c|if c.is_alphanumeric() || c=='-'{c}else{'_'}).take(80).collect();
            solid_domain::resolve_solidworks_home().join("out/drawings").join(format!("{slug}_iso_drawing.pdf"))
        });
        drawing_export_iso_2d_pdf(&Iso2dDrawingRequest {
            input_path: &mp,
            part_id: Some(&pid),
            out_pdf_path: &out_pdf,
            material_label,
            finish_spec,
            batch_qty,
            process_hint,
        })
    }

    pub fn deliver(
        &mut self,
        output_dir: &str,
        sync_urdf_path: Option<&str>,
    ) -> Result<solid_domain::DeliveryManifest, String> {
        self.require_reference()?;
        let out = PathBuf::from(output_dir);
        let src_urdf = self.adora_dir.join("adora_nano/adora_nano.urdf");
        let src_ref = if src_urdf.exists() {
            Some(src_urdf.as_path())
        } else {
            None
        };
        let sync_pb = sync_urdf_path.map(PathBuf::from);
        let manifest = export_delivery_pack(&out, src_ref, &self.model, sync_pb.as_deref())
            .map_err(|e| e.to_string())?;
        self.active_stage = Stage::Ship;
        self.last_delivery = Some(manifest.clone());
        if self.projects.is_open() {
            let st = self.snapshot_state();
            if !manifest.reference_only && manifest.all_gates_passed && solid_domain::passed_all_gates(&manifest.gates) {
                self.projects.mark_delivery_fresh(st);
            } else {
                self.projects.mark_state_mutated("Delivery gates incomplete", true, st);
            }
        }
        Ok(manifest)
    }

    pub fn switch_bom_process_str(
        &mut self,
        group_id: &str,
        process_str: &str,
        batch_volume: Option<u32>,
    ) -> Result<solid_domain::BomLedger, String> {
        self.require_reference()?;
        if let Some(n) = batch_volume {
            self.model.set_batch_volume(n).map_err(|e| e.to_string())?;
        }
        let proc = ManufacturingProcess::from_str_loose(process_str)
            .ok_or_else(|| format!("Unknown manufacturing process '{}'", process_str))?;
        let ledger = self
            .model
            .bom_switch_process(group_id, proc)
            .map_err(|e| e.to_string())?;
        self.sync_active_project_dirty(
            &format!(
                "切换 BOM 工艺 {} -> {} (N={} 台, TCO ¥{:.0})",
                group_id,
                proc.display_zh(),
                ledger.batch_volume,
                ledger.unit_tco_cny
            ),
            true,
        );
        Ok(ledger)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_session_zones_and_proposal_state_transitions() {
        let mut s = EngineSession::default();
        let zones = s
            .update_zone(
                ZoneKind::Grow,
                vec!["left_shoulder".into(), "right_shoulder".into()],
                "@left_shoulder_mount".into(),
                "双侧轴承环强化".into(),
            )
            .unwrap();
        assert_eq!(s.viewport_mode, ViewportMode::Zones);
        assert!(zones.iter().any(|z| z.anchor == "@left_shoulder_mount" && !z.locked));

        let g = s.review_proposal("prop_so102_shoulder_v4", "preview_ghost").unwrap();
        assert_eq!(g.status, ProposalStatus::GhostPreview);
        assert!(g.temp_tab_active);

        let acc = s.review_proposal("prop_so102_shoulder_v4", "accept").unwrap();
        assert_eq!(acc.status, ProposalStatus::Accepted);
        assert!(!acc.temp_tab_active);
        assert_eq!(s.active_stage, Stage::Tune);
        let ver_after_first = acc.version;
        let acc2 = s.review_proposal("prop_so102_shoulder_v4", "accept").unwrap();
        assert_eq!(acc2.version, ver_after_first, "repeated accept must be idempotent");
    }

    #[test]
    fn blank_project_cannot_inherit_example_signoff_or_artifacts() {
        let scratch = study_files::StudyFiles::new().unwrap();
        let mut session = EngineSession::default();
        session.project_new("Blank", scratch.path(), "blank", false).unwrap();
        let output = scratch.path().join("demo");
        assert!(session.deliver(output.to_str().unwrap(), None).is_err());
        assert!(session.dfm_apply_decision("m02_sliders", "alu_steel_insert").is_err());
        assert!(session.snapshot_state().gates.is_empty());
        assert!(!output.exists());
        assert!(session.project_status().delivery_stale);
    }

    #[test]
    fn engine_session_snapshot_state_is_consistent() {
        let s = EngineSession::default();
        let st = s.snapshot_state();
        assert_eq!(st.batch_volume, 200);
        assert_eq!(st.candidates.len(), 4);
        assert_eq!(st.gates.len(), 8);
        assert!((st.bom.unit_tco_cny - 1680.0).abs() < 1e-6);
        assert!((st.baseline_physics.tip_deflection_mm - 7.5).abs() < 0.25);
        assert_eq!(st.zoom.current_level, ZoomLevel::L0System);
    }

    #[test]
    fn unpriced_custom_layout_and_preview_never_mutate_or_charge_the_reference() {
        let mut session = EngineSession::default();
        let gate = GatePoint {
            id: "A".into(), label: "first".into(), pos_mm: [0., 0., 12.],
            diameter_mm: 2.5, valve_delay_s: 0.,
        };
        for id in ["Prototype-1", "G1"] {
            let result = session.run_moldflow_fast("pc_abs", id, Some(vec![gate.clone()]), None, false).unwrap();
            assert_eq!(result.price_basis, "custom_layout_unpriced");
            assert!(result.m02_piece_cost_cny.is_none() && result.robot_tco_cny.is_none());
            assert!(result.alu_7075_expected_shots.is_none() && result.m02_piece_delta_cny.is_none());
            assert_eq!(result.candidate_id, id);
        }
        let mut near = gate.clone();
        near.id = "B".into();
        assert!(session.run_moldflow_fast("pc_abs", "Probe", Some(vec![gate.clone(), near]), None, false).is_err());
        assert!(session.run_moldflow_fast("pc_abs", "G1", Some(vec![gate]), None, true).is_err());
        assert_eq!(session.active_stage, Stage::Brief);
        assert!(session.model.moldflow_gate_id.is_none());
    }

    #[test]
    fn reference_preview_isolation_failed_commits_and_unsigned_budget_roundtrip() {
        use std::fs;
        let scratch = study_files::StudyFiles::new().unwrap();
        let mut s = EngineSession::default();
        s.project_new("Unsigned", scratch.path(), "adora_nano", false).unwrap();
        let root = s.projects.active_root().unwrap().to_path_buf();
        let before = serde_json::to_value(&s.projects.manifest).unwrap();
        let camera = |s: &mut EngineSession, id: &str| {
            s.viewport_control(Some("front"), None, None, Some(0.25), None, None, Some(id))
        };
        let drag = |s: &mut EngineSession, apply: bool| {
            s.moldflow_drag_gate("pc_abs", "G3", 2, None, Some([0., 18., 0.]), apply)
        };
        let a = drag(&mut s, false).unwrap().mfield_path.unwrap();
        let b = drag(&mut s, false).unwrap().mfield_path.unwrap();
        assert_ne!(a, b);
        for path in [a,b] {
            assert!(fs::metadata(&path).unwrap().len() > 100);
            fs::remove_file(&path).unwrap();
            fs::remove_dir(Path::new(&path).parent().unwrap()).unwrap();
        }
        assert!(camera(&mut s, "invalid").is_err());
        let log = root.join("agent_log/audit.jsonl");
        fs::rename(&log, scratch.path().join("audit-copy")).unwrap();
        fs::create_dir(&log).unwrap();
        assert!(camera(&mut s, "G3").is_err());
        assert!(drag(&mut s, true).is_err());
        assert_eq!(s.viewport.camera_preset, "iso");
        assert_eq!(s.active_stage, Stage::Brief);
        assert_eq!(serde_json::to_value(&s.projects.manifest).unwrap(), before);
        assert!(s.model.moldflow_gate_id.is_none());
        assert!(!root.join("03_tune/moldflow_3d_fields/m02_g3_field.mfield").exists());
        fs::remove_dir(&log).unwrap();
        fs::rename(scratch.path().join("audit-copy"), &log).unwrap();
        camera(&mut s, "G2").unwrap();
        let changed = drag(&mut s, true).unwrap();
        let field = changed.mfield_path.unwrap();
        assert!(Path::new(&field).starts_with(&root) && Path::new(&field).is_file());
        s.project_save(None).unwrap();
        s.project_close(false, false).unwrap();
        assert_eq!(s.viewport.camera_preset, "iso");
        s.project_load(&root, false).unwrap();
        assert_eq!(s.viewport.camera_preset, "front");
        assert_eq!(s.viewport.candidate_id, "G3");
        assert_eq!(s.model.moldflow_gate_id.as_deref(), Some("G3"));
        assert!(!s.model.m02_confirmed);
        assert_eq!(s.model.compute_bom_ledger().unit_tco_cny, 1665.);
        let next = s.moldflow_drag_gate("pc_abs", "g3", 1, None, Some([0., 8., 0.]), true).unwrap();
        assert_eq!(next.candidate.gates[1].pos_mm, changed.snapped_pos_mm);
        assert_eq!(next.before_clamping_ton, changed.after_clamping_ton);
        s.project_save(None).unwrap();
        s.project_new("Next", scratch.path(), "blank", false).unwrap();
        assert_eq!(s.viewport.camera_preset, "iso");
        assert!(drag(&mut s, true).is_err());
        assert!(s.model.moldflow_gate_id.is_none());
    }

    #[test]
    fn engine_session_zoom_and_moldflow_fast_linkage() {
        let mut s = EngineSession::default();
        let z2 = s
            .zoom_navigate(
                ZoomLevel::L2SubAssembly,
                Some("left_shoulder_assembly"),
                true,
                Some("V2"),
            )
            .unwrap();
        assert!(z2.fullscreen);
        assert!((z2.bubble_up_chain.l0_whole_robot_tco_cny - 1914.0).abs() < 1e-6);

        let g1 = s
            .run_moldflow_fast("pc_abs_pc345k", "G1", None, None, true)
            .unwrap();
        assert!((g1.m02_piece_cost_cny.unwrap() - 54.0).abs() < 1e-6);
        assert!((s.model.compute_bom_ledger().unit_tco_cny - 1666.0).abs() < 1e-6);
    }
}
