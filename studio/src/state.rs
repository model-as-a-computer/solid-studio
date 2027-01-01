//! Universal `solid-studio` v2.1 (`ADR-16` + `ADR-17` + `ADR-18`) reactive state.
//!
//! Zero product-specific constants, zero dev jargon, zero UI-thread blocking:
//! - Realigned 4-stage primary axis: `1 Import` -> `2 Allocate` -> `3 Adapt` -> `4 Ship`.
//! - Global Batch (`50 / 200 / 1,000 / 5,000 台`) & Strategy (`零开模` / `混搭最优 ★` / `全钢模`)
//!   allocator with live 80/20 Pareto ranking & log-scale TCO crossover curves.
//! - 4 Standalone `3 Adapt` process stages: `FDM` (async Makepad Fab `SBD1` beads),
//!   `注塑` (Demold + Mold DFM Morph + Moldflow), `CNC` (5-Axis A/C Trunnion), `SLA` (35° Vat Pull-Up).
//! - Local slicing previews and engine-owned delivery requests run off the UI thread.
//! - UI preferences persist exclusively to `studio_ui.json` (NEVER overwrite `project.json`).

use crate::cad_loader::{
    is_step_path,
    load_step_via_occt_blocking, normalize_user_path, sanitize_id, try_load_cached_step_assembly,
    urdf_is_loadable,
};
use crate::fab_beads::{FabWorkEvent, FabWorker, SliceCacheKey, SliceParams};
use crate::model::{
    find_project_source_hint,
    format_cny, format_wan, resin_catalog_50, resin_index_by_id,
    scan_existing_projects, AdaptProcess, AdaptScopeMode, AdaptSubTab, AssemblyGraph,
    AtomicDeliverySummary, BeadColorMode, BeadsFile,
    CncStageState, CncVariant, ColorCodeMode, CoolingChannelKind, DecisionState,
    DiscoveredProject, FabSliceSummary, FdmFilament, FdmLayerVisibility, FdmVariant,
    FeaAssemblySummary, GlobalStrategy, ManufacturingUnit, MoldStageState, MoldSubMode,
    MoldVariant, OptimizerPlan, OptimizerRunResult, PartNode, PeelViewMode, PrinterJobState,
    PrinterProfile, ProcessKind, SectionAxis, ShipViewMode, SlaPrinterArch, SlaStageState,
    SlaSubMode, SlaVariant, SlsStageState, StudioUiPrefs, TcoAnalysis, TopStage,
    WarpageDisplayMode,
};
use crate::agent_setup::{AgentProbeManager, AgentProfile, AgentRuntime};
use crate::codex_bridge::{extract_studio_actions, CodexBridge, CodexEvent, ToolCallRequest};
use crate::octos_bridge::{BridgeEvent, OctosBridge};
use crate::paths;
use crate::sla_slicer::{SlaSliceCacheKey, SlaSliceStack, SlaWorkEvent, SlaWorker};
use crate::v3_engine::{
    compute_process_advisor, wall_options_pending, datums_from_report,
    project_part_to_iso_drawing, fit_reports, FitDisplay, AdvisorGoalInput,
    DatumLockState, IsoDrawingData, PhysicalFitState, ProcessAdvisorResult, SpatialCommentPin,
    WallSizingResult,
};
use makepad_widgets::SignalToUI;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

mod session;
mod selection;
mod loading;
mod additive_prep;
pub(crate) mod cad_edit;
pub(crate) mod deliverables;
mod repair;
mod slicing;
mod print_preview;
mod process_availability;
pub(crate) mod process_prep;
pub(crate) mod phase7;
pub(crate) mod phase8;
pub(crate) mod phase9;
mod process_study;
pub(crate) mod quotation;
mod sourcing;
mod playback;

struct StepLoadEvent {
    gen: u64,
    source_path: PathBuf,
    project_dir: Option<PathBuf>,
    result: Result<AssemblyGraph, String>,
}

use adaptation::DfmExportEvent;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScreenMode {
    #[default]
    Hub,
    Workspace,
}

