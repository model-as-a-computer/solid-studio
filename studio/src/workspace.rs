//! Durable engineering state, separate from transient camera/animation state.
//! Only the engine publishes the active manifest. Undo and persistence use the
//! same value type, so a rejected save never changes the last saved revision.
use super::*;
use crate::cad_loader::{digest_bytes, file_digest, geometry_digest};
use crate::model::MoldSteel;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use solid_ingest::assembly::criteria::Profile;

fn default_lattice() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EngineeringUndoSnapshot {
    #[serde(default, skip_serializing_if = "brief::Intent::is_default")]
    pub intent: brief::Intent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub criteria: Option<Profile>,
    pub batch_qty: u32,
    pub strategy: GlobalStrategy,
    pub part_states: Vec<(String, ProcessKind, DecisionState)>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub purchase_specs: solid_domain::procurement::Specifications,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) unit_members: Vec<groups::Membership>,
    #[serde(default, skip_serializing_if = "subsystems::Library::empty")]
    pub(super) subsystems: subsystems::Library,
    pub unit_processes: Vec<(String, ProcessKind, bool)>,
    pub fit_compensated: bool,
    pub pins: Vec<SpatialCommentPin>,
    pub goal: AdvisorGoalInput,
    pub fdm_variant: FdmVariant,
    pub filament: FdmFilament,
    pub slice: SliceParams,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(super) print_proofs: print_review::Proofs,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub step_links: solid_ingest::linked_step::Links,
    pub printer: PrinterProfile,
    pub sls_gf: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub powder_grades: std::collections::BTreeMap<String, bool>,
    pub cnc_variant: CncVariant,
    pub sla_variant: SlaVariant,
    pub sla_arch: SlaPrinterArch,
    pub sla_drain: bool,
    pub sla_hollow: bool,
    #[serde(default = "default_lattice")]
    pub sla_lattice: bool,
    pub mold_variant: MoldVariant,
    pub steel: MoldSteel,
    pub cavities: u8,
    pub resin: String,
    pub cooling: CoolingChannelKind,
    pub ejector: f32,
    pub mold_edits: [bool; 4],
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(super) process_plans: adaptation::Plans,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub(super) flow_plans: fill::Layouts,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub wall_recipes: std::collections::BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub boundaries: mechanical::Boundaries,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub repaired_meshes: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub specialty_assignments:
        std::collections::BTreeMap<String, super::process_prep::SpecialtyProcessAssignment>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub feature_trees:
        std::collections::BTreeMap<String, solid_geometry::brep_step::PartFeatureTree>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Design {
    #[serde(default)]
    view: brief::Navigation,
    schema: u32,
    #[serde(default)]
    stl_unit_mm: Option<f64>,
    source_path: String,
    source_sha256: String,
    geometry: String,
    revision: String,
    engineering: EngineeringUndoSnapshot,
    selected_part: String,
    stage: TopStage,
    process: AdaptProcess,
    tab: AdaptSubTab,
    #[serde(default)]
    mold_mode: MoldSubMode,
    #[serde(default)]
    sla_mode: SlaSubMode,
    #[serde(default)]
    fill_field: FillField,
    scope: AdaptScopeMode,
    ship: ShipViewMode,
    bucket: usize,
}

struct Saving {
    id: u64,
    path: PathBuf,
    revision: String,
    qty: u32,
    proceed: bool,
}

#[derive(Default)]
pub(super) struct Workspace {
    pub base: Option<AssemblyGraph>,
    pub pending_chat: Vec<solid_domain::ChatHistoryTurn>,
    pub stl_unit_mm: Option<f64>,
    pub source_sha256: String,
    pub criteria: Option<Profile>,
    pub geometry: String,
    pub project_id: String,
    base_sha256: String,
    pub saved_batch: u32,
    pub creating: Option<PathBuf>,
    pub engine_loaded: bool,
    pub project_loaded: bool,
    pub loading: bool,
    recovering: bool,
    requested_batch: u32,
    pub migration: bool,
    pub plan: Option<migration::Plan>,
    pub engine_error: String,
    saving: Option<Saving>,
    pub part_map: HashMap<String, String>,
}

pub(super) struct Restore {
    pub session: Workspace,
    design: Option<Design>,
    stage: TopStage,
    batch: u32,
    scope: AdaptScopeMode,
    pub prefs: Option<StudioUiPrefs>,
}

impl Restore {
    pub fn read(path: &Path, dir: Option<&Path>, graph: &AssemblyGraph) -> Result<Self, String> {
        let geometry = geometry_digest(graph)?;
        let source_sha256 = crate::cad_loader::source_digest(path)?;
        if graph.loaded_source_sha256 != source_sha256 {
            return Err("载入期间源模型或关联文件已更改，请重新载入".into());
        }
        let mut session = Workspace {
            base: Some(graph.clone()),
            source_sha256,
            geometry,
            ..Default::default()
        };
        let mut stage = TopStage::Import;
        let mut scope = AdaptScopeMode::SinglePart;
        let mut batch = graph.batch_qty;
        let mut design = None;
        let prefs = dir.and_then(StudioUiPrefs::load_from_project_dir);
        if let Some(dir) = dir {
            let bytes = std::fs::read(dir.join("project.json")).map_err(|e| e.to_string())?;
            session.base_sha256 = digest_bytes(&bytes);
            let val: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if !val.is_object() {
                return Err("工程清单格式无效".into());
            }
            session.project_id = val["project_id"].as_str().unwrap_or_default().into();
            if let Some(value) = val.get("workspace_revision") {
                let d: Design =
                    serde_json::from_value(value.clone()).map_err(|e| format!("工程版本无法恢复：{e}"))?;
                validate_design(&session, graph, &d)?;
                for link in d.engineering.step_links.values() {
                    link.restore(dir)?;
                }
                for reference in &d.engineering.intent.references {
                    reference.restore(dir)?;
                }
                let settings = &d.engineering;
                stage = d.stage;
                batch = settings.batch_qty;
                scope = d.scope;
                design = Some(d);
            } else {
                // Legacy snapshots describe plans, not per-mesh commitments.
                // Keep the native snapshot and require explicit re-confirmation.
                session.migration = true;
                let snapshot = &val["snapshot"];
                let active = val["active_stage"]
                    .as_str()
                    .or_else(|| val["studio_state"]["active_stage"].as_str())
                    .or_else(|| snapshot["stage"].as_object()?.keys().next().map(String::as_str));
                stage = match active.unwrap_or_default().to_ascii_lowercase().as_str() {
                    "explore" | "allocate" => TopStage::Allocate,
                    "adapt" | "tune" => TopStage::Adapt,
                    "ship" => TopStage::Ship,
                    _ => TopStage::Import,
                };
                if snapshot["zoom_level"].get("L2").is_some() || val["zoom_level"] == "l2_unit" {
                    scope = AdaptScopeMode::IndivisibleUnit;
                }
                batch = val["studio_state"]["batch_volume"]
                    .as_u64()
                    .or_else(|| snapshot["batch_volume"].as_u64())
                    .or_else(|| prefs.as_ref().map(|p| p.batch_qty as u64))
                    .filter(|n| (1..=50_000).contains(n))
                    .unwrap_or(200) as u32;
                session.plan = migration::Plan::from_project(dir, &val, graph, batch, prefs.as_ref(), stage);
            }
        }
        // The saved criteria travel with the project, even if moved away
        // from their sidecar or opened without the launcher's catalogue.
        session.criteria = match design.as_ref().and_then(|d| d.engineering.criteria.clone()) {
            Some(profile) => Some(profile),
            None => Profile::discover(path, &session.source_sha256)?,
        };
        session.saved_batch = batch;
        Ok(Self {
            session,
            design,
            stage,
            scope,
            batch,
            prefs,
        })
    }
}

