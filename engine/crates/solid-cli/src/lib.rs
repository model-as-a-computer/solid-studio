#![recursion_limit = "512"]

pub mod mcp;
pub mod seed;
mod study_files;

mod session;
pub use session::comparison::{MemberStudy,RouteTrial};

use solid_deliver::print_bay::VirtualPrinterSession;
use solid_dfm_tco::adora_reference::{default_proposal_snapshot, DfmTcoModel};
use solid_dfm_tco::ledger;
use solid_domain::{
    default_spatial_zones, AssemblyGraph, AssemblyRollup, ColorCodeMode, DesignBrief, PeelViewMode,
    ProposalSnapshot, SpatialZone, Stage, StudioState, ViewportControlState, ViewportMode,
    ZoomLevel,
};
use solid_ingest::default_refs_dirs;
use solid_physics::adora_reference::solve_variant_physics;
use solid_project::ProjectManager;
use std::collections::BTreeMap;
use std::path::PathBuf;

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
    /// ADR-14 Print Bay virtual printer session and slice manifest.
    pub print_bay: VirtualPrinterSession,
    /// ADR-15 Universal Zero-Hardcoding CAD Assembly Graph (`.urdf` / `.stl` / `.stp`).
    pub assembly: Option<AssemblyGraph>,
    /// ADR-15 Directory where per-part `.meshbin` and `assembly_graph.json` were baked.
    pub assembly_out_dir: Option<PathBuf>,
    /// ADR-18 Parts whose DFM adaptations have been applied in this session.
    issued_edits: ledger::Issued,
    /// True for fresh sessions, blank projects and imported assemblies.
    pub is_blank_project: bool,
}

impl Default for EngineSession {
    fn default() -> Self {
        let brief = DesignBrief::default();
        let model = DfmTcoModel::inactive(brief.constraints.clone(), brief.constraints.initial_batch);
        Self {
            active_stage: Stage::Brief,
            viewport_mode: ViewportMode::Model,
            selected_plan_id: String::new(),
            zoom_level: ZoomLevel::L0System,
            zoom_target_id: String::new(),
            zoom_fullscreen: false,
            zoom_selected_variant: None,
            brief,
            zones: default_spatial_zones(),
            proposal: Self::empty_proposal_snapshot(),
            model,
            adora_dir: PathBuf::new(),
            so102_dir: PathBuf::new(),
            last_delivery: None,
            projects: ProjectManager::default(),
            viewport: ViewportControlState::default(),
            print_bay: VirtualPrinterSession::default(),
            assembly: None,
            assembly_out_dir: None,
            issued_edits: ledger::Issued::new(),
            is_blank_project: true,
        }
    }
}

impl EngineSession {
    /// Explicit legacy examples and their seed generator use this constructor.
    /// None of the generic entry points read the robot asset directories.
    pub fn adora_reference() -> Self {
        let (adora_dir, so102_dir) = default_refs_dirs();
        Self {
            selected_plan_id: "plan_b".into(),
            zoom_target_id: "adora_nano_robot".into(),
            brief: solid_domain::adora_reference::brief(),
            zones: solid_domain::adora_reference::spatial_zones(),
            proposal: default_proposal_snapshot(),
            model: DfmTcoModel::default(),
            viewport: solid_domain::adora_reference::viewport(),
            adora_dir,
            so102_dir,
            is_blank_project: false,
            ..Self::default()
        }
    }

    pub(crate) fn require_reference(&self) -> Result<(), String> {
        if self.assembly.is_some() || self.is_blank_project || self.projects.has_workspace() {
            return Err(
                "Adora reference only. Select the adora_nano template explicitly or use assembly and member tools for the active design.".into(),
            );
        }
        Ok(())
    }

    pub fn snapshot_state(&self) -> StudioState {
        if self.is_blank_project || self.assembly.is_some() || self.projects.has_workspace() {
            let mut st = solid_project::blank_studio_state(&self.brief.project_name);
            st.active_stage = self.active_stage;
            st.viewport_mode = self.viewport_mode;
            st.batch_volume = self.model.batch_volume;
            st.bom.batch_volume = st.batch_volume;
            st.dfm.batch_volume = st.batch_volume;
            st.brief = self.brief.clone();
            st.zones = self.zones.clone();
            st.active_proposal = self.proposal.clone();
            st.last_delivery = self.last_delivery.clone();
            if let Some(ref asm) = self.assembly {
                if let Ok(view) = Self::assembly_zoom(
                    asm, self.zoom_level, &self.zoom_target_id,
                    self.zoom_fullscreen, self.zoom_selected_variant.as_deref(),
                ) {
                    st.zoom = view;
                }
                st.dfm.batch_volume = asm.batch_qty;
                st.last_delivery = None;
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
}