#[derive(Clone, Debug)]
pub struct ChatMessage {
    pub from_user: bool,
    pub speaker: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PendingCloseAction {
    #[default]
    None,
    CloseToHub,
    Quit,
    SwitchProject(PathBuf),
    OpenPath(PathBuf),
    CreateFrom(PathBuf),
}

#[path="migration.rs"]
pub mod migration;
#[path = "groups.rs"]
mod groups;
#[path = "subsystems.rs"]
pub(crate) mod subsystems;
#[path = "workspace.rs"]
mod workspace;
#[path="source_link.rs"]
pub mod source_link;
#[path = "delivery.rs"]
mod delivery;
#[path="wall.rs"]
mod wall;
#[path="mechanical.rs"]
mod mechanical;
#[path="engineering.rs"]
mod engineering;
#[path="fit_edit.rs"]
mod fit_edit;
#[path="tradeoff.rs"]
mod tradeoff;
pub use tradeoff::{Axis as TradeAxis,TradePlot,TraceView};
#[path="drawings.rs"]
mod drawings;
#[path="cooling.rs"]
mod cooling;
pub use cooling::CoolingReport;
#[path = "spatial.rs"]
mod spatial;
#[path = "datum_report.rs"]
mod datum_report;
#[path="adaptation.rs"]
mod adaptation;
#[path="powder.rs"]
mod powder;
#[path="print_review.rs"]
mod print_review;
#[path="fdm_preview.rs"]
mod fdm_preview;
use fdm_preview::FdmJob;
pub use fdm_preview::FdmPreview;
#[path="fdm_compare.rs"]
mod fdm_compare;
#[path="fill.rs"]
mod fill;
pub use fill::{FillPreview,FillField};
#[path="launch.rs"]
mod launch;
#[path="commands.rs"]
mod commands;
#[path="optimizer.rs"]
mod optimizer;
pub use workspace::EngineeringUndoSnapshot;
#[path="brief.rs"]
pub mod brief;
#[path="simulation.rs"]
pub mod simulation;

pub struct StlConfirmation {
    path:PathBuf,
    digest:String,
    pub dimensions:[f32;3],
}

pub struct StudioState {
    pub pending_source:Option<migration::MissingSource>,
    pub stl_confirmation:Option<StlConfirmation>,
    pub ask_stl_units:bool,
    deferred_cli:Option<launch::Intent>,
    workspace: workspace::Workspace,
    pub(crate) subsystems: subsystems::Library,
    pub(crate) sub_editor: subsystems::Editor,
    delivery: delivery::Delivery,
    engineering: engineering::Engineering,
    creating_after_step: Option<PathBuf>,
    prompt_proposal:Option<commands::Proposal>,
    pub screen: ScreenMode,
    pub top_stage: TopStage,
    pub adapt_process: AdaptProcess,
    pub adapt_sub_tab: AdaptSubTab,
    pub adapt_scope: AdaptScopeMode,
    pub(crate) compare_processes: bool,
    pub ship_view_mode: ShipViewMode,
    pub strategy: GlobalStrategy,
    pub graph: Option<AssemblyGraph>,
    pub tco_cache: TcoAnalysis,
    pub fea_load_kg: f32,
    pub fea_cache: FeaAssemblySummary,
    // ---- v3.0 Universal Multi-Process Physics, Datum Lock, Fit & 2D Blueprint State ----
    pub advisor_goal: AdvisorGoalInput,
    pub advisor_result: ProcessAdvisorResult,
    pub sls: SlsStageState,
    powder_job:powder::Job,
    pending_print:Option<print_review::Pending>,
    print_proofs:print_review::Proofs,
    comparison:fdm_compare::Comparison,
    filling:fill::Job,
    pub wall_sizing: WallSizingResult,
    pub datum_lock: DatumLockState,
    pub brief:brief::Brief,
    pub spatial_radius_mm:f32,
    pub physical_fit: PhysicalFitState,
    pub active_drawing: IsoDrawingData,
    pub selected_ship_bucket: usize,
    pub guide_page: usize,
    pub allocate_show_tco_chart: bool,
    // ---- P1-16 Hardening: Canonical Dirty / Stale / Undo / Save-Guard / Single-Scope Sync ----
    pub saved_fingerprint: String,
    pub exported_fingerprint: String,
    pub engineering_dirty: bool,
    pub delivery_stale: bool,
    pub close_guard_open: bool,
    pub quit_confirmed: bool,
    pub pending_close_action: PendingCloseAction,
    pub last_save_error: String,
    pub undo_stack: Vec<EngineeringUndoSnapshot>,
    pub redo_stack: Vec<EngineeringUndoSnapshot>,
    pub repaired_meshes: std::collections::BTreeMap<String, String>,
    pub(crate) original_part_meshes: std::collections::BTreeMap<
        String,
        (
            String,
            crate::model::PartGeometryMetrics,
            ProcessKind,
            Vec<crate::model::ProcessOptionQuote>,
        ),
    >,
    pub active_fdm_key: Option<SliceCacheKey>,
    pub printer_dispatch_ack: String,
    pub simulated_save_failure_for_test: bool,
    pub selected_part_id: String,
    pub expanded_unit_id: String,
    pub part_filter_query: String,
    pub part_page: usize,
    pub unit_page:usize,
    pub allocation_page:usize,
    pub part_show_all_units: bool,
    pub batch_qty: u32,
    // ---- Pane visibility (ADR-16 Plan B 3-Pane Decoupling) ----
    pub left_open: bool,
    pub ai_open: bool,
    pub ai_follow: bool,
    pub fullscreen: bool,
    // ---- FDM Pure 3-Variant Workbench + Async Slicing & In-Memory Cache ----
    pub fdm_variant: FdmVariant,
    pub fdm_filament: FdmFilament,
    pub fdm_layers: FdmLayerVisibility,
    pub active_beads: Option<BeadsFile>,
    pub active_slice_summary: Option<FabSliceSummary>,
    pub active_layer: u32,
    pub active_move: u32,
    pub last_fdm_nest_summary: String,
    pub move_playing: bool,
    pub bead_color_mode: BeadColorMode,
    pub slice_params: SliceParams,
    fdm_job: FdmJob,
    pub exporting_in_progress: bool,
    pub slice_gen: u64,
    slice_cache: fdm_preview::PreviewCache,
    pub fab_worker: FabWorker,
    // ---- v2.6 Async `SLD1` SLA Tile & Laser Hatch Slicer ----
    pub active_sla_stack: Option<SlaSliceStack>,
    pub sla_slicing_in_progress: bool,
    pub sla_slice_gen: u64,
    pub sla_slice_cache: HashMap<SlaSliceCacheKey, SlaSliceStack>,
    pub sla_worker: SlaWorker,
    // ---- v2.3 Async STEP OCCT Loader & Real DFM B-Rep Exporter ----
    step_rx: Option<Receiver<StepLoadEvent>>,
    step_gen: u64,
    pub step_loading_in_progress: bool,
    dfm_export_rx: Option<Receiver<DfmExportEvent>>,
    pub last_dfm_export_path: Option<PathBuf>,
    // ---- ADR-17 Process Simulation States ----
    pub mold: MoldStageState,
    pub cnc: CncStageState,
    pub sla: SlaStageState,
    pub phase4: process_prep::Phase4PrepState,
    pub phase5: deliverables::Phase5DeliverablesState,
    pub phase7: phase7::Phase7State,
    pub phase8: phase8::Phase8State,
    pub phase9: phase9::Phase9State,
    pub last_interference_parts: std::collections::BTreeSet<String>,
    pub last_dcad_summary: String,
    // Feedback is keyed to the actual mesh revision, including undo and redo.
    pub(crate) repair_feedback: std::collections::BTreeMap<(String, String, solid_geometry::repair::RepairProcess), String>,
    pub(crate) show_repair_errors: bool,
    pub(crate) repair_markers: Option<(String, String, Vec<[f32; 3]>)>,
    repair_development: Option<repair::kernel::Development>,
    pub(crate) repair_kernel_status: String,
    // ---- Delivery, Discovery, Pure Octos Chat & Receipts ----
    pub last_delivery: Option<AtomicDeliverySummary>,
    pub printer_profile: PrinterProfile,
    pub printer_job: PrinterJobState,
    pub optimizer_result: Option<OptimizerRunResult>,
    pub pending_camera_focus_part: Option<String>,
    pub hub_projects: session::HubProjects,
    pub discovered_cad_files: Vec<PathBuf>,
    pub active_project_dir: Option<PathBuf>,
    pub chat: Vec<ChatMessage>,
    pub receipts: Vec<String>,
    pub octos_bridge: OctosBridge,
    pub codex_bridge: CodexBridge,
    pub agent_profile: AgentProfile,
    pub agent_probes: AgentProbeManager,
    pub pending_codex_tools: Vec<ToolCallRequest>,
    pub pending_studio_directives: Vec<(String, serde_json::Value)>,
    codex_stream_idx: Option<usize>,
    codex_stream_started: bool,
    // ---- Camera & Section State ----
    pub cam_yaw: f32,
    pub cam_pitch: f32,
    pub cam_distance: f32,
    pub cam_pan_x: f32,
    pub cam_pan_y: f32,
    pub section: crate::model::Section,
    pub orthographic: bool,
    pub snap_peel_once: bool,
    pub status_toast: String,
    pub hub_status: String,
    pub hub_status_is_err: bool,
}

impl Default for StudioState {
    fn default() -> Self {
        Self::new()
    }
}

impl StudioState {
    pub fn new() -> Self {
        let projects = scan_existing_projects(&paths::projects_root());
        let cads = paths::discover_local_cad_files(8);
        let agent_profile = AgentProfile::load_saved();
        let codex_bridge = CodexBridge::from_profile(&agent_profile);
        let rt_name = codex_bridge.active_runtime_name();
        let mut st = Self {
            screen: ScreenMode::Hub,
            prompt_proposal:None,
            workspace: workspace::Workspace::default(),
            subsystems: Default::default(),
            sub_editor: Default::default(),
            delivery: delivery::Delivery::default(),
            engineering: engineering::Engineering::default(),
            creating_after_step: None,
            pending_source:None,
            stl_confirmation:None,
            ask_stl_units:false,
            deferred_cli:None,
            top_stage: TopStage::Import,
            adapt_process: AdaptProcess::Fdm,
            adapt_sub_tab: AdaptSubTab::ProcessSim,
            adapt_scope: AdaptScopeMode::SinglePart,
            compare_processes: false,
            ship_view_mode: ShipViewMode::Dual3D2D,
            strategy: GlobalStrategy::HybridOptimal,
            graph: None,
            tco_cache: TcoAnalysis::default(),
            fea_load_kg: 1.0,
            fea_cache: FeaAssemblySummary::default(),
            advisor_goal: AdvisorGoalInput::default(),
            advisor_result: ProcessAdvisorResult::default(),
            sls: SlsStageState::default(),
            powder_job:Default::default(),
            pending_print:None,
            print_proofs:Default::default(),
            comparison:Default::default(),
            filling:Default::default(),
            wall_sizing: WallSizingResult::default(),
            datum_lock: DatumLockState::default(),
            brief:Default::default(),
            spatial_radius_mm:2.,
            physical_fit: PhysicalFitState::default(),
            active_drawing: IsoDrawingData::default(),
            selected_ship_bucket: 0,
            guide_page: 0,
            allocate_show_tco_chart: true,
            saved_fingerprint: String::new(),
            exported_fingerprint: String::new(),
            engineering_dirty: false,
            delivery_stale: false,
            close_guard_open: false,
            quit_confirmed: false,
            pending_close_action: PendingCloseAction::None,
            last_save_error: String::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            repaired_meshes: std::collections::BTreeMap::new(),
            original_part_meshes: std::collections::BTreeMap::new(),
            active_fdm_key: None,
            printer_dispatch_ack: "待下发".to_string(),
            simulated_save_failure_for_test: false,
            selected_part_id: String::new(),
            expanded_unit_id: String::new(),
            part_filter_query: String::new(),
            part_page: 0,
            unit_page:0,
            allocation_page:0,
            part_show_all_units: false,
            batch_qty: 200,
            left_open: true,
            ai_open: false,
            ai_follow: true,
            fullscreen: false,
            fdm_variant: FdmVariant::StrengthPetgCf,
            fdm_filament: FdmFilament::PetgCf,
            fdm_layers: FdmLayerVisibility::default(),
            active_beads: None,
            active_slice_summary: None,
            active_layer: 1,
            active_move: 1,
            last_fdm_nest_summary: String::new(),
            move_playing: false,
            bead_color_mode: BeadColorMode::Role,
            slice_params: SliceParams::default(),
            fdm_job: FdmJob::Idle,
            exporting_in_progress: false,
            slice_gen: 0,
            slice_cache: fdm_preview::PreviewCache::default(),
            fab_worker: FabWorker::start(),
            active_sla_stack: None,
            sla_slicing_in_progress: false,
            sla_slice_gen: 0,
            sla_slice_cache: HashMap::new(),
            sla_worker: SlaWorker::start(),
            step_rx: None,
            step_gen: 0,
            step_loading_in_progress: false,
            dfm_export_rx: None,
            last_dfm_export_path: None,
            mold: MoldStageState::default(),
            cnc: CncStageState::default(),
            sla: SlaStageState::default(),
            phase4: process_prep::Phase4PrepState::default(),
            phase5: deliverables::Phase5DeliverablesState::default(),
            phase7: phase7::Phase7State::default(),
            phase8: phase8::Phase8State::default(),
            phase9: phase9::Phase9State::default(),
            last_interference_parts: std::collections::BTreeSet::new(),
            last_dcad_summary: String::new(),
            repair_feedback: Default::default(),
            show_repair_errors: false,
            repair_markers: None,
            repair_development: repair::kernel::Development::discover(),
            repair_kernel_status: String::new(),
            last_delivery: None,
            printer_profile: PrinterProfile::BambuX1C,
            printer_job: PrinterJobState::default(),
            optimizer_result: None,
            pending_camera_focus_part: None,
            hub_projects: session::HubProjects::new(projects),
            discovered_cad_files: cads,
            active_project_dir: None,
            chat: vec![ChatMessage {
                from_user: false,
                speaker: Some(rt_name.to_string()),
                text: format!("{rt_name} 助手已就绪（连续会话 + 自动读屏）。可直接问工程/UX 问题、点「⌖ 选区提问」圈选屏幕任意区域，或点右上角 ⚙ 切换 Codex / AGY / Octos。"),
            }],
            receipts: Vec::new(),
            octos_bridge: OctosBridge::start(),
            codex_bridge,
            agent_profile,
            agent_probes: AgentProbeManager::default(),
            pending_codex_tools: Vec::new(),
            pending_studio_directives: Vec::new(),
            codex_stream_idx: None,
            codex_stream_started: false,
            cam_yaw: -0.58,
            cam_pitch: 0.38,
            cam_distance: 6.35,
            cam_pan_x: 0.0,
            cam_pan_y: 0.05,
            section: Default::default(),
            orthographic: false,
            snap_peel_once: true,
            status_toast: String::new(),
            hub_status: String::new(),
            hub_status_is_err: false,
        };
        st.apply_cli_args();
        st
    }