fn validate_design(session: &Workspace, graph: &AssemblyGraph, d: &Design) -> Result<(), String> {
    if d.schema != 1 || d.source_sha256 != session.source_sha256 || d.geometry != session.geometry {
        return Err("模型或引用网格已更改，请重新关联正确版本，或另建工程".into());
    }
    if !d.view.valid(graph) {
        return Err("无法恢复装配层级".into());
    }
    let settings = &d.engineering;
    settings.intent.validate()?;
    settings.subsystems.validate(graph)?;
    if let Some(c) = &settings.criteria {
        c.validate(Path::new(&graph.source_path), &session.source_sha256)?;
    }
    let part_ids: std::collections::HashSet<_> = settings.part_states.iter().map(|s| &s.0).collect();
    let membership = settings.restore_members(graph)?;
    let units: std::collections::HashSet<_> = settings.unit_processes.iter().map(|s| &s.0).collect();
    if part_ids.len() != graph.parts.len()
        || settings.part_states.len() != part_ids.len()
        || graph.parts.iter().any(|p| !part_ids.contains(&p.part_id))
        || units.len() != membership.len()
        || settings.unit_processes.len() != units.len()
        || membership.iter().any(|u| !units.contains(&u.unit_id))
        || !part_ids.contains(&d.selected_part)
        || settings.pins.iter().any(|p| !part_ids.contains(&p.part_id))
        || !(1..=50_000).contains(&settings.batch_qty)
        || d.revision != revision(&session.geometry, settings)
    {
        return Err("工程部件、设置或版本标识不匹配，未加载旧决策".into());
    }
    if !(1..=2).contains(&settings.cavities) {
        return Err("模穴数量无效".into());
    }
    for (id, proc, locked) in &settings.unit_processes {
        if !locked {
            continue;
        }
        let unit = membership
            .iter()
            .find(|u| u.unit_id == *id)
            .ok_or("制造单元缺失")?;
        let mut grade = None;
        for member in &unit.part_ids {
            if !settings
                .part_states
                .iter()
                .any(|(name, k, _)| name == member && k == proc)
            {
                return Err("锁定单元存在不同工艺".into());
            }
            let choice = settings
                .powder_grades
                .get(member)
                .copied()
                .unwrap_or(settings.sls_gf);
            if *proc == ProcessKind::SlsMjf && grade.replace(choice).is_some_and(|p| p != choice) {
                return Err("锁定单元存在不同粉材".into());
            }
        }
    }
    if settings.process_plans.keys().any(|id| !part_ids.contains(id)) {
        return Err("改模零件缺失".into());
    }
    if !settings.pins.is_empty() || !settings.process_plans.is_empty() {
        spatial::rebuild(
            graph,
            &mut graph.clone(),
            &settings.pins,
            settings.batch_qty,
            &settings.process_plans,
        )?;
    }
    if settings
        .boundaries
        .iter()
        .any(|(id, b)| !part_ids.contains(id) || b.validate().is_err())
        || settings.powder_grades.keys().any(|id| !part_ids.contains(id))
        || settings.step_links.keys().any(|id| !part_ids.contains(id))
        || settings.flow_plans.keys().any(|id| !part_ids.contains(id))
        || settings.specialty_assignments.keys().any(|id| !part_ids.contains(id))
    {
        return Err("工程工艺或载荷引用了无效的零件".into());
    }
    Ok(())
}

fn revision(geometry: &str, state: &EngineeringUndoSnapshot) -> String {
    digest_bytes(&serde_json::to_vec(&(geometry, state)).expect("finite engineering state"))
}

impl EngineeringUndoSnapshot {
    fn restore_members(&self, base:&AssemblyGraph) -> Result<Vec<ManufacturingUnit>,String> {
        let mut roles=base.clone();
        for (id,k,_) in &self.part_states {
            let p=roles.part_by_id_mut(id).ok_or("工程部件缺失")?;
            p.assigned_process=*k;
            if p.is_purchased() && !p.metrics.is_tiny_hardware {return Err("采购选择与源几何不符".into());}
        }
        solid_domain::procurement::validate(&self.purchase_specs,|id|
            roles.part_by_id(id).is_some_and(PartNode::is_purchased))?;
        groups::restore(&roles,&self.unit_members)
    }
}