    pub(crate) fn unit_budget_label(&self) -> String {
        if self.graph.is_none() || self.tco_cache.unpriced > 0 {
            return "待估".into();
        }
        format!("¥{}", format_cny(self.tco_cache.active_unit_tco_cny))
    }

    pub(crate) fn tooling_budget_label(&self) -> String {
        if self.graph.is_none() || self.tco_cache.unpriced > 0 {
            return "待估".into();
        }
        format_wan(self.tco_cache.active_tooling_cny)
    }

    pub(crate) fn engine_error_text(&self) -> &str {
        &self.workspace.engine_error
    }

    pub fn refresh_tco(&mut self) {
        if let Some(g) = &mut self.graph {
            if g.batch_qty != self.batch_qty {
                for part in &mut g.parts {
                    part.refresh_recommendation(self.batch_qty);
                }
            }
        }
        self.drop_obsolete_proofs();
        self.refresh_print_prices();
        self.refresh_powder();
        self.refresh_fill_prices();
        if let Some(g) = &mut self.graph {
            g.batch_qty = self.batch_qty;
            g.recompute_rollup();
            self.tco_cache = g.compute_tco_analysis(self.strategy,crate::model::eligibility::AssignmentRules{
                pool:&self.brief.intent.pool,pinned:&self.advisor_goal.locked_part_ids,
            });
            self.tco_cache.target_budget_cny=self.advisor_goal.budget_cap_cny;
        }
        self.refresh_load_status();
        if !self.engineering.explorer.revision.is_empty() && self.engineering.explorer.revision!=self.engineering_fingerprint(){
            self.engineering.explorer=Default::default();
        }
        self.sync_optimizer_stress();
        self.refresh_v3_analyses();
        self.recompute_dirty_and_stale();
    }

    /// Recompute ALL v3.0 geometry-driven engineering models (`LD-20`..`LD-24`) strictly from
    /// the loaded `AssemblyGraph` & active `PartNode` — zero hardcoding, zero stale truth!
    pub fn refresh_v3_analyses(&mut self) {
        let Some(g) = &self.graph else {
            return;
        };
        self.advisor_goal.first_batch = self.batch_qty;
        self.advisor_goal.load_kg = self.fea_load_kg;
        self.advisor_result = compute_process_advisor(g, &self.advisor_goal);

        let hero_part = g
            .part_by_id(&self.selected_part_id)
            .or_else(|| g.parts.iter().find(|p| !p.is_purchased()))
            .or_else(|| g.parts.first());
        if let Some(p) = hero_part {
            let prev_idx = self.wall_sizing.selected_idx;
            let mut ws = wall_options_pending(
                p,
                self.advisor_goal.load_kg,
                self.advisor_goal.target_safety,
                self.load_case(&p.part_id).max_deflection_mm as f32,
            );
            ws.selected_idx = prev_idx.min(ws.options.len().saturating_sub(1));
            if self.wall_checked() {
                // Undo or reselect can make a prior solved revision current again.
                if let Some((revision,_,cached)) = &self.engineering.wall {
                    if self.wall_sizing.revision!=*revision {
                        self.wall_sizing=cached.clone();
                    }
                }
                self.wall_sizing.applied=self.has_physical_wall(&p.part_id);
            } else {
                ws.applied=self.has_physical_wall(&p.part_id);
                self.wall_sizing = ws;
            }
        }

        // Preserve user-dropped 3D spatial comment pins while keeping detected datums synchronized
        let prev_pins = self.datum_lock.pins.clone();
        let prev_pin_mode = self.datum_lock.pin_mode_active;
        let prev_explode = self.datum_lock.explode_check;
        let mut dl = datums_from_report(self.current_report("datum_lock_and_offset"),&self.workspace.part_map);
        dl.brush=self.datum_lock.brush;
        dl.pins = prev_pins;
        dl.pin_mode_active = prev_pin_mode;
        dl.explode_check = prev_explode;
        self.datum_lock = dl;

        let try_snap = self.physical_fit.try_snap_active;
        let try_sweep = self.physical_fit.try_sweep_active;
        let fit_playing = self.physical_fit.playing;
        let fit_phase = self.physical_fit.phase_t;
        let mut fit = fit_reports(self.current_report("assembly_verify_deformed_fit"),
            self.current_report("assembly_monte_carlo_yield"),self.current_report("assembly_simulate_contact_fit"),&self.workspace.part_map,self.physical_fit.display,&self.selected_part_id);
        fit.snap_mode=self.physical_fit.snap_mode && fit.snap.is_some();
        fit.try_snap_active = try_snap && fit.snap_mode;
        fit.try_sweep_active = try_sweep;
        fit.playing = fit_playing;
        fit.scrubbed=self.physical_fit.scrubbed && fit.frames>1;
        if fit_playing || try_snap || try_sweep || fit.scrubbed {
            fit.phase_t = fit_phase;
        }
        // Offer the side profile on first inspection. Preserve any camera
        // adjustment made while the calculation was running or afterwards.
        if self.adapt_sub_tab==AdaptSubTab::PhysicalFit && self.top_stage==TopStage::Adapt
            && self.physical_fit.snap.is_none() && self.cam_yaw== -0.55 && self.cam_pitch==0.35
            && self.cam_distance==6.25{
            if let Some(s)=&fit.snap{
                let free=(0..3).find(|&i|s.stroke_axis[i]==0. && s.flex_axis[i]==0.);
                (self.cam_yaw,self.cam_pitch)=match free{
                    Some(0)=>(1.55,0.04),
                    Some(2)=>(0.,1.52),
                    _=>(0.,0.04),
                };
                self.cam_distance=7.45;
            }
        }
        self.physical_fit = fit;

        // Project selected part (or selected Ship bucket hero part) to live Paper-Style ISO 2D Blueprint
        let draw_part = if self.top_stage == TopStage::Ship {
            let buckets = self.ship_display_buckets();
            let target_bucket = buckets.get(self.selected_ship_bucket);
            if let Some(b) = target_bucket {
                let is_sm = b.label.starts_with("钣金");
                let is_vc = b.label.starts_with("硅胶");
                let matches = |p: &PartNode| -> bool {
                    if is_sm {
                        self.phase4
                            .specialty_assignments
                            .get(&p.part_id)
                            .is_some_and(|s| s.process == "sheet_metal")
                    } else if is_vc {
                        self.phase4
                            .specialty_assignments
                            .get(&p.part_id)
                            .is_some_and(|s| s.process != "sheet_metal")
                    } else {
                        p.assigned_process == b.process
                            && !self.phase4.specialty_assignments.contains_key(&p.part_id)
                    }
                };
                g.part_by_id(&self.selected_part_id)
                    .filter(|p| matches(p))
                    .or_else(|| g.parts.iter().find(|p| matches(p)))
                    .or(hero_part)
            } else {
                hero_part
            }
        } else {
            hero_part
        };
        if draw_part.is_none_or(|p|p.part_id!=self.active_drawing.part_id){self.guide_page=0;}
        let prior_operation = self.active_drawing.operation.take()
            .filter(|_|self.ship_view_mode==ShipViewMode::AssemblyGuide && self.top_stage==TopStage::Ship
                && draw_part.is_some_and(|p|p.part_id==self.active_drawing.part_id));
        self.active_drawing=IsoDrawingData::default();
        if let Some(dp) = draw_part {
            self.active_drawing = project_part_to_iso_drawing(
                &g.assembly_name,
                dp,
                &self.datum_lock.datums,
                self.batch_qty,
                self.physical_fit.yield_label(),
            );
            if let Some(spec) = self.phase4.specialty_assignments.get(&dp.part_id) {
                self.active_drawing.material_spec = spec.material_label.clone();
                if let Some(first_note) = self.active_drawing.tech_notes.first_mut() {
                    *first_note = format!("{} · 单位 mm", spec.process_label);
                }
            } else {
                self.active_drawing.material_spec = self.material_for(dp.assigned_process);
            }
            let rev=self.engineering_fingerprint();
            let position=g.parts.iter().position(|p|p.part_id==dp.part_id).unwrap_or(0)+1;
            self.active_drawing.operation=prior_operation.filter(|page|page.revision==rev);
            let proc_tag = self
                .phase4
                .specialty_assignments
                .get(&dp.part_id)
                .map(|s| s.process_label.as_str())
                .unwrap_or_else(|| dp.assigned_process.short_tag());
            self.active_drawing.drawing_code=format!("{proc_tag}-{position:03}-{}",rev.get(..8).unwrap_or(""));
            self.active_drawing.engine_id=self.workspace.part_map.get(&dp.part_id).cloned().unwrap_or_else(||dp.part_id.clone());
            if let Some(parent)=dp.parent_id.as_ref().filter(|id|*id!=&dp.part_id && g.part_by_id(id).is_some()){
                self.active_drawing.assembly_steps.push((format!("上级零件 · {parent}"),
                    format!("按导入的装配关系核对 {parent} 与 {} 的相对位置",dp.part_id)));
            }
            if let Some(r)=self.current_report("datum_lock_and_offset").cloned() {
                if let Some(id)=self.workspace.part_map.get(&dp.part_id) {
                    for link in r["cross_process_offsets"].as_array().into_iter().flatten() {
                        let (Some(a),Some(b))=(link["part_a"].as_str(),link["part_b"].as_str()) else{continue;};
                        if a!=id && b!=id{continue;}
                        if a==b{
                            self.active_drawing.assembly_steps.push(("复核本件制造余量".into(),
                                format!("{} · 建议 {:+.3} mm，待复测",link["mating_kind"].as_str().unwrap_or(""),
                                    link["unilateral_offset_mm"].as_f64().unwrap_or_default())));
                            continue;
                        }
                        self.active_drawing.assembly_steps.push((format!("核对接合面 · {a} / {b}"),
                            format!("间隙 {:.3} mm · 建议让位 {:+.3} mm，待复测",
                            link["nominal_gap_mm"].as_f64().unwrap_or_default(),
                            link["unilateral_offset_mm"].as_f64().unwrap_or_default())));
                    }
                }
            }
        }
    }