impl StudioState {
    pub(super) fn snapshot(&self) -> Option<EngineeringUndoSnapshot> {
        let g = self.graph.as_ref()?;
        let mut goal = self.advisor_goal.clone();
        goal.first_batch = self.batch_qty;
        goal.load_kg = self.fea_load_kg;
        Some(EngineeringUndoSnapshot {
            intent: self.brief.intent.clone(),
            criteria: self.workspace.criteria.clone(),
            batch_qty: self.batch_qty,
            strategy: self.strategy,
            purchase_specs:self.engineering.purchases.clone(),
            part_states: g
                .parts
                .iter()
                .map(|p| (p.part_id.clone(), p.assigned_process, p.decision_state))
                .collect(),
            unit_members: groups::membership(g),
            subsystems: self.subsystems.clone(),
            unit_processes: g
                .units
                .iter()
                .map(|u| (u.unit_id.clone(), u.process, u.locked_indivisible))
                .collect(),
            fit_compensated: self.physical_fit.compensated,
            pins: self.datum_lock.pins.clone(),
            goal,
            fdm_variant: self.fdm_variant,
            filament: self.fdm_filament,
            slice: self.slice_params.clone(),
            print_proofs: self.print_proofs.clone(),
            step_links: self.engineering.step_links.clone(),
            printer: self.printer_profile,
            sls_gf: self.sls.default_gf,
            powder_grades: self.sls.grades.clone(),
            cnc_variant: CncVariant::default(),
            sla_variant: self.sla.variant,
            sla_arch: self.sla.printer_arch,
            sla_drain: self.sla.show_drain_holes,
            sla_hollow: self.sla.show_hollow_cavity,
            sla_lattice: self.sla.show_honeycomb,
            mold_variant: MoldVariant::default(),
            steel: self.mold.steel,
            cavities: self.mold.cavities,
            resin: self.mold.material_id.clone(),
            cooling: self.mold.cooling_type,
            ejector: self.mold.ejector_pin_dia_mm,
            boundaries: self.engineering.boundaries.clone(),
            wall_recipes: self.engineering.recipes.clone(),
            flow_plans: self.engineering.layouts.clone(),
            mold_edits: [false; 4],
            process_plans: self.engineering.plans.clone(),
            repaired_meshes: self.repaired_meshes.clone(),
            specialty_assignments: self.phase4.specialty_assignments.clone(),
            feature_trees: self.phase7.feature_trees.clone(),
        })
    }

    pub fn engineering_fingerprint(&self) -> String {
        self.snapshot()
            .map(|s| revision(&self.workspace.geometry, &s))
            .unwrap_or_default()
    }

    pub(super) fn apply_undo_snapshot(&mut self, s: EngineeringUndoSnapshot) -> Result<(), String> {
        s.intent.validate()?;
        s.subsystems.validate(self.graph.as_ref().ok_or("请先载入模型")?)?;
        if let Some(c) = &s.criteria {
            let source = &self.graph.as_ref().ok_or("未载入模型")?.source_path;
            c.validate(Path::new(source), &self.workspace.source_sha256)?;
        }
        if solid_ingest::resins::mold_grade(&s.resin).is_none() || !(1.5..=16.0).contains(&s.ejector) {
            return Err("无法恢复该树脂牌号或顶针直径".into());
        }
        if !(1.0..=10.).contains(&s.goal.target_safety)
            || !(0.01..=20.).contains(&s.goal.load_kg)
            || s.boundaries.iter().any(|(id, b)| {
                b.validate().is_err()
                    || !s.part_states.iter().any(|(pid,k,_)|pid==id && *k!=ProcessKind::StandardHardware)
            })
        {
            return Err("载荷或边界条件与当前零件不符".into());
        }
        let units = s.restore_members(
            self.workspace
                .base
                .as_ref()
                .or(self.graph.as_ref())
                .ok_or("请先载入模型")?,
        )?;
        if !s.pins.is_empty()
            || !self.datum_lock.pins.is_empty()
            || !s.process_plans.is_empty()
            || !self.engineering.plans.is_empty()
        {
            let base = self.workspace.base.as_ref().ok_or("找不到原始几何")?;
            spatial::rebuild(
                base,
                self.graph.as_mut().ok_or("请先载入模型")?,
                &s.pins,
                s.batch_qty,
                &s.process_plans,
            )?;
        }
        self.cancel_in_flight_slice();
        self.clear_fdm_preview();
        self.active_sla_stack = None;
        self.engineering.wall_picker = None;
        self.engineering.purchases = s.purchase_specs;
        self.engineering.boundaries = s.boundaries;
        self.engineering.recipes = s.wall_recipes;
        self.engineering.plans = s.process_plans;
        self.engineering.layouts = s.flow_plans;
        self.filling = Default::default();
        self.last_dfm_export_path = None;
        self.batch_qty = s.batch_qty;
        self.strategy = s.strategy;
        self.fea_load_kg = s.goal.load_kg;
        self.advisor_goal = s.goal;
        self.brief.intent = s.intent;
        self.subsystems = s.subsystems;
        self.sub_editor = subsystems::Editor { open: self.sub_editor.open, ..Default::default() };
        self.workspace.criteria = s.criteria;
        self.brief.clear_draft();
        self.brief.inspection = None;
        self.brief.reset_fields = true;
        self.physical_fit.compensated = s.fit_compensated;
        self.datum_lock.pins = s.pins;
        self.fdm_variant = s.fdm_variant;
        self.fdm_filament = s.filament;
        self.slice_params = s.slice;
        self.print_proofs = s.print_proofs;
        self.engineering.step_links = s.step_links;
        self.printer_profile = s.printer;
        self.sls.default_gf = s.sls_gf;
        self.sls.grades = s.powder_grades;
        self.cnc.variant = s.cnc_variant;
        self.sla.variant = s.sla_variant;
        self.sla.printer_arch = s.sla_arch;
        self.sla.show_drain_holes = s.sla_drain;
        self.sla.show_hollow_cavity = s.sla_hollow;
        self.sla.show_honeycomb = s.sla_lattice;
        self.mold.variant = s.mold_variant;
        self.mold.steel = s.steel;
        self.mold.cavities = s.cavities;
        self.mold.material_id = s.resin;
        self.mold.cooling_type = s.cooling;
        self.mold.ejector_pin_dia_mm = s.ejector;
        [
            self.mold.morph_fillets,
            self.mold.morph_draft,
            self.mold.morph_pass_through,
            self.mold.morph_shell_uniform,
        ] = s.mold_edits;
        self.restore_controls();
        self.phase4.specialty_assignments = s.specialty_assignments;
        self.phase7.feature_trees = s.feature_trees;
        if self.repaired_meshes != s.repaired_meshes
            || !self.repaired_meshes.is_empty()
            || !s.repaired_meshes.is_empty()
        {
            self.sync_repaired_meshes_from_snapshot(s.repaired_meshes);
        }
        if let Some(g) = &mut self.graph {
            groups::install(g, units);
            self.expanded_unit_id = g
                .part_by_id(&self.selected_part_id)
                .map(|p| p.unit_id.clone())
                .unwrap_or_default();
            for (id, process, status) in s.part_states {
                if let Some(p) = g.part_by_id_mut(&id) {
                    p.assigned_process = process;
                    p.refresh_recommendation(self.batch_qty);
                    // Older saves could mark a suggested purchase approved
                    // with neither a part number nor an acknowledged spec.
                    p.decision_state = if status==DecisionState::Committed &&
                        ((p.is_purchased() && !self.engineering.purchases.contains_key(&id)) ||
                        !self.brief.intent.allows(process)) {DecisionState::Exploring} else {status};
                    p.refresh_colors();
                }
            }
            for (id, process, locked) in s.unit_processes {
                if let Some(u) = g.units.iter_mut().find(|u| u.unit_id == id) {
                    u.process = process;
                    u.locked_indivisible = locked;
                }
            }
        }
        self.refresh_tco();
        if self.top_stage == TopStage::Adapt && self.adapt_sub_tab == AdaptSubTab::PhysicalFit {
            self.stop_all_playback();
            self.request_fit();
        }
        if self.top_stage == TopStage::Adapt
            && self.adapt_process == AdaptProcess::Mold
            && self.mold.sub_mode == MoldSubMode::CoolingWarpage
        {
            self.dispatch_mold_v22_mcp_sync();
        }
        if self.top_stage == TopStage::Adapt
            && matches!(self.adapt_process, AdaptProcess::Fdm | AdaptProcess::Sla)
        {
            self.refresh_edited_slice();
        }
        Ok(())
    }