    // =========================================================================
    // v3.0 Interactive Engineering Actions (LD-20..LD-24)
    // =========================================================================

    pub fn cycle_advisor_scenario(&mut self) {
        self.push_undo_snapshot();
        self.advisor_goal.scenario = self.advisor_goal.scenario.next_cycle();
        self.change_load(self.advisor_goal.scenario.default_load_kg());
        self.refresh_tco();
        self.push_receipt(format!(
            "✓ 工况模板切换：{}（{} kg）",
            self.advisor_goal.scenario.label(),
            self.advisor_goal.load_kg
        ));
    }

    pub fn cycle_advisor_surface(&mut self) {
        self.push_undo_snapshot();
        self.advisor_goal.surface_grade = self.advisor_goal.surface_grade.next_cycle();
        self.refresh_tco();
        self.push_receipt(format!(
            "✓ 外观等级切换：{}",
            self.advisor_goal.surface_grade.label()
        ));
    }

    pub fn set_ship_view_mode(&mut self, mode: ShipViewMode) {
        self.view_virtual_layer(false);
        self.active_drawing.operation=None;
        self.ship_view_mode = mode;
        self.refresh_v3_analyses();
        self.push_receipt(format!("✓ 交付审验视图切换：{}", mode.label()));
    }

    /// Process ledger buckets for `4 Ship` (left list & BOM table), separating committed
    /// Phase 4 specialty assignments (`钣金折弯` / `硅胶复模`) cleanly from fallback CNC/Mold buckets.
    pub fn ship_display_buckets(&self) -> Vec<crate::v3_engine::ProcessLedgerBucket> {
        let mut buckets = self.advisor_result.buckets.clone();
        if self.phase4.specialty_assignments.is_empty() {
            return buckets;
        }
        let Some(g) = &self.graph else {
            return buckets;
        };
        let batch = self.batch_qty.max(1) as f64;
        let total_unit = self.tco_cache.active_unit_tco_cny.max(0.01);

        let mut sm_cnt = 0usize;
        let mut sm_unit = 0.0f64;
        let mut sm_tool = 0.0f64;
        let mut vc_cnt = 0usize;
        let mut vc_unit = 0.0f64;
        let mut vc_tool = 0.0f64;

        for (pid, spec) in &self.phase4.specialty_assignments {
            let Some(p) = g.part_by_id(pid) else {
                continue;
            };
            let combined = g
                .units
                .iter()
                .any(|u| u.unit_id == p.unit_id && u.locked_indivisible && u.part_ids.len() > 1);
            let (base_cost, base_tool) = p.price_at(p.assigned_process, batch, combined);
            if let Some(b) = buckets.iter_mut().find(|b| b.process == p.assigned_process) {
                b.part_count = b.part_count.saturating_sub(1);
                b.unit_cost_cny = (b.unit_cost_cny - base_cost).max(0.0);
                b.tooling_cost_cny = (b.tooling_cost_cny - base_tool).max(0.0);
            }
            if spec.process == "sheet_metal" {
                sm_cnt += 1;
                sm_unit += spec.unit_cost_cny;
                sm_tool += spec.tooling_cost_cny;
            } else {
                vc_cnt += 1;
                vc_unit += spec.unit_cost_cny;
                vc_tool += spec.tooling_cost_cny;
            }
        }
        if sm_cnt > 0 {
            buckets.push(crate::v3_engine::ProcessLedgerBucket {
                process: ProcessKind::Cnc,
                label: "钣金折弯 · DXF".into(),
                part_count: sm_cnt,
                share_pct: ((sm_unit / total_unit) * 100.0).round().clamp(0.0, 100.0) as u8,
                unit_cost_cny: (sm_unit * 100.0).round() / 100.0,
                tooling_cost_cny: (sm_tool * 100.0).round() / 100.0,
                file_format_hint: "激光展开图 .dxf + 折弯表 + PEM 清单".into(),
            });
        }
        if vc_cnt > 0 {
            buckets.push(crate::v3_engine::ProcessLedgerBucket {
                process: ProcessKind::Mold,
                label: "硅胶复模 · PU".into(),
                part_count: vc_cnt,
                share_pct: ((vc_unit / total_unit) * 100.0).round().clamp(0.0, 100.0) as u8,
                unit_cost_cny: (vc_unit * 100.0).round() / 100.0,
                tooling_cost_cny: (vc_tool * 100.0).round() / 100.0,
                file_format_hint: "母模 STEP/STL + 硅胶模浇注工艺单".into(),
            });
        }
        for b in &mut buckets {
            b.unit_cost_cny = (b.unit_cost_cny * 100.0).round() / 100.0;
            b.share_pct = ((b.unit_cost_cny / total_unit) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8;
        }
        buckets
    }

    pub fn select_ship_bucket(&mut self, bucket_idx: usize) {
        let buckets = self.ship_display_buckets();
        let Some(bucket) = buckets.get(bucket_idx).filter(|b| b.part_count > 0).cloned() else {
            return;
        };
        let is_sm = bucket.label.starts_with("钣金");
        let is_vc = bucket.label.starts_with("硅胶");
        if let Some(g) = &self.graph {
            let parts = g
                .parts
                .iter()
                .filter(|p| {
                    if is_sm {
                        self.phase4
                            .specialty_assignments
                            .get(&p.part_id)
                            .is_some_and(|s| s.process == "sheet_metal")
                    } else if is_vc {
                        self.phase4
                            .specialty_assignments
                            .get(&p.part_id)
                            .is_some_and(|s| s.process != "sheet_metal")
                    } else {
                        p.assigned_process == bucket.process
                            && !self.phase4.specialty_assignments.contains_key(&p.part_id)
                    }
                })
                .collect::<Vec<_>>();
            if parts.is_empty() {
                return;
            }
            let idx = if bucket_idx == self.selected_ship_bucket {
                parts
                    .iter()
                    .position(|p| p.part_id == self.active_drawing.part_id)
                    .map_or(0, |i| (i + 1) % parts.len())
            } else {
                0
            };
            self.selected_part_id = parts[idx].part_id.clone();
            self.expanded_unit_id = parts[idx].unit_id.clone();
        }
        self.selected_ship_bucket = bucket_idx;
        self.restore_controls();
        self.refresh_v3_analyses();
        self.push_receipt(format!(
            "✓ 2D 工程图聚焦：{}（{} · {}）",
            self.active_drawing.part_name, bucket.label, self.active_drawing.drawing_code
        ));
    }

    pub fn toggle_sls_nesting(&mut self) {
        self.sls.show_nesting = !self.sls.show_nesting;
        self.poll_powder();
        self.push_receipt(if self.sls.show_nesting {
            "✓ 已显示 3D 粉末床多件自承托拼盘"
        } else {
            "已切回单件粉床特写"
        });
    }

    pub fn toggle_sls_laser(&mut self) {
        self.sls.show_laser = !self.sls.show_laser;
    }

    pub(super) fn change_load(&mut self, kg: f32) {
        if self.fea_load_kg == kg { return; }
        self.fea_load_kg = kg;
        self.invalidate_manufacturing();
    }

    pub(super) fn change_safety(&mut self,target:f32) {
        if self.advisor_goal.target_safety!=target {
            self.advisor_goal.target_safety=target;
            self.invalidate_manufacturing();
        }
    }

    fn invalidate_manufacturing(&mut self) {
        if let Some(g) = &mut self.graph {
            for p in &mut g.parts {
                if !p.is_purchased() && p.decision_state == DecisionState::Committed {
                    p.decision_state = DecisionState::Exploring;
                    p.refresh_colors();
                }
            }
        }
    }

    pub fn set_fea_load_kg(&mut self, load_kg: f32) {
        if !load_kg.is_finite(){return;}
        if self.fea_load_kg!=load_kg.clamp(0.01,20.0) {self.push_undo_snapshot();}
        self.change_load(load_kg.clamp(0.01, 20.0));
        if let Some(g) = &mut self.graph {
            g.color_mode = ColorCodeMode::StressHeatmap;
        }
        self.refresh_tco();
        self.request_stress();
        if self.top_stage==TopStage::Adapt && self.adapt_sub_tab==AdaptSubTab::WallSizing {self.request_wall();}

    }

    pub fn inspect_hardware(&mut self,part:&str){
        self.enter_import_stage();
        self.set_color_mode(ColorCodeMode::Process);
        self.set_panel(brief::Panel::Goals);
        self.zoom_to(3,part);
        self.push_receipt(format!("{part} · 核对采购规格或改为自制"));
    }

    /// Prefer real purchases, then the smallest measured custom member.
    /// A size hint can focus a part but cannot change its sourcing.
    fn small_part_target(g: &AssemblyGraph) -> Option<&PartNode> {
        g.parts.iter().min_by(|a, b| {
            let volume = |p: &PartNode| {
                if p.metrics.printable_solid() {
                    p.metrics.volume_cm3
                } else {
                    f64::INFINITY
                }
            };
            b.is_purchased()
                .cmp(&a.is_purchased())
                .then_with(|| volume(a).total_cmp(&volume(b)))
        })
    }

    pub fn small_part_label(&self) -> &'static str {
        match self.graph.as_ref().and_then(Self::small_part_target) {
            Some(p) if p.is_purchased() => "查看最小外购件",
            Some(p) if p.metrics.printable_solid() => "查看最小件",
            _ => "查看装配树",
        }
    }