    pub(super) fn restore_workspace(&mut self, restore: Restore) {
        self.compare_processes = false;
        self.workspace = restore.session;
        self.subsystems = Default::default();
        self.sub_editor = Default::default();
        self.brief = Default::default();
        self.brief.reset_fields = true;
        self.engineering = engineering::Engineering::default();
        self.repaired_meshes.clear();
        self.original_part_meshes.clear();
        self.phase4.specialty_assignments.clear();
        self.phase4.last_mold_parting_part_id.clear();
        self.phase4.last_mold_parting_segments.clear();
        self.phase7 = super::phase7::Phase7State::default();
        self.phase8 = super::phase8::Phase8State::default();
        self.phase9.reset_for_project_switch();
        self.last_interference_parts.clear();
        self.last_dcad_summary.clear();
        self.top_stage = restore.stage;
        self.adapt_scope = restore.scope;
        self.batch_qty = restore.batch;
        self.strategy = GlobalStrategy::default();
        self.advisor_goal = AdvisorGoalInput::default();
        self.fea_load_kg = self.advisor_goal.load_kg;
        self.adapt_process = AdaptProcess::Fdm;
        self.selected_ship_bucket = 0;
        self.mold = MoldStageState::default();
        self.cnc = CncStageState::default();
        self.sla = SlaStageState::default();
        self.sls = SlsStageState::default();
        self.powder_job = Default::default();
        self.pending_print = None;
        self.print_proofs.clear();
        self.comparison = Default::default();
        self.filling = Default::default();
        self.physical_fit = PhysicalFitState::default();
        self.wall_sizing = WallSizingResult::default();
        self.datum_lock = DatumLockState::default();
        self.printer_job = PrinterJobState::default();
        self.printer_dispatch_ack = "待下发".into();
        self.optimizer_result = None;
        self.last_dfm_export_path = None;
        self.dfm_export_rx = None;
        self.pending_camera_focus_part = None;
        self.fdm_variant = FdmVariant::StrengthPetgCf;
        self.fdm_filament = FdmFilament::PetgCf;
        self.slice_params = SliceParams::default();
        self.printer_profile = PrinterProfile::default();
        self.chat.clear();
        if let Some(dir) = self.active_project_dir.clone() {
            self.load_chat_history_from_project(&dir);
        }
        self.section = Default::default();
        self.orthographic = false;
        if let Some(p) = restore.prefs {
            self.section = p
                .section
                .filter(|s| (0.01..=0.99).contains(&s.ratio))
                .unwrap_or_default();
            self.orthographic = p.orthographic.unwrap_or(false);
            self.cam_yaw = p.cam_yaw;
            self.cam_pitch = p.cam_pitch;
            self.cam_distance = p.cam_distance.clamp(1.6, 12.0);
            if let Some([x, y]) = p.cam_pan.filter(|pan| pan.iter().all(|v| v.is_finite())) {
                self.cam_pan_x = x;
                self.cam_pan_y = y;
            }
            self.ai_follow = p.ai_follow;
            self.left_open = p.left_open;
            self.ai_open = p.right_open;
            if let Some(proto) = p.printer_protocol.as_deref() {
                self.phase5.printer_endpoint.protocol =
                    solid_geometry::printer_link::PrinterProtocol::parse_loose(proto);
            }
            if let Some(host) = p.printer_host.filter(|h| !h.trim().is_empty()) {
                self.phase5.printer_endpoint.host = host;
            }
            if let Some(port) = p.printer_port.filter(|&pt| pt > 0) {
                self.phase5.printer_endpoint.port = port;
            }
            if let Some(sn) = p.printer_serial {
                self.phase5.printer_endpoint.serial_number = sn;
            }
            if let Some(g) = &mut self.graph {
                g.color_mode = p.color_mode;
                g.view_mode = g.available_view(p.view_mode);
                g.peel_factor = if g.parts.len() == 1 {
                    0.
                } else {
                    p.peel_factor.clamp(0.0, 1.0)
                };
                if g.part_by_id(&p.active_part_id).is_some() {
                    self.selected_part_id = p.active_part_id;
                }
            }
        }
        if let Some(mut d) = restore.design {
            if d.engineering.criteria.is_none() {
                d.engineering.criteria = self.workspace.criteria.clone();
            }
            self.selected_part_id = d.selected_part;
            self.brief.view = d.view;
            self.adapt_process = d.process;
            self.adapt_sub_tab = d.tab;
            self.mold.sub_mode = d.mold_mode;
            self.sla.sub_mode = d.sla_mode;
            self.ship_view_mode = d.ship;
            self.selected_ship_bucket = d.bucket.min(5);
            if let Err(e) = self.apply_undo_snapshot(d.engineering) {
                self.workspace.migration = true;
                self.last_save_error = e;
            }
            self.filling.field = d.fill_field;
        } else {
            if let Some(plan) = &self.workspace.plan {
                self.brief.intent.purpose = plan.purpose.clone();
                self.advisor_goal.scale_batch = self.advisor_goal.scale_batch.max(self.batch_qty);
                if let Some(id) = &plan.target {
                    self.selected_part_id = id.clone();
                }
            }
            if self.workspace.migration {
                if let Some(g) = &mut self.graph {
                    for p in &mut g.parts {
                        p.decision_state = DecisionState::Pending;
                        p.refresh_colors();
                    }
                }
            }
            self.refresh_tco();
        }
        self.expanded_unit_id = self.active_part().map(|p| p.unit_id.clone()).unwrap_or_default();
        self.restore_twin_persistence();
        self.saved_fingerprint = self.engineering_fingerprint();
        self.recompute_dirty_and_stale();
    }