    pub fn focus_small_part(&mut self) {
        if let Some(p) = self
            .graph
            .as_ref()
            .and_then(Self::small_part_target)
            .filter(|p| p.metrics.printable_solid())
        {
            let id = p.part_id.clone();
            if p.is_purchased() || p.metrics.is_tiny_hardware {
                self.inspect_hardware(&id);
            } else {
                self.enter_import_stage();
                self.set_color_mode(ColorCodeMode::Process);
                self.set_panel(brief::Panel::Assets);
                self.zoom_to(3, &id);
                self.push_receipt(format!("{id} · 已定位体积最小的实体"));
            }
            return;
        }
        self.set_color_mode(ColorCodeMode::Process);
        self.set_panel(brief::Panel::Assets);
        self.push_receipt("暂无可比较体积的实体，已打开装配树");
    }

    pub fn small_part_id(&self) -> Option<String> {
        Self::small_part_target(self.graph.as_ref()?).map(|p| p.part_id.clone())
    }

    /// Pick the main hero part for a manufacturing unit:
    /// 1. Keep `self.selected_part_id` if it already belongs to `unit_id`.
    /// 2. Otherwise choose the unit's largest non-tiny part by bounding-box volume.
    /// 3. Fallback to the first part in `unit_id`.
    pub fn hero_part_for_unit(&self, unit_id: &str) -> Option<(String, ProcessKind)> {
        let g = self.graph.as_ref()?;
        if !self.selected_part_id.is_empty() {
            if let Some(cur) = g.part_by_id(&self.selected_part_id) {
                if cur.unit_id == unit_id {
                    return Some((cur.part_id.clone(), cur.assigned_process));
                }
            }
        }
        let bbox_vol = |p: &PartNode| -> f64 {
            let s = p.metrics.bbox_size_mm;
            (s[0] as f64) * (s[1] as f64) * (s[2] as f64)
        };
        g.parts
            .iter()
            .filter(|p| p.unit_id == unit_id && !p.is_purchased())
            .max_by(|a, b| {
                bbox_vol(a)
                    .partial_cmp(&bbox_vol(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .or_else(|| g.parts.iter().find(|p| p.unit_id == unit_id))
            .map(|p| (p.part_id.clone(), p.assigned_process))
    }

    /// Fallback part selector ONLY used when `self.selected_part_id` is empty or invalid.
    fn find_best_part_for_process(&self, proc: AdaptProcess) -> Option<String> {
        let g = self.graph.as_ref()?;
        let target_kind = proc.to_process_kind();
        g.parts
            .iter()
            .find(|p| p.assigned_process == target_kind && !p.is_purchased())
            .or_else(|| g.parts.iter().find(|p| !p.is_purchased()))
            .or_else(|| g.parts.first())
            .map(|p| p.part_id.clone())
    }

    // =========================================================================
    // ADR-18 Realigned 4-Stage Navigation (`1 Import` / `2 Allocate` / `3 Adapt` / `4 Ship`)
    // =========================================================================

    pub fn enter_import_stage(&mut self) {
        self.brief.inspection=None;
        self.cancel_in_flight_slice();
        self.stop_all_playback();
        self.screen = ScreenMode::Workspace;
        self.top_stage = TopStage::Import;
        if let Some(g) = &mut self.graph {
            if g.color_mode == ColorCodeMode::CostHeatmap {
                g.color_mode = ColorCodeMode::Process;
            }
        }
        self.cam_yaw = -0.58;
        self.cam_pitch = 0.38;
        self.cam_distance = 6.35;
        self.cam_pan_x = 0.0;
        self.cam_pan_y = 0.05;
        self.snap_peel_once = false;
    }

    pub fn enter_allocate_stage(&mut self) {
        self.brief.inspection=None;
        self.cancel_in_flight_slice();
        self.stop_all_playback();
        self.screen = ScreenMode::Workspace;
        self.top_stage = TopStage::Allocate;
        self.refresh_tco();
        self.cam_yaw = -0.58;
        self.cam_pitch = 0.38;
        self.cam_distance = 6.45;
        self.cam_pan_x = 0.0;
        self.cam_pan_y = 0.04;
        self.snap_peel_once = false;
        self.push_receipt(format!(
            "✓ 已按 {} 台批量重算整机 TCO：单台 {}",
            self.batch_qty,
            self.unit_budget_label()
        ));
    }

    pub fn set_global_batch(&mut self, qty: u32) {
        let qty=qty.clamp(1,50_000);
        if self.batch_qty==qty{return;}
        self.push_undo_snapshot();
        self.batch_qty = qty;
        self.advisor_goal.scale_batch=self.advisor_goal.scale_batch.max(qty);
        self.refresh_tco();
        self.push_receipt(format!(
            "✓ 批量切换至 {} 台 · 单台 {} · 开模 {}",
            self.batch_qty,
            self.unit_budget_label(),
            self.tooling_budget_label()
        ));
        self.save_ui_prefs_only();
    }

    pub fn adapt_assigned_part(&mut self){
        let Some(graph)=&self.graph else{return;};
        if let Some(id)=self.active_part().filter(|p|p.is_purchased()).map(|p|p.part_id.clone()){
            self.open_part_process(&id, None);
            return
        }
        let part=self.active_part()
            .or_else(||graph.parts.iter().filter(|p|!p.is_purchased())
                .max_by(|a,b|a.active_unit_cost().total_cmp(&b.active_unit_cost())));
        let Some(p)=part else{self.push_receipt("没有可改模的自制件");return;};
        let (id,proc)=(p.part_id.clone(),AdaptProcess::from_process_kind(p.assigned_process));
        self.enter_adapt_process(proc,Some(&id));
    }

    pub fn apply_global_strategy(&mut self, strat: GlobalStrategy) {
        let Some(mut graph)=self.graph.clone() else {return;};
        let rules=self.assignment_rules();
        if let Err(e)=graph.strategy_plan(strat,rules).and_then(|plan|graph.apply_plan(&plan,rules)){
            self.push_receipt(e);return;
        }
        self.push_undo_snapshot();
        self.strategy=strat;
        self.graph=Some(graph);
        self.refresh_tco();
        self.push_receipt(format!(
            "✓ 已应用「{}」· 单台 {}",
            strat.label(),
            self.unit_budget_label()
        ));
    }

    /// Cycle an individual Pareto unit's manufacturing process in place (`2 Allocate` inline button).
    pub fn cycle_pareto_unit_process(&mut self, pareto_rank: usize) {
        let target_uid = {
            let Some(g) = &self.graph else {
                return;
            };
            g.units_sorted_by_cost()
                .get(pareto_rank)
                .map(|(_, u, _)| u.unit_id.clone())
        };
        if let Some(uid)=target_uid {self.cycle_unit_process(&uid);}
    }

    pub fn cycle_unit_process(&mut self,uid:&str){
        let Some(u)=self.graph.as_ref().and_then(|g|g.units.iter().find(|u|u.unit_id==uid)) else {return;};
        let Some(next) = self.next_unit_process(u) else { return };
        let Some(id)=u.part_ids.first().cloned() else{return;};
        let label=u.display_name.clone();
        if self.assign(&id,next,DecisionState::Exploring,true).is_some(){
            self.push_receipt(format!("单元「{label}」试换工艺 → {}",next.display_label()));
        }
    }

    fn assign(&mut self,id:&str,process:ProcessKind,decision:DecisionState,whole:bool)->Option<usize>{
        let mut graph=self.graph.clone()?;
        let count=match graph.assign_member(id,process,decision,whole,self.assignment_rules()) {
            Ok(count)=>count,
            Err(e)=>{self.push_receipt(e);return None;}
        };
        self.push_undo_snapshot();
        self.graph=Some(graph);
        self.refresh_tco();
        Some(count)
    }

    pub fn enter_ship_stage(&mut self) {
        self.brief.inspection=None;
        // Finish the active preview so Ship can compare its exact toolpath
        // with the engine's fresh slice. Stop other preview work.
        if !self.slicing_in_progress() {
            self.cancel_in_flight_slice();
        }
        self.stop_all_playback();
        self.screen = ScreenMode::Workspace;
        self.top_stage = TopStage::Ship;
        let display_buckets = self.ship_display_buckets();
        self.selected_ship_bucket = self
            .active_part()
            .and_then(|p| {
                if let Some(spec) = self.phase4.specialty_assignments.get(&p.part_id) {
                    let prefix = if spec.process == "sheet_metal" { "钣金" } else { "硅胶" };
                    display_buckets
                        .iter()
                        .position(|b| b.label.starts_with(prefix) && b.part_count > 0)
                } else {
                    display_buckets
                        .iter()
                        .position(|b| b.process == p.assigned_process && b.part_count > 0)
                }
            })
            .or_else(|| display_buckets.iter().position(|b| b.part_count > 0))
            .unwrap_or(0);
        if self.current_report("datum_lock_and_offset").is_none(){self.request_datums();}
        if self.current_report("assembly_verify_deformed_fit").is_none(){self.request_fit();}
        self.refresh_v3_analyses();
        self.cam_yaw = -0.58;
        self.cam_pitch = 0.38;
        self.cam_distance = 7.45;
        self.cam_pan_x = 0.0;
        self.cam_pan_y = 0.05;

    }

    // ---- ADR-19 / LD-19 v2.2 Cooling, Warpage, Ejector & 50-Resin Controls ----

    pub fn set_mold_sub_mode(&mut self, sub: MoldSubMode) {
        self.stop_all_playback();
        self.mold.sub_mode = sub;
        match sub {
            MoldSubMode::DfmMorph => {
                self.mold.phase_t = 0.72;
                self.cam_yaw = -0.56;
                self.cam_pitch = 0.38;
                self.cam_distance = 6.35;
                self.cam_pan_y = 0.36;
            }
            MoldSubMode::CoolingWarpage => {
                self.mold.phase_t = 0.72;
                self.cam_yaw = -0.56;
                self.cam_pitch = 0.36;
                self.cam_distance = 7.25;
                self.cam_pan_y = 0.44;
                self.push_receipt(format!(
                    "✓ 冷却翘曲舞台 · {} · {}",
                    self.mold.active_resin().short_tag,
                    self.mold.cooling_type.label()
                ));
                self.dispatch_mold_v22_mcp_sync();
            }
            MoldSubMode::Moldflow => {
                self.mold.phase_t = 0.5;
                self.cam_distance=4.65;
                self.cam_pitch=0.92;
                self.cam_pan_y=0.28;
            }
            MoldSubMode::Demold => {
                self.mold.phase_t = 0.68;
                self.cam_distance = 7.45;
                self.cam_pan_y = 0.56;
            }
        }
    }

    pub fn set_mold_material(&mut self, id_or_alias: &str) {
        self.stop_all_playback();
        let Some(index)=solid_ingest::resins::try_resin_index(id_or_alias) else{
            self.status_toast=format!("未知树脂 {id_or_alias}，材料未更改");
            self.push_receipt(self.status_toast.clone());
            return;
        };
        let spec=&resin_catalog_50()[index];
        if spec.id!=self.mold.material_id {
            self.push_undo_snapshot();
            self.mold.material_id = spec.id.to_string();
            self.mold_settings_changed();
        }
        self.push_receipt(format!(
            "✓ 塑料换料：{}（缩水 {:.2}% · 模温 {:.0}°C · ¥{:.1}/kg）",
            spec.short_tag, spec.shrink_flow_pct, spec.mold_temp_c, spec.cost_cny_per_kg
        ));
        self.dispatch_mold_v22_mcp_sync();
    }

    pub fn step_mold_material(&mut self, delta: isize) {
        let cat = resin_catalog_50();
        let cur = resin_index_by_id(&self.mold.material_id) as isize;
        let len = cat.len() as isize;
        let next = ((cur + delta).rem_euclid(len)) as usize;
        let id = cat[next].id;
        self.set_mold_material(id);
    }

    pub fn set_mold_cooling_type(&mut self, kind: CoolingChannelKind) {
        self.stop_all_playback();
        if kind!=self.mold.cooling_type {
            self.push_undo_snapshot();
            self.mold.cooling_type = kind;
            self.mold_settings_changed();
        }
        self.push_receipt(format!("✓ 冷却水路切至：{}", kind.label()));
        self.dispatch_mold_v22_mcp_sync();
    }

    pub fn set_mold_warpage_scale(&mut self, mode: WarpageDisplayMode) {
        self.stop_all_playback();
        self.mold.warpage_scale = mode;
        self.push_receipt(format!("✓ 翘曲视口切至：{}", mode.label()));
    }

    pub fn fix_ejector_pin_whitening(&mut self) {
        let next_dia = if self.mold.ejector_pin_dia_mm < 5.5 {
            6.0
        } else if self.mold.ejector_pin_dia_mm < 7.5 {
            8.0
        } else {
            4.0
        };
        self.push_undo_snapshot();
        self.mold.ejector_pin_dia_mm = next_dia;
        self.push_receipt(format!(
            "✓ 顶针直径已调整为 Ø{:.0} mm，实时重算顶出压应力与防顶白余量",
            next_dia
        ));
        self.mold_settings_changed();
        self.dispatch_mold_v22_mcp_sync();
    }

    pub fn select_part(&mut self, part_id: &str) {
        self.stop_all_playback();
        let mut toggle_peel = false;
        if let Some(g) = &mut self.graph {
            let is_peel_mode = g.view_mode == PeelViewMode::Peel;
            if let Some(p) = g.part_by_id_mut(part_id) {
                self.selected_part_id = p.part_id.clone();
                self.expanded_unit_id = p.unit_id.clone();
                if p.metrics.is_outer_cover && is_peel_mode {
                    p.peeled = !p.peeled;
                    toggle_peel = true;
                }
            }
        }
        self.restore_controls();
        if self.top_stage==TopStage::Ship {
            if let Some(idx)=self.active_part().and_then(|p|self.advisor_result.buckets.iter().position(|b|b.process==p.assigned_process)){
                self.selected_ship_bucket=idx;
                self.refresh_v3_analyses();
            }
        }
        if toggle_peel {
            self.snap_peel_once = false;
        }
    }

    pub fn toggle_active_unit_lock(&mut self) {
        let uid=if self.top_stage==TopStage::Adapt{
            let Some(p)=self.active_part()else{return};
            p.unit_id.clone()
        }else{self.expanded_unit_id.clone()};
        let Some(graph)=self.graph.as_ref() else{return;};
        let Some(unit)=graph.units.iter().find(|u|u.unit_id==uid) else {return;};
        if !unit.locked_indivisible && unit.part_ids.windows(2).any(|p|self.sls.grade(&p[0])!=self.sls.grade(&p[1])){
            self.push_receipt("该单元粉材不同，请先统一粉材");return;
        }
        if !unit.locked_indivisible && graph.mixed(unit){
            self.push_receipt("工艺不一致，请先为该单元选择统一工艺");return;
        }
        self.push_undo_snapshot();
        let Some(g) = &mut self.graph else {
            return;
        };
        let Some(u) = g.units.iter_mut().find(|u| u.unit_id == uid) else {
            return;
        };
        u.locked_indivisible = !u.locked_indivisible;
        let locked = u.locked_indivisible;
        let uname = u.display_name.clone();
        self.refresh_tco();
        let receipt = if locked {
            format!("✓ 已锁定「{uname}」为不可分整体")
        } else {
            format!("✓ 已解锁「{uname}」，允许拆分工艺")
        };
        self.push_receipt(receipt.clone());
        self.push_chat(false, receipt);
    }

    pub fn select_node_option(&mut self, proc: ProcessKind) {
        if proc != ProcessKind::StandardHardware
            && !self.process_availability().allows(AdaptProcess::from_process_kind(proc)) {
            return;
        }
        let pid=self.selected_part_id.clone();
        if self.assign(&pid,proc,DecisionState::Exploring,self.adapt_scope==AdaptScopeMode::IndivisibleUnit).is_none(){return;}
        if proc != ProcessKind::StandardHardware {
            self.enter_adapt_process(AdaptProcess::from_process_kind(proc), Some(&pid));
        }
    }

    pub fn commit_active_node(&mut self) {
        if self.adapt_sub_tab!=AdaptSubTab::ProcessSim {return;}
        // Browsing a trial must never confirm a purchase, change its role
        // or start a group review when the underlying rules refuse it.
        if self.comparing_processes() {
            self.push_receipt("请先返回工艺仿真复核所选方案");
            return;
        }
        let routes = self.process_availability();
        if let Some(reason) = self.study_warning(&routes) {
            self.push_receipt(reason);
            return;
        }
        if self.study_member().is_none() {
            self.push_receipt("请先选择零件");
            return;
        }
        if self.adapt_process==AdaptProcess::Mold && solid_domain::resins::thermal_family(&self.mold.material_id).is_none(){
            self.push_receipt("缺少注塑物性 · 请先改选材料");return
        }
        if self.adapt_process==AdaptProcess::Mold && self.mold.sub_mode==MoldSubMode::CoolingWarpage
            && !self.cooling_report().is_some_and(|r|r.passes()) {
            self.push_receipt("未通过冷却、翘曲与顶出复核，无法确认");return;
        }
        let pid=self.selected_part_id.clone();
        let target = self.adapt_process.to_process_kind();
        if target==ProcessKind::Fdm{
            if self.slicing_in_progress(){self.push_receipt("请等待当前切片完成");return;}
            let valid=self.active_part().and_then(|p|self.fdm_key(p).ok());
            if !self.current_fdm_slice() || valid!=self.active_fdm_key{
                self.dispatch_fdm_slice_for_active_part();
                if self.slicing_in_progress() {
                    self.push_receipt("已请求重新切片，请复核后再确认");
                }
                return;
            }
        }
        if target==ProcessKind::Mold && self.stale_mold_rate(&pid){
            self.push_receipt("请先在充模页选择浇口并重新核价");return;
        }
        if target==ProcessKind::Mold && self.mold.sub_mode==MoldSubMode::Moldflow && !self.flow_selected(){
            self.push_receipt("请先选择并核对当前浇口方案");return;
        }
        if target==ProcessKind::SlsMjf && !self.powder_ready() {
            self.push_receipt("拼盘、粉材与抽粉检查尚未通过，请先复核当前方案");return;
        }
        if target==ProcessKind::Sla{
            let key=self.active_part().and_then(|p|self.sla_key(p).ok());
            let Some(stack)=self.active_sla_stack.as_ref().filter(|s|s.part_id==pid && Some(&s.key)==key.as_ref()) else{
                self.push_receipt("当前 SLA 切片未完成或超出成形范围");return;
            };
            if stack.suction_cups_active>0{
                self.push_receipt("仍有未通气截面，请更改朝向、排液或抽壳设置");return;
            }
        }
        if matches!(target,ProcessKind::Mold|ProcessKind::Cnc){
            self.start_adaptation(target);
            return;
        }
        let whole=self.adapt_scope==AdaptScopeMode::IndivisibleUnit;
        if let Err(e)=self.review_prints(Some((&pid,target,whole))){
            self.push_receipt(format!("未确认 · {e}"));
        }
    }

    pub fn set_sla_printer_arch(&mut self, arch: SlaPrinterArch) {
        self.stop_all_playback();
        if self.sla.printer_arch!=arch{
            self.push_undo_snapshot();
            self.sla.printer_arch = arch;
            self.process_settings_changed(ProcessKind::Sla);
        }
        self.sla.sub_beat_t = match arch {
            SlaPrinterArch::BottomUpMsla => 0.42, // UV tile exposure peak
            SlaPrinterArch::TopDownLaser => 0.68, // Mid-layer 355 nm laser hatch scan
        };
        match arch {
            SlaPrinterArch::BottomUpMsla => {
                self.cam_yaw = -0.56;
                self.cam_pitch = 0.30;
                self.cam_distance = 7.65;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.72;
                self.push_receipt("✓ 已切至桌面倒挂 MSLA (405nm 瓦片曝光+四拍剥离)");
            }
            SlaPrinterArch::TopDownLaser => {
                self.cam_yaw = -0.58;
                self.cam_pitch = 0.34;
                self.cam_distance = 8.10;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.35;
                self.push_receipt("✓ 已切至工业激光 SLA (刮刀铺液+355nm 振镜逐笔扫描)");
            }
        }
        self.dispatch_sla_slice_for_active_part();
    }

    pub fn push_chat(&mut self, from_user: bool, text: String) {
        if self.graph.is_some() || self.active_project_dir.is_some() {
            self.workspace.pending_chat.push(solid_domain::ChatHistoryTurn {
                turn_id: 0,
                timestamp_unix: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs(),
                role: if from_user { "user" } else { "assistant" }.into(),
                content: text.clone(),
            });
        }
        let speaker = (!from_user).then(|| self.codex_bridge.active_runtime_name().to_string());
        if !from_user {
            if let Some(idx) = self.codex_stream_idx {
                if idx < self.chat.len() {
                    self.chat.insert(idx, ChatMessage { from_user, speaker, text });
                    self.codex_stream_idx = Some(idx + 1);
                    if self.chat.len() > 24 {
                        let drain = self.chat.len() - 24;
                        self.chat.drain(0..drain);
                        self.codex_stream_idx = self.codex_stream_idx.and_then(|i| i.checked_sub(drain));
                    }
                    self.save_chat_history_only();
                    return;
                }
            }
        }
        self.chat.push(ChatMessage { from_user, speaker, text });
        if self.chat.len() > 24 {
            let drain = self.chat.len() - 24;
            self.chat.drain(0..drain);
            if let Some(idx) = self.codex_stream_idx {
                self.codex_stream_idx = idx.checked_sub(drain);
            }
        }
        self.save_chat_history_only();
    }

    pub fn begin_codex_stream_reply(&mut self, placeholder: &str) {
        let rt_name = self.codex_bridge.active_runtime_name().to_string();
        self.chat.push(ChatMessage {
            from_user: false,
            speaker: Some(rt_name),
            text: placeholder.to_string(),
        });
        if self.chat.len() > 24 {
            let drain = self.chat.len() - 24;
            self.chat.drain(0..drain);
        }
        self.codex_stream_idx = Some(self.chat.len().saturating_sub(1));
        self.codex_stream_started = false;
    }

    pub fn set_codex_stream_placeholder(&mut self, status: &str) {
        if !self.codex_stream_started {
            if let Some(idx) = self.codex_stream_idx {
                if let Some(msg) = self.chat.get_mut(idx) {
                    msg.text = status.to_string();
                }
            }
        }
    }

    fn begin_next_codex_message(&mut self) {
        // When Codex emits a fresh agentMessage after a tool call, replace stale
        // interim narration cleanly instead of concatenating paragraphs together.
        if self.codex_stream_started {
            self.codex_stream_started = false;
        }
    }

    fn append_codex_stream_delta(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        let idx = match self.codex_stream_idx {
            Some(i) if i < self.chat.len() => i,
            _ => {
                self.begin_codex_stream_reply("");
                self.chat.len().saturating_sub(1)
            }
        };
        if let Some(msg) = self.chat.get_mut(idx) {
            if !self.codex_stream_started {
                msg.text.clear();
                self.codex_stream_started = true;
            }
            msg.text.push_str(delta);
        }
    }

    fn finish_codex_stream_reply(&mut self, final_text: Option<String>, error: Option<String>) {
        let rt_name = self.codex_bridge.active_runtime_name();
        let raw_content = match (final_text, error) {
            (Some(t), None) if !t.trim().is_empty() => t,
            (Some(t), Some(e)) if !t.trim().is_empty() => format!("{t}\n（提示：{e}）"),
            (_, Some(e)) => format!("{rt_name} 未能完成回复：{e}"),
            _ => {
                if let Some(idx) = self.codex_stream_idx {
                    if self.codex_stream_started {
                        self.chat
                            .get(idx)
                            .map(|m| m.text.clone())
                            .unwrap_or_else(|| "（本次回复已结束）".into())
                    } else {
                        "（本次回复已停止）".into()
                    }
                } else {
                    "（本次回复已结束）".into()
                }
            }
        };
        let content = if self.codex_bridge.runtime != AgentRuntime::Codex {
            let (cleaned, directives) = extract_studio_actions(&raw_content);
            if !directives.is_empty() {
                self.pending_studio_directives.extend(directives);
            }
            if cleaned.is_empty() {
                "已执行 Studio 界面动作。".to_string()
            } else {
                cleaned
            }
        } else {
            raw_content
        };
        if let Some(idx) = self.codex_stream_idx.take() {
            if let Some(msg) = self.chat.get_mut(idx) {
                msg.speaker = Some(rt_name.to_string());
                msg.text = content.clone();
            } else {
                self.chat.push(ChatMessage {
                    from_user: false,
                    speaker: Some(rt_name.to_string()),
                    text: content.clone(),
                });
            }
        } else {
            self.chat.push(ChatMessage {
                from_user: false,
                speaker: Some(rt_name.to_string()),
                text: content.clone(),
            });
        }
        self.codex_stream_started = false;
        if self.graph.is_some() || self.active_project_dir.is_some() {
            self.workspace.pending_chat.push(solid_domain::ChatHistoryTurn {
                turn_id: 0,
                timestamp_unix: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
                role: "assistant".into(),
                content,
            });
            self.save_chat_history_only();
        }
    }

    pub fn apply_agent_profile(&mut self, profile: AgentProfile) -> Result<(), String> {
        let prev_rt = self.agent_profile.runtime;
        profile.save()?;
        self.agent_profile = profile.clone();
        self.codex_bridge.apply_profile(&profile);
        self.codex_stream_idx = None;
        self.codex_stream_started = false;
        let rt_name = self.codex_bridge.active_runtime_name();
        let model_lbl = self.codex_bridge.active_model_label();
        let mode_lbl = self.codex_bridge.mode.badge_label();
        let prof_tag = if profile.runtime == AgentRuntime::Octos {
            format!(" ({})", self.codex_bridge.octos_profile)
        } else {
            String::new()
        };
        self.push_receipt(format!(
            "✓ 已切换 Agent：{rt_name}{prof_tag} · {model_lbl} · {mode_lbl}"
        ));
        if prev_rt != profile.runtime {
            self.push_chat(
                false,
                format!(
                    "已切换本地 Agent 为 **{rt_name}{prof_tag}**（模型：`{model_lbl}`，策略：`{mode_lbl}`）。可直接提问或驱动 Studio 界面。"
                ),
            );
        }
        Ok(())
    }

    pub fn live_context_summary(&self) -> String {
        let Some(g) = &self.graph else {
            return "当前位于通用项目大厅，尚未载入模型".to_string();
        };
        let active = self
            .active_part()
            .map(|p| {
                if !p.metrics.printable_solid() {
                    return format!("当前部件={}（待修复，体积和单价未确定）", p.display_name);
                }
                format!(
                    "当前部件={}({:.1}cm³,{})",
                    p.display_name,
                    p.metrics.volume_cm3,
                    p.assigned_process.display_label()
                )
            })
            .unwrap_or_default();
        format!(
            "模型={} | {}部件 | 批量={}台 | 单台TCO={} | 模费={} | 当前舞台={:?}/{:?} | {}",
            g.assembly_name,
            g.rollup.total_parts,
            self.batch_qty,
            self.unit_budget_label(),
            self.tooling_budget_label(),
            self.top_stage,
            self.adapt_process,
            active
        )
    }

    pub fn wait_for_pending_step_job(&mut self) {
        if !self.step_loading_in_progress {
            return;
        }
        match self.step_rx.as_ref().map(|rx| rx.recv()) {
            Some(Ok(ev)) => self.finish_step(ev),
            _ => self.step_disconnected(),
        }
    }

    pub fn poll_live_bridges(&mut self) -> bool {
        let mut changed = false;
        if self.poll_async_job() {
            changed = true;
        }
        // A terminated worker must not strand a launch request. The next
        // ordinary import must be independent of these arguments.
        match self.step_rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(ev)) => {
                self.finish_step(ev);
                changed = true;
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.step_disconnected();
                changed = true;
            }
            _ => {}
        }
        changed |= self.poll_zoom();
        changed |= self.poll_adaptation();
        changed |= self.poll_powder();
        changed |= self.poll_print_review();
        changed |= self.poll_comparison();
        changed |= self.poll_fill();
        changed |= self.poll_fdm_preview();
        changed |= self.poll_sla_preview();
        let events = self.octos_bridge.poll_events();
        if !events.is_empty() {
            changed = true;
            for ev in events {
                match ev {
                    BridgeEvent::McpStatus { connected, .. } => {
                        if connected { self.connect_model(); }
                        else { self.engine_disconnected(); }
                    }
                    BridgeEvent::McpToolDone {
                        request_id,
                        tool,
                        ok,
                        payload_text,
                        ..
                    } => {
                        let body = serde_json::from_str::<serde_json::Value>(&payload_text)
                            .unwrap_or_else(|_| serde_json::Value::String(payload_text.clone()));
                        if self.handle_project_reply(request_id, &tool, ok, &body) { continue; }
                        if self.handle_analysis(request_id,&tool,ok,&body){continue;}
                        if self.handle_delivery_reply(request_id, &tool, ok, &body) { continue; }
                    }
                    BridgeEvent::LlmReply { reply, .. } => {
                        self.push_chat(false, reply);
                    }
                }
            }
        }
        changed |= self.agent_probes.poll();
        let codex_events = self.codex_bridge.poll_events();
        if !codex_events.is_empty() {
            changed = true;
            let rt_name = self.codex_bridge.active_runtime_name();
            for ev in codex_events {
                match ev {
                    CodexEvent::Status { .. } | CodexEvent::TurnStarted { .. } => {}
                    CodexEvent::AgentMessageStarted { .. } => {
                        self.begin_next_codex_message();
                    }
                    CodexEvent::Activity { label, .. } => {
                        self.set_codex_stream_placeholder(&format!("{rt_name} · {label}"));
                    }
                    CodexEvent::Delta { text, .. } => {
                        self.append_codex_stream_delta(&text);
                    }
                    CodexEvent::ApprovalRequested { approval, .. } => {
                        self.push_receipt(format!("待确认权限 · {}", approval.summary));
                    }
                    CodexEvent::ToolCallRequested { request, .. } => {
                        self.set_codex_stream_placeholder(&format!(
                            "{rt_name} · 正在操控界面 ({})",
                            request.tool
                        ));
                        self.pending_codex_tools.push(request);
                    }
                    CodexEvent::TurnCompleted {
                        final_text, error, ..
                    } => {
                        self.finish_codex_stream_reply(final_text, error);
                    }
                }
            }
        }
        let requested=self.ensure_stress();
        let analyses=self.poll_analyses();
        let printing=self.poll_bay();
        let tel_dirty = self.poll_printer_telemetry();
        self.poll_delivery() || printing || requested || analyses || tel_dirty || changed
    }


}

fn is_urdf_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("urdf"))
}

fn is_stl_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("stl"))
}

fn is_directly_loadable_cad(p: &Path) -> bool {
    if p.is_dir() {return crate::cad_loader::source_digest(p).is_ok();}
    if !p.is_file() {return false;}
    if is_urdf_path(p) {
        urdf_is_loadable(p)
    } else {
        is_stl_path(p) || is_step_path(p) || p.extension().is_some_and(|e|e.eq_ignore_ascii_case("3mf"))
    }
}

/// Resolve a project only through its own verified source. Never substitute
/// another discovered document or an untracked file from the delivery folder.
pub fn resolve_project_assembly_source(
    proj_dir: &Path, stored_hint: Option<&Path>, discovered_cads: &[PathBuf],
) -> Option<PathBuf> {
    let source=stored_hint?;
    let request=migration::MissingSource::read(proj_dir,source)?;
    let direct=if source.is_absolute(){source.to_path_buf()}else{solid_domain::storage::checked_child(proj_dir,source).ok()?};
    let filename=source.file_name()?;
    let archived=proj_dir.join("01_brief").join(filename);
    let matches=|p:&Path|request.matches(p);
    if matches(&direct) { return Some(direct); }
    if !direct.exists(){
        if let Some(copy)=request.verified_archive(){return Some(copy);}
    }
    if matches(&archived) { return Some(archived); }
    let mut choices = discovered_cads.iter().filter(|p| p.file_name()==Some(filename) && matches(p));
    let resolved = choices.next()?.clone();
    if choices.next().is_some() { return None; }
    Some(resolved)
}