    pub fn saving(&self) -> bool {
        self.workspace.saving.is_some()
    }

    pub fn create_new_project_from_source(&mut self, hint: Option<&Path>) -> Result<PathBuf, String> {
        let src = hint.ok_or("请明确选择新工程的源文件")?;
        let src = normalize_user_path(&src.to_string_lossy());
        if !src.is_file() {
            return Err(format!("源文件不存在：{}", src.display()));
        }
        self.load_cad_file_inner(&src, None)?;
        let target = self.unused_project_path(&src);
        if self.step_loading_in_progress || self.stl_confirmation.is_some() {
            self.creating_after_step = Some(target.clone());
        } else {
            self.queue_new_project(target.clone())?;
        }
        Ok(target)
    }

    fn unused_project_path(&self, src: &Path) -> PathBuf {
        let stem = sanitize_id(&src.file_stem().unwrap_or_default().to_string_lossy());
        let root = paths::projects_root();
        for i in 1u64.. {
            let name = if i == 1 {
                stem.to_string()
            } else {
                format!("{stem}_v{i}")
            };
            let dir = root.join(format!("{name}.solidproj"));
            if !dir.exists() {
                return dir;
            }
        }
        unreachable!()
    }

    pub(super) fn queue_new_project(&mut self, target: PathBuf) -> Result<(), String> {
        if self.octos_bridge.mcp_connected {
            self.submit_save(target, false, None)
        } else {
            if self.octos_bridge.solid_mcp_bin.is_none() {
                return Err("工程服务未连接".into());
            }
            self.workspace.creating = Some(target);
            self.status_toast = "正在等待工程服务…".into();
            Ok(())
        }
    }

    pub(super) fn save_migration_branch(&mut self) -> Result<(), String> {
        let plan = self.workspace.plan.as_ref().ok_or("没有待核对的旧工程")?;
        let src = self.active_project_dir.as_ref().ok_or("旧工程未载入")?;
        self.submit_save(self.unused_project_path(src), plan.proceed, None)
    }

    pub fn save_project_as(&mut self) -> Result<PathBuf, String> {
        if self.legacy_preview() {
            return Err("请先核对旧版批量并迁移到新分支".into());
        }
        let src = self
            .active_project_dir
            .clone()
            .or_else(|| self.graph.as_ref().map(|g| PathBuf::from(&g.source_path)))
            .ok_or("尚未载入模型")?;
        let path = self.unused_project_path(&src);
        self.submit_save(path.clone(), false, None)?;
        Ok(path)
    }

    pub fn save_active_project_verified(&mut self) -> Result<(), String> {
        let result = self.save_request(false, None);
        // Synchronous validation failures and rejected engine receipts must
        // both be visible outside the chat pane. A second Save during a
        // pending write must leave the original acknowledgement intact.
        if let Err(error) = &result {
            if !self.saving() {
                self.save_error(error.clone());
            }
        }
        result
    }

    pub fn save_snapshot(&mut self, label: &str) -> Result<(), String> {
        self.save_request(false, Some(label))
    }

    pub(super) fn save_request(&mut self, proceed: bool, label: Option<&str>) -> Result<(), String> {
        if let Some(plan) = self.workspace.plan.as_mut() {
            plan.show = true;
            plan.proceed = proceed;
            self.close_guard_open = false;
            return Ok(());
        }
        let target = match &self.active_project_dir {
            Some(dir) => dir.clone(),
            None => {
                self.unused_project_path(Path::new(&self.graph.as_ref().ok_or("未打开模型")?.source_path))
            }
        };
        self.submit_save(target, proceed, label)
    }

    fn submit_save(&mut self, path: PathBuf, proceed: bool, label: Option<&str>) -> Result<(), String> {
        if self.simulated_save_failure_for_test {
            return Err("模拟工程保存失败".into());
        }
        if self.saving() {
            return Err("正在等待保存确认".into());
        }
        if self.reviewing_prints() {
            return Err("正在复核打印成员，请稍后再保存".into());
        }
        if !self.octos_bridge.mcp_connected || !self.octos_bridge.checkpoints {
            return Err("工程服务未就绪或版本不兼容，请使用匹配的 Studio 引擎".into());
        }
        let op = match self.active_project_dir.as_ref() {
            None => "create",
            Some(_) if !self.workspace.project_loaded => return Err("工程身份尚未核实，修改已保留".into()),
            Some(dir) if dir == &path => "save",
            Some(_) => "branch",
        };
        let g = self.graph.as_ref().ok_or("未载入模型")?;
        if op!="save" && (self.delivery.busy() || self.printer_job.active || self.exporting_in_progress) {
            return Err("请等待交付校验或结束虚拟演练后再另存工程".into());
        }
        let engineering = self.snapshot().ok_or("未载入工程")?;
        groups::validate_save(g, &engineering.unit_members)?;
        engineering.subsystems.validate(g)?;
        let revision = self.engineering_fingerprint();
        let design = Design {
            view: self.brief.view.clone(),
            schema: 1,
            stl_unit_mm: self.workspace.stl_unit_mm,
            source_path: g.source_path.clone(),
            source_sha256: self.workspace.source_sha256.clone(),
            geometry: self.workspace.geometry.clone(),
            revision: revision.clone(),
            engineering,
            selected_part: self.persistent_view().0.to_owned(),
            stage: self.top_stage,
            mold_mode: self.mold.sub_mode,
            sla_mode: self.sla.sub_mode,
            fill_field: self.filling.field,
            process: self.adapt_process,
            tab: self.adapt_sub_tab,
            scope: self.adapt_scope,
            ship: self.ship_view_mode,
            bucket: self.selected_ship_bucket,
        };
        let args = json!({"workspace":{
            "operation":op,"path":path,"project_id": self.workspace.project_id,
            "base_sha256": self.workspace.base_sha256, "design":design, "snapshot_label":label,
        }});
        if std::env::var_os("SOLID_PRIVATE_PROJECTS_ONLY").is_some() {
            let root = paths::projects_root();
            let rel = path.strip_prefix(&root).map_err(|_|"只能保存到隔离工作区")?;
            solid_domain::storage::checked_child(&root,rel)?;
        }
        self.octos_bridge.document.destination = Some(path.clone());
        let id = self.octos_bridge.call_mcp_tool("project_save", &args.to_string());
        self.octos_bridge.document.destination = None;
        self.workspace.saving = Some(Saving {
            id,
            path,
            revision,
            qty: self.batch_qty,
            proceed,
        });
        self.status_toast = "正在保存，等待工程确认…".into();
        Ok(())
    }