fn extract_first_number(s: &str) -> Option<f32> {
    let mut buf = String::new();
    let mut started = false;
    for ch in s.chars() {
        if ch.is_ascii_digit() || (started && ch == '.') {
            buf.push(ch);
            started = true;
        } else if ch == ',' && started {
            continue;
        } else if started {
            break;
        }
    }
    buf.parse().ok()
}

fn extract_last_number(s: &str) -> Option<f32> {
    let mut last: Option<f32> = None;
    let mut buf = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() || (!buf.is_empty() && ch == '.') {
            buf.push(ch);
        } else if ch == ',' && !buf.is_empty() {
            continue;
        } else if !buf.is_empty() {
            if let Ok(v) = buf.parse::<f32>() {
                last = Some(v);
            }
            buf.clear();
        }
    }
    if !buf.is_empty() {
        if let Ok(v) = buf.parse::<f32>() {
            last = Some(v);
        }
    }
    last
}

/// Extract the numeric value immediately BEFORE any unit suffix (e.g. `"200 台"` -> 200, `"1kg"` -> 1.0, `"1 万"` -> 1.0).
fn extract_number_before(s: &str, suffixes: &[&str]) -> Option<f32> {
    let low = s.to_ascii_lowercase();
    for suf in suffixes {
        if let Some(pos) = low.find(&suf.to_ascii_lowercase()) {
            let prefix = &s[..pos];
            // Only look within the immediate ~14 bytes before the suffix so unrelated earlier numbers aren't grabbed
            let start = prefix
                .char_indices()
                .rev()
                .nth(14)
                .map(|(i, _)| i)
                .unwrap_or(0);
            if let Some(v) = extract_last_number(&prefix[start..]) {
                return Some(v);
            }
        }
    }
    None
}