    pub(super) fn save_error(&mut self, error: String) {
        self.workspace.saving = None;
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-failed] saved {error}");
        }
        self.last_save_error = error;
        self.status_toast = format!("保存失败，修改已保留：{}", self.last_save_error);
        self.push_receipt(self.status_toast.clone());
        self.recompute_dirty_and_stale();
    }

    pub(super) fn finish_save(&mut self, id: u64, ok: bool, result: &Value) {
        if !self.workspace.saving.as_ref().is_some_and(|s| s.id == id) {
            return;
        }
        let saved = self.workspace.saving.take().unwrap();
        let actual = file_digest(&saved.path.join("project.json")).ok();
        let pid = result["project_id"].as_str().unwrap_or_default();
        if !ok
            || result["saved"] != true
            || pid.is_empty()
            || result["active_project_id"] != pid
            || result["revision"] != saved.revision
            || result["batch_qty"] != saved.qty
            || actual.is_none()
            || result["manifest_sha256"].as_str() != actual.as_deref()
            || result["project_path"]
                .as_str()
                .and_then(|path| std::fs::canonicalize(path).ok())
                != std::fs::canonicalize(&saved.path).ok()
        {
            self.save_error(format!(
                "工程未确认本次保存 · {}",
                result.to_string().chars().take(140).collect::<String>()
            ));
            return;
        }
        if self.workspace.project_id != pid {
            self.clear_project_release();
        }
        self.active_project_dir = Some(saved.path.clone());
        self.octos_bridge.document.project = self.active_project_dir.clone();
        self.workspace.base_sha256 = actual.unwrap();
        self.workspace.project_id = pid.into();
        self.workspace.project_loaded = true;
        self.workspace.saved_batch = saved.qty;
        self.workspace.migration = false;
        self.workspace.plan = None;
        self.saved_fingerprint = saved.revision;
        self.recompute_dirty_and_stale();
        self.last_save_error.clear();
        self.save_ui_prefs_only();
        self.save_twin_persistence();
        let chat_saved=self.save_chat_history_only();
        self.refresh_hub_discovery();
        if !chat_saved {
            self.last_save_error=self.status_toast.clone();
            return;
        }
        self.status_toast = format!(
            "✓ 已保存 {}",
            saved.path.file_name().unwrap_or_default().to_string_lossy()
        );
        self.push_receipt(self.status_toast.clone());
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-ready] saved");
        }
        if saved.proceed && self.close_guard_open && !self.engineering_dirty {
            let action = std::mem::take(&mut self.pending_close_action);
            self.close_guard_open = false;
            self.execute_pending_close_action(action);
        }
    }

    pub(super) fn connect_model(&mut self) {
        if self.graph.is_some() && !self.octos_bridge.mcp_connected && !self.octos_bridge.starting() {
            self.workspace.engine_error = Self::DISCONNECT_WARNING.into();
            self.workspace.loading = false;
            return;
        }
        if self.graph.is_none()
            || !self.octos_bridge.mcp_connected
            || self.workspace.loading
            || self.workspace.engine_loaded
        {
            return;
        }
        self.octos_bridge.document.project = self.active_project_dir.clone();
        self.octos_bridge.document.source = self.graph.as_ref().map(|g|PathBuf::from(&g.source_path));
        self.workspace.loading = true;
        self.workspace.engine_error.clear();
        if let Some(dir) = &self.active_project_dir {
            let args = json!({"project_path":dir, "force_discard_dirty":true});
            self.octos_bridge.call_mcp_tool("project_load", &args.to_string());
        } else {
            // A bare file must never mutate the previous active project.
            self.octos_bridge.call_mcp_tool(
                "project_close",
                r#"{"force_discard":true,"save_before_close":false}"#,
            );
            self.request_engine_model();
        }
        if let Some(target) = self.workspace.creating.take() {
            if let Err(e) = self.submit_save(target, false, None) {
                self.save_error(e);
            }
        }
    }

    fn request_engine_model(&mut self) {
        let Some(g) = &self.graph else {
            return;
        };
        let dir = paths::v2_cache_dir()
            .join("engine")
            .join(&self.workspace.geometry)
            .join(format!("session-{}", std::process::id()));
        self.workspace.requested_batch = self.batch_qty;
        let args = json!({"path":g.source_path,"batch_qty":self.batch_qty,"out_dir":dir,
            "stl_unit_mm":self.workspace.stl_unit_mm.unwrap_or(1.)});
        self.octos_bridge
            .call_mcp_tool("cad_load_assembly", &args.to_string());
    }

    pub fn can_retry_engine(&self) -> bool {
        !self.octos_bridge.starting()
            && !self.workspace.loading
            && !self.engine_ready()
            && (!self.octos_bridge.mcp_connected || !self.workspace.engine_error.is_empty())
    }
    pub fn retry_engine(&mut self) {
        if !self.can_retry_engine() {
            return;
        }
        if self.octos_bridge.mcp_connected {
            self.connect_model();
        } else if !self.octos_bridge.retry() {
            self.push_receipt("无法启动引擎，请检查 JIT 工作区");
        }
    }
    const DISCONNECT_WARNING: &'static str = "引擎未连接，计算和交付未验证";
    pub(super) fn engine_disconnected(&mut self) {
        self.workspace.recovering = self.graph.is_some();
        self.delivery_interrupted();
        self.invalidate_engineering();
        self.workspace.project_loaded = false;
        self.workspace.engine_loaded = false;
        self.workspace.loading = false;
        self.workspace.part_map.clear();
        self.workspace.engine_error = Self::DISCONNECT_WARNING.into();
        self.receipts.retain(|m| m != Self::DISCONNECT_WARNING);
        if self.saving() {
            self.save_error("引擎中断，无法确认写入".into());
        }
        if self.graph.is_some() {
            self.status_toast = self.workspace.engine_error.clone();
            self.push_receipt(self.status_toast.clone());
        }
    }

    pub fn engine_ready(&self) -> bool {
        self.workspace.engine_loaded
            && self.octos_bridge.mcp_connected
            && (self.active_project_dir.is_none() || self.workspace.project_loaded)
    }

    pub(super) fn handle_project_reply(&mut self, id: u64, tool: &str, ok: bool, body: &Value) -> bool {
        match tool {
            "project_save" => self.finish_save(id, ok, body),
            "project_load" => {
                let status = &body["status"];
                let pid = status["project_id"].as_str().unwrap_or_default();
                let path = status["project_path"]
                    .as_str()
                    .and_then(|p| std::fs::canonicalize(p).ok());
                if !ok
                    || pid.is_empty()
                    || path.is_none()
                    || path
                        != self
                            .active_project_dir
                            .as_ref()
                            .and_then(|p| std::fs::canonicalize(p).ok())
                    || (!self.workspace.project_id.is_empty() && self.workspace.project_id != pid)
                {
                    self.workspace.loading = false;
                    self.workspace.engine_error = "工程身份核对失败，请重新打开工程".into();
                    self.status_toast = self.workspace.engine_error.clone();
                    self.push_receipt(self.status_toast.clone());
                    return true;
                }
                self.workspace.project_id = pid.into();
                self.workspace.project_loaded = true;
                self.request_engine_model();
            }
            "cad_load_assembly" => {
                self.workspace.loading = false;
                let matched = if ok {
                    self.match_engine_parts(&body["assembly"])
                } else {
                    Err(format!(
                        "模型载入失败：{}",
                        body.to_string().chars().take(120).collect::<String>()
                    ))
                };
                match matched {
                    Ok(map) => {
                        self.workspace.engine_loaded = true;
                        self.workspace.part_map = map;
                        if self.engine_ready() && std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                            eprintln!("[studio-ready] engine");
                        }
                        if std::mem::take(&mut self.workspace.recovering) {
                            self.engineering.error.clear();
                            self.receipts.retain(|m| m != Self::DISCONNECT_WARNING);
                            self.status_toast = "已重连并核对零件 · 需要重新确认的操作请手动重试".into();
                            self.push_receipt(self.status_toast.clone());
                            // Only resume read-only inspections. Never replay
                            // save, commit, publication or dispatch requests.
                            match self.top_stage {
                                TopStage::Adapt => match self.adapt_sub_tab {
                                    AdaptSubTab::WallSizing => self.request_wall(),
                                    AdaptSubTab::DatumLock => self.request_datums(),
                                    AdaptSubTab::PhysicalFit => self.request_fit(),
                                    _ => {}
                                },
                                TopStage::Ship => {
                                    self.request_datums();
                                    self.request_fit();
                                }
                                _ => {}
                            }
                        }
                    }
                    Err(error) => {
                        self.workspace.engine_loaded = false;
                        self.workspace.engine_error = error;
                        self.status_toast = self.workspace.engine_error.clone();
                        self.push_receipt(self.status_toast.clone());
                    }
                }
            }
            "project_close" => {}
            _ => return false,
        }
        true
    }

    fn match_engine_parts(&self, assembly: &Value) -> Result<HashMap<String, String>, String> {
        let g = self.workspace.base.as_ref().ok_or("模型未就绪")?;
        let parts = assembly["parts"].as_array().ok_or("缺少装配数据")?;
        if parts.len() != g.parts.len() || parts.is_empty() {
            return Err(format!(
                "模型部件数量不一致，工作台 {} / 引擎 {}",
                g.parts.len(),
                parts.len()
            ));
        }
        if assembly["batch_qty"] != self.workspace.requested_batch {
            return Err("引擎返回批量与请求不符".into());
        }
        let mut result = HashMap::new();
        for local in &g.parts {
            let engine = parts
                .iter()
                .find(|p| p["part_id"] == local.part_id)
                .ok_or_else(|| format!("引擎缺少部件 {}", local.part_id))?;
            let m = &engine["metrics"];
            let bounds = |key: &str, v: [f32; 3]| {
                (0..3).all(|i| {
                    m[key][i]
                        .as_f64()
                        .is_some_and(|n| (n - v[i] as f64).abs() <= 0.01)
                })
            };
            let measured = m["volume_cm3"].as_f64().ok_or("引擎缺少体积")?;
            let solid = m["is_watertight"].as_bool().ok_or("引擎缺少闭合检查")? && measured > 0.;
            let mesh = engine["meshbin_path"].as_str().ok_or("引擎未提供网格")?;
            if !bounds("bbox_min_mm", local.metrics.bbox_min_mm)
                || !bounds("bbox_max_mm", local.metrics.bbox_max_mm)
                || m["tri_count"] != local.metrics.tri_count
                || m["boundary_edges"].as_u64() != local.metrics.boundary_edges.map(|n| n as u64)
                || solid != local.metrics.is_watertight
                || (measured - local.metrics.volume_cm3).abs() > 1e-9 * measured.abs().max(1.)
                || !same_world_mesh(&local.meshbin_path, mesh)
            {
                return Err(format!("引擎与预览的几何不一致 · {}", local.part_id));
            }
            result.insert(local.part_id.clone(), local.part_id.clone());
        }
        Ok(result)
    }
}