fn extract_number_near(s: &str, keywords: &[&str]) -> Option<f32> {
    let low = s.to_ascii_lowercase();
    for kw in keywords {
        if let Some(pos) = low.find(kw) {
            let after: String = s[pos + kw.len()..].chars().take(16).collect();
            if let Some(n) = extract_first_number(&after) {
                return Some(n);
            }
            let before_tail: String = s[..pos]
                .chars()
                .rev()
                .take(20)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            if let Some(n) = extract_last_number(&before_tail) {
                return Some(n);
            }
        }
    }
    None
}

/// P1-16 #5 Negation-safe & question-safe command detector:
/// Prevents destructive/dispatch actions (such as starting a print job) on negated sentences
/// like `"不要开始打印"`, `"别打印"`, `"don't print"`, `"cancel"`, or questions (`"吗"`, `"?"`, `"？"`).
pub fn is_negated_or_question_prompt(lower: &str) -> bool {
    if lower.contains("不许") || lower.contains("不可以") || lower.contains("不应") ||
        lower.contains("不执行") || lower.contains("不打") || lower.contains("不导") ||
        lower.contains("可以改") || lower.contains("要不要") || lower.contains("能不能") ||
        lower.contains("请勿") || lower.contains("不做") || lower.contains("禁止") ||
        lower.contains("no,") || lower.contains("don‘t") || lower.contains("no need") ||
        lower.starts_with("wouldn") || lower.starts_with("shouldn") || lower.contains("isn't") ||
        lower.contains("won't") || lower.contains("won’t") {return true;}
    if ["can ", "can’t ", "could ", "would ", "should ", "what ", "how ", "why ", "is ",
        "are ", "will ", "may ", "please don't ", "do i ", "do we "].iter()
        .any(|p| lower.trim_start().starts_with(p)) { return true; }
    let neg_tokens = [
        "不允许", "不准", "不可操作", "不能", "禁止", "不改", "不调", "不想", "无需", "勿",
        "能否", "是否", "可以吗", "怎样", "如何", "为什么", "请问", "不下发", "不得",
        "don’t", "can't ", "mustn't", "not ", "without ", "no changes", "no print",
        "不要",
        "别",
        "千万别",
        "不用",
        "不必",
        "取消",
        "先不",
        "别开始",
        "不要开始",
        "don't",
        "dont",
        "do not",
        "cancel",
        "never ",
        "not start",
        "stop print",
    ];
    if neg_tokens.iter().any(|tok| lower.contains(tok)) {
        return true;
    }
    lower.contains('?') || lower.contains('？') || lower.ends_with('吗') || lower.contains("吗 ")
}

#[cfg(test)]
#[path = "regression.rs"]
mod regression;

#[cfg(test)]
mod tests;