#[test]
fn matching_triangles_do_not_override_conflicting_topology_or_volume() {
    let folder = std::env::temp_dir().join(format!("solid-pair-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("example.stl");
    crate::cad_loader::write_synthetic_test_assembly_stl(&path).unwrap();
    let mut state = StudioState::new();
    state.workspace.requested_batch = 13;
    state.workspace.base = Some(crate::cad_loader::load_assembly_local(&path, 13).unwrap());
    let engine = solid_ingest::assembly::load_universal_assembly(&path, 13, &folder, None).unwrap();
    let response = serde_json::to_value(engine.assembly).unwrap();
    assert_eq!(state.match_engine_parts(&response).unwrap().len(), 3);
    for (field, value) in [
        ("boundary_edges", json!(3)),
        ("boundary_edges", Value::Null),
        ("is_watertight", json!(false)),
        ("volume_cm3", json!(99.123456)),
    ] {
        let mut wrong = response.clone();
        wrong["parts"][0]["metrics"][field] = value;
        assert!(state.match_engine_parts(&wrong).is_err(), "{field}");
    }
    std::fs::remove_dir_all(folder).unwrap();
}

/// Studio MSH1 and engine SM3D use distinct normal and index layouts.
/// Require the actual world-space facets to agree, including winding.
fn same_world_mesh(studio: &str, engine: &str) -> bool {
    let (Ok(a), Ok(b)) = (std::fs::read(studio), std::fs::read(engine)) else {
        return false;
    };
    let Ok(tris) = solid_ingest::indexed_mesh::triangles(&a) else {
        return false;
    };
    if b.len() != 12 + tris.len() * 72
        || !b.starts_with(b"SM3D")
        || b[4..8] != 2u32.to_le_bytes()
        || b[8..12] != (tris.len() as u32).to_le_bytes()
    {
        return false;
    }
    tris.iter().flatten().zip(b[12..].chunks_exact(24)).all(|(p, v)| {
        p.iter()
            .enumerate()
            .all(|(i, x)| (*x as f32).to_le_bytes() == v[4 * i..4 * i + 4])
    })
}

impl StudioState {
    pub(crate) fn file_index(&self) -> Option<crate::document_files::Index> {
        Some(crate::document_files::Index {
            dir: self.active_project_dir.clone(),
            path: PathBuf::from(&self.graph.as_ref()?.source_path),
            source_hash: self.workspace.source_sha256.clone(),
            revision: self.engineering_fingerprint(),
            manifest_hash: self.workspace.base_sha256.clone(),
        })
    }

    pub fn save_as_named(&mut self, input: &str) -> Result<PathBuf, String> {
        if self.legacy_preview() {
            return Err("请先核对旧版批量并迁移到新分支".into());
        }
        let text = input.trim();
        if text.is_empty() {
            return self.save_project_as();
        }
        let mut path = normalize_user_path(text);
        if path.is_relative() {
            if path.components().count() != 1
                || !path
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
            {
                return Err("请输入工程名或绝对路径".into());
            }
            path = paths::projects_root().join(path);
        }
        if !path.extension().is_some_and(|v| v == "solidproj") {
            path.as_mut_os_string().push(".solidproj");
        }
        if path.exists() {
            return Err("目标工程已存在，请另取名称".into());
        }
        self.submit_save(path.clone(), false, None)?;
        Ok(path)
    }

    pub fn restore_snapshot(&mut self, filename: &str) -> Result<(), String> {
        if self.saving() || self.adapting() || self.delivery.busy() {
            return Err("请等待当前提交完成".into());
        }
        let dir = self.active_project_dir.as_ref().ok_or("请先打开工程")?;
        let file = Path::new(filename);
        if file.components().count() != 1
            || !file
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            return Err("无效的快照名称".into());
        }
        let bytes = std::fs::read(dir.join("project.json")).map_err(|e| e.to_string())?;
        if digest_bytes(&bytes) != self.workspace.base_sha256 {
            return Err("工程已在外部更改，未恢复".into());
        }
        let current: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let row = current["snapshots"]
            .as_array()
            .and_then(|a| a.iter().find(|s| s["file_name"] == filename))
            .ok_or("快照不属于当前工程")?;
        let path = dir.join("snapshots").join(file);
        if !std::fs::symlink_metadata(dir.join("snapshots")).is_ok_and(|m| m.is_dir())
            || !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file())
        {
            return Err("快照文件缺失或已替换".into());
        }
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        if row["sha256"] != digest_bytes(&data) {
            return Err("快照无摘要或内容已变更，未恢复".into());
        }
        let mut record: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        let d: Design =
            serde_json::from_value(record["workspace_revision"].take()).map_err(|e| e.to_string())?;
        let g = self.workspace.base.as_ref().ok_or("无可恢复的模型")?;
        if row["revision"] != d.revision
            || self.workspace.stl_unit_mm != d.stl_unit_mm
            || crate::cad_loader::source_digest(Path::new(&g.source_path))? != d.source_sha256
        {
            return Err("快照的源模型、单位或版本不匹配".into());
        }
        validate_design(&self.workspace, g, &d)?;
        for link in d.engineering.step_links.values() {
            link.restore(dir)?;
        }
        for reference in &d.engineering.intent.references {
            reference.restore(dir)?;
        }
        let old = self.snapshot().ok_or("模型不可用")?;
        self.apply_undo_snapshot(d.engineering)?;
        self.undo_stack.push(old);
        if self.undo_stack.len() > 32 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.stop_all_playback();
        self.selected_part_id = d.selected_part;
        self.brief.view = d.view;
        self.top_stage = d.stage;
        self.adapt_process = d.process;
        self.adapt_scope = d.scope;
        self.adapt_sub_tab = d.tab;
        self.ship_view_mode = d.ship;
        self.selected_ship_bucket = d.bucket.min(5);
        self.mold.sub_mode = d.mold_mode;
        self.sla.sub_mode = d.sla_mode;
        self.filling.field = d.fill_field;
        self.restore_controls();
        self.expanded_unit_id = self.active_part().map(|p| p.unit_id.clone()).unwrap_or_default();
        self.refresh_tco();
        match self.top_stage {
            TopStage::Adapt => {
                let mode = self.adapt_sub_tab;
                if mode == AdaptSubTab::ProcessSim {
                    let id = self.selected_part_id.clone();
                    self.enter_adapt_process(self.adapt_process, Some(&id));
                } else {
                    self.enter_adapt_sub_tab(mode);
                }
            }
            TopStage::Ship => self.enter_ship_stage(),
            _ => {}
        }
        self.recompute_dirty_and_stale();
        self.status_toast = format!(
            "已恢复快照 {} · 可撤销，保存后写入",
            row["label"].as_str().unwrap_or(filename)
        );
        self.push_receipt(self.status_toast.clone());
        Ok(())
    }
}
