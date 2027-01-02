//! Intake targets, assembly context and measured parent interfaces.
//! Camera navigation stays outside the design digest. Only a confirmed
//! engineering target or a real constrained surface changes the design.
use super::*;
use serde::{Deserialize, Serialize};
use solid_geometry::{Region, Zone};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver};

#[path = "intake.rs"]
mod intake;

pub const PROCESSES: [ProcessKind; 5] = [
    ProcessKind::Fdm,
    ProcessKind::SlsMjf,
    ProcessKind::Sla,
    ProcessKind::Cnc,
    ProcessKind::Mold,
];
const FORM: &str = "外形锁定 · 整件";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Intent {
    pub purpose: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<solid_ingest::references::Reference>,
    pub pool: Vec<ProcessKind>,
}
impl Default for Intent {
    fn default() -> Self {
        Self {
            purpose: String::new(),
            references: vec![],
            pool: PROCESSES.to_vec(),
        }
    }
}
impl Intent {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
    pub fn validate(&self) -> Result<(), String> {
        solid_ingest::references::validate_set(&self.references)?;
        if self.purpose.chars().count() > 120 {
            return Err("目标说明请限制在 120 字内".into());
        }
        if self.pool.is_empty()
            || self
                .pool
                .iter()
                .enumerate()
                .any(|(i, k)| !PROCESSES.contains(k) || self.pool[..i].contains(k))
        {
            return Err("求解池至少需要一种工艺，每种只能选择一次".into());
        }
        Ok(())
    }
    pub fn allows(&self, k: ProcessKind) -> bool {
        k == ProcessKind::StandardHardware || self.pool.contains(&k)
    }
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Panel {
    #[default]
    Goals,
    Assets,
    Zones,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Navigation {
    pub level: u8,
    pub anchor: String,
    pub panel: Panel,
}

#[derive(Debug, Clone, Default)]
pub struct Context {
    pub ids: HashSet<String>,
    pub level: u8,
    pub title: String,
    pub total: f64,
    pub approved: usize,
}
fn link(id: &str) -> &str {
    id.rsplit_once("_v")
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|n| n.is_ascii_digit()))
        .map_or(id, |(p, _)| p)
}

impl Navigation {
    pub fn valid(&self, g: &AssemblyGraph) -> bool {
        self.level <= 3 && (self.level == 0 || g.part_by_id(&self.anchor).is_some())
    }

    fn context(&self, g: &AssemblyGraph) -> Context {
        let level = self.level.min(3);
        let Some(target) = g.part_by_id(&self.anchor).or_else(|| g.parts.first()) else {
            return Context::default();
        };
        // URDF parents identify links. A single link can have many visuals.
        // A 3MF component may have a parent without its own drawable mesh.
        let urdf = g.source_format.eq_ignore_ascii_case("urdf");
        let id_of = |p: &PartNode| {
            if urdf {
                link(&p.part_id).to_owned()
            } else {
                p.part_id.clone()
            }
        };
        let mut parents = HashMap::new();
        for p in &g.parts {
            if let Some(parent) = &p.parent_id {
                parents.insert(id_of(p), parent.clone());
            }
        }
        let chain = |p: &PartNode| {
            let mut route = vec![id_of(p)];
            while let Some(parent) = parents.get(route.last().unwrap()) {
                if route.contains(parent) {
                    break;
                }
                route.push(parent.to_owned());
            }
            route
        };
        let has_children: HashSet<&str> = parents.values().map(String::as_str).collect();
        let route = chain(target);
        let top_root = route.last().unwrap().as_str();
        let has_sub_branch = urdf && parents.values().any(|p| p.as_str() != top_root);
        let is_chassis_member = |r: &[String]| -> bool {
            has_sub_branch
                && r.last().map(String::as_str) == Some(top_root)
                && (r.len() == 1 || (r.len() == 2 && !has_children.contains(r[0].as_str())))
        };
        let target_is_chassis = is_chassis_member(&route);
        let root = if target_is_chassis {
            top_root
        } else if route.len() > 2 {
            route[route.len() - 2].as_str()
        } else if route.len() == 2 && urdf {
            route[0].as_str()
        } else {
            route[route.len() - 1].as_str()
        };
        let group = if target_is_chassis {
            route[0].as_str()
        } else {
            route.get(1).map_or(route[0].as_str(), String::as_str)
        };
        let hierarchy = route.len() > 1 || parents.values().any(|p| p == &route[0]);
        // Flat STLs and STEP lists do not assert kinematic parentage. Reuse
        // the process and manufacturing groups, and name them as such.
        let units = g
            .parts
            .iter()
            .filter(|p| p.assigned_process == target.assigned_process)
            .map(|p| p.unit_id.as_str())
            .collect::<HashSet<_>>();
        let mut c = Context {
            level,
            title: match level {
                0 => g.assembly_name.clone(),
                1 if hierarchy => format!("分支 {root}"),
                1 => format!("工艺组 {}", target.assigned_process.display_label()),
                2 if hierarchy => format!("部件 {group}"),
                2 => g
                    .units
                    .iter()
                    .find(|u| u.unit_id == target.unit_id)
                    .map(|u| u.display_name.clone())
                    .unwrap_or_else(|| target.unit_id.clone()),
                _ => target.display_name.clone(),
            },
            ..Default::default()
        };
        for p in &g.parts {
            let p_chain = chain(p);
            let included = match level {
                0 => true,
                1 if hierarchy && target_is_chassis => is_chassis_member(&p_chain),
                1 if hierarchy => p_chain.iter().any(|s| s == root),
                1 => units.contains(p.unit_id.as_str()),
                2 if hierarchy && target_is_chassis => id_of(p) == group,
                2 if hierarchy => {
                    p_chain.iter().any(|s| s == root)
                        && (id_of(p) == group
                            || p.parent_id.as_deref() == Some(group)
                            || id_of(p) == route[0])
                }
                2 => p.unit_id == target.unit_id,
                _ => target.part_id == p.part_id,
            };
            if included {
                c.ids.insert(p.part_id.clone());
                c.total += p.active_unit_cost();
                c.approved += usize::from(p.decision_state == DecisionState::Committed);
            }
        }
        c
    }
}

struct Pending {
    revision: String,
    target: Navigation,
    receiver: Receiver<Result<Vec<SpatialCommentPin>, String>>,
}

/// A temporary view belongs to the current document and is never saved
/// as a semantic zoom, an interface constraint or a manufacturing change.
pub struct Inspection {
    pub part: String,
    pub section: bool,
    pub plane: crate::model::Section,
    previous: String,
    group: String,
    camera: [f32; 5],
    pub(super) orthographic: bool,
    stage: TopStage,
}

#[derive(Default)]
pub struct Brief {
    pub inspection: Option<Inspection>,
    pub intent: Intent,
    pub view: Navigation,
    pub message: String,
    pub draft_pool: Option<Vec<ProcessKind>>,
    draft: Option<intake::Draft>,
    parse_error: String,
    pub reset_fields: bool,
    pub previous: Vec<String>,
    pub purchase_view: Option<(String,String)>,
    pending: Option<Pending>,
}
impl Brief {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn pool(&self) -> &[ProcessKind] {
        self.draft_pool.as_deref().unwrap_or(&self.intent.pool)
    }
}

impl StudioState {
    /// Confirm all input fields in one transaction. Explicitly selected pool
    /// restricts both solver candidates and manual process assignments.
    pub fn confirm_intent(
        &mut self,
        purpose: &str,
        load: &str,
        safety: &str,
        batch: &str,
        scale: &str,
        budget: &str,
    ) -> Result<(), String> {
        self.check_draft(purpose)?;
        let (shape, process) = self.brief.draft_locks();
        let mut locks = self.advisor_goal.locked_part_ids.clone();
        if process {
            locks.push(self.selected_part_id.clone());
        }
        let intent = Intent {
            purpose: purpose.trim().into(),
            pool: self.brief.pool().to_vec(),
            references: self.brief.intent.references.clone(),
        };
        intent.validate()?;
        let g = self.graph.as_ref().ok_or("请先导入模型")?;
        for id in &locks {
            let p = g.part_by_id(id).ok_or("锁定项不属于当前模型")?;
            if !intent.allows(p.assigned_process) {
                return Err(format!("{} 的锁定工艺不在求解池内", p.display_name));
            }
        }
        let mass = load
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| (0.01..=20.).contains(v))
            .ok_or("负载应为 0.01–20 kg")?;
        let target = safety
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| (1.0..=10.).contains(v))
            .ok_or("安全系数应为 1–10")?;
        let qty = batch
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|v| (1..=50000).contains(v))
            .ok_or("首批应为 1–50,000 台")?;
        let scale = scale
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|v| (qty..=50000).contains(v))
            .ok_or("放量数量不得小于首批或超过 50,000 台")?;
        let price = if budget.trim().is_empty() {
            0.
        } else {
            budget
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.)
                .ok_or("单台预算应为非负数")?
        };
        let pin = if shape {
            Some(self.preserve_shape(FORM)?)
        } else {
            None
        };
        if shape
            || process
            || self.brief.intent != intent
            || self.fea_load_kg != mass
            || self.advisor_goal.target_safety != target
            || self.batch_qty != qty
            || self.advisor_goal.scale_batch != scale
            || self.advisor_goal.budget_cap_cny != price
        {
            self.push_undo_snapshot();
            if self.brief.intent.pool != intent.pool {
                if let Some(g)=&mut self.graph {
                    for p in &mut g.parts {
                        if !intent.allows(p.assigned_process) {
                            p.decision_state=DecisionState::Exploring;
                            p.refresh_colors();
                        }
                    }
                }
            }
            self.brief.intent = intent;
            self.advisor_goal.locked_part_ids = locks;
            if let Some(p) = pin {
                self.datum_lock.pins.push(p);
            }
            self.change_load(mass);
            self.change_safety(target);
            self.batch_qty = qty;
            self.advisor_goal.scale_batch = scale;
            self.advisor_goal.budget_cap_cny = price;
            self.refresh_tco();
        }
        if shape {
            self.request_datums();
        }
        self.brief.clear_draft();
        self.brief.reset_fields = true;
        self.push_receipt(format!(
            "目标已确认 · {qty} → {scale} 台 · {mass} kg · {target}× · {} 种自制工艺",
            self.brief.intent.pool.len()
        ));
        Ok(())
    }

    pub fn apply_references(
        &mut self,
        revision: &str,
        assets: &[solid_ingest::references::Reference],
    ) -> Result<(), String> {
        if self.saving() || self.adapting() || self.delivery.busy() || self.reviewing_prints() {
            return Err("请等待当前提交完成".into());
        }
        if self.graph.is_none() || revision != self.engineering_fingerprint() {
            return Err("装配已改变，请重新核对参考资料".into());
        }
        solid_ingest::references::validate_set(assets)?;
        if self.brief.intent.references != assets {
            self.push_undo_snapshot();
            self.brief.intent.references = assets.to_vec();
            self.recompute_dirty_and_stale();
            self.push_receipt(format!(
                "已关联 {} 份参考资料 · 当前装配与采购数量不变",
                assets.len()
            ));
        }
        Ok(())
    }

    pub fn form_locked(&self) -> bool {
        self.datum_lock.pins.iter().any(|p| {
            p.part_id == self.selected_part_id
                && p.note == FORM
                && p.region.as_ref().is_some_and(|z| z.kind == Region::Preserve)
        })
    }
    pub fn toggle_form(&mut self) {
        let Some(p) = self.active_part() else {
            return;
        };
        let id = p.part_id.clone();
        if self.form_locked() {
            self.push_undo_snapshot();
            self.datum_lock
                .pins
                .retain(|p| p.part_id != id || p.note != FORM || p.applied);
            self.refresh_tco();
            self.push_receipt("已解除整件外形锁定");
            return;
        }
        match self.preserve_shape(FORM) {
            Ok(pin) => self.place_pin(pin),
            Err(e) => self.push_receipt(e),
        }
    }

    pub fn begin_inspection(&mut self, id: &str, section: bool) {
        let fdm = self.top_stage == TopStage::Adapt
            && self.adapt_sub_tab == AdaptSubTab::ProcessSim && self.adapt_process == AdaptProcess::Fdm
            && self.selected_part_id == id && matches!(self.fdm_preview(), FdmPreview::Blocked(_));
        let source = fdm || (self.selected_part_id == id &&
            (self.tooling_study_only() || self.preview_notice().is_some_and(|n| !n.busy)));
        if !(source || matches!(self.top_stage, TopStage::Import | TopStage::Allocate)) || self.brief.busy() {
            return;
        }
        let name = self.selected_part_id.clone();
        let active = self.brief.inspection.get_or_insert(Inspection {
            part: id.to_owned(),
            section,
            plane: Default::default(),
            previous: name,
            group: self.expanded_unit_id.clone(),
            stage: self.top_stage,
            orthographic: self.orthographic,
            camera: [
                self.cam_yaw,
                self.cam_pitch,
                self.cam_distance,
                self.cam_pan_x,
                self.cam_pan_y,
            ],
        });
        active.part = id.to_owned();
        active.plane = Default::default();
        active.section = section;
        self.cam_distance = if source { 5.4 } else { 6.35 };
        self.cam_pan_x = 0.;
        self.cam_pan_y = 0.;
    }
    pub fn inspecting(&self) -> Option<&Inspection> {
        self.brief
            .inspection
            .as_ref()
            .filter(|d| self.top_stage == d.stage && d.part == self.selected_part_id)
    }
    /// Checkpoints and UI preferences both refer to the view behind the
    /// temporary part inspection. Saving must leave the overlay interactive.
    pub(super) fn persistent_view(&self) -> (&str, [f32; 5]) {
        if let Some(overlay) = self.inspecting() {
            return (&overlay.previous, overlay.camera);
        }
        (
            &self.selected_part_id,
            [
                self.cam_yaw,
                self.cam_pitch,
                self.cam_distance,
                self.cam_pan_x,
                self.cam_pan_y,
            ],
        )
    }
    pub fn return_from_inspection(&mut self) {
        let Some(d) = self.brief.inspection.take() else {
            return;
        };
        if self.top_stage != d.stage || self.selected_part_id != d.part {
            return;
        }
        [
            self.cam_yaw,
            self.cam_pitch,
            self.cam_distance,
            self.cam_pan_x,
            self.cam_pan_y,
        ] = d.camera;
        self.orthographic = d.orthographic;
        self.selected_part_id = d.previous;
        self.expanded_unit_id = d.group;
        self.pending_camera_focus_part = None;
        // Inspecting a blocked print preview only changed the camera. Keep
        // unsaved filament, nozzle and other tuning controls intact.
        if d.stage == TopStage::Adapt {
            return;
        }
        self.restore_controls();
        self.refresh_v3_analyses();
    }
    pub fn viewport_context(&self) -> Context {
        if let Some(d) = self.inspecting() {
            return Context {
                level: 3,
                ids: [d.part.clone()].into_iter().collect(),
                title: d.part.clone(),
                ..Default::default()
            };
        }
        self.context()
    }

    pub fn context(&self) -> Context {
        self.graph
            .as_ref()
            .map(|g| self.brief.view.context(g))
            .unwrap_or_default()
    }
    pub fn set_panel(&mut self, panel: Panel) {
        self.brief.view.panel = panel;
        self.brief.message.clear();
        self.datum_lock.pin_mode_active = false;
    }

    fn active_navigation(&self) -> &Navigation {
        self.brief
            .pending
            .as_ref()
            .map(|p| &p.target)
            .unwrap_or(&self.brief.view)
    }

    fn zoom_siblings_for(&self, g: &AssemblyGraph, nav: &Navigation) -> Vec<(String, Vec<String>)> {
        let level = nav.level.min(3);
        if level == 0 || g.parts.len() <= 1 {
            return Vec::new();
        }
        let scope_ids = if level > 1 {
            let l1 = Navigation {
                level: 1,
                anchor: nav.anchor.clone(),
                panel: nav.panel,
            }
            .context(g)
            .ids;
            if l1.len() > 1 { Some(l1) } else { None }
        } else {
            None
        };
        let mut seen: HashSet<Vec<String>> = HashSet::new();
        let mut out = Vec::new();
        for p in &g.parts {
            if let Some(scope) = &scope_ids {
                if !scope.contains(&p.part_id) {
                    continue;
                }
            }
            let ctx = Navigation {
                level,
                anchor: p.part_id.clone(),
                panel: nav.panel,
            }
            .context(g);
            let mut key: Vec<String> = ctx.ids.into_iter().collect();
            key.sort();
            if !key.is_empty() && seen.insert(key.clone()) {
                out.push((p.part_id.clone(), key));
            }
        }
        out
    }

    /// 1-based `(current_index, total_siblings)` at the active semantic zoom level (`L1..=L3`).
    pub fn zoom_sibling_status(&self) -> Option<(usize, usize)> {
        let g = self.graph.as_ref()?;
        let nav = self.active_navigation();
        if nav.level == 0 {
            return None;
        }
        let sibs = self.zoom_siblings_for(g, nav);
        if sibs.is_empty() {
            return None;
        }
        let mut cur_key: Vec<String> = nav.context(g).ids.into_iter().collect();
        cur_key.sort();
        let idx = sibs.iter().position(|(_, k)| *k == cur_key).unwrap_or(0);
        Some((idx + 1, sibs.len()))
    }

    /// Step across sibling L1 branches (or L2/L3 members within the active branch).
    pub fn step_zoom_sibling(&mut self, delta: isize) {
        let Some(g) = self.graph.as_ref() else {
            return;
        };
        let nav = self.active_navigation().clone();
        if nav.level == 0 {
            return;
        }
        let sibs = self.zoom_siblings_for(g, &nav);
        if sibs.len() <= 1 {
            return;
        }
        let mut cur_key: Vec<String> = nav.context(g).ids.into_iter().collect();
        cur_key.sort();
        let cur = sibs.iter().position(|(_, k)| *k == cur_key).unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(sibs.len() as isize) as usize;
        let target_anchor = sibs[next].0.clone();
        self.zoom_to(nav.level, &target_anchor);
    }

    /// Select a part; if currently zoomed (`L1..=L3`) and the part sits outside
    /// the visible branch, switch the current zoom anchor directly to it.
    pub fn switch_zoom_anchor(&mut self, id: &str) {
        let nav = self.active_navigation().clone();
        if nav.level > 0 {
            let outside = self
                .graph
                .as_ref()
                .is_some_and(|g| !nav.context(g).ids.contains(id));
            if outside {
                self.zoom_to(nav.level, id);
                return;
            }
        }
        self.select_part(id);
    }

    /// Smart 3D double-click drill-down for `Import` / `Allocate`:
    /// - Skips redundant intermediate levels whose member set does not narrow.
    /// - Promotes directly to `L3` once a single part is isolated.
    /// - Opens `3 Adapt` immediately when already focused on a single part (or at `L3`).
    pub fn drill_part(&mut self, id: &str) {
        let Some(g) = self.graph.as_ref() else {
            return;
        };
        if g.part_by_id(id).is_none() {
            return;
        }
        if g.parts.len() <= 1 {
            self.open_part_process(id, None);
            return;
        }
        let cur = self.active_navigation().clone();
        let cur_ctx = cur.context(g);
        if cur.level >= 3 || (cur.level > 0 && cur_ctx.ids.len() == 1 && cur_ctx.ids.contains(id)) {
            self.open_part_process(id, None);
            return;
        }
        if cur.level > 0 && !cur_ctx.ids.contains(id) {
            let l1 = Navigation {
                level: 1,
                anchor: id.to_owned(),
                panel: cur.panel,
            }
            .context(g);
            let target_level = if l1.ids.len() <= 1 { 3 } else { 1 };
            self.zoom_to(target_level, id);
            return;
        }
        let mut next_level = 3u8;
        for cand_lvl in (cur.level + 1)..=3 {
            let cand = Navigation {
                level: cand_lvl,
                anchor: id.to_owned(),
                panel: cur.panel,
            }
            .context(g);
            if cand_lvl < 3 && cand.ids == cur_ctx.ids {
                continue;
            }
            next_level = if cand.ids.len() <= 1 { 3 } else { cand_lvl };
            break;
        }
        self.zoom_to(next_level, id);
    }

    pub fn zoom_to(&mut self, level: u8, id: &str) {
        self.brief.inspection = None;
        let Some(graph) = &self.graph else {
            return;
        };
        if level > 3 || level > 0 && graph.part_by_id(id).is_none() {
            return;
        }
        let target = Navigation {
            level,
            anchor: if level == 0 { String::new() } else { id.into() },
            panel: self.brief.view.panel,
        };
        self.brief.pending = None;
        if level == 0 {
            self.brief.view = target;
            self.brief.message.clear();
            if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                eprintln!("[studio-ready] zoom");
            }
            return;
        }
        let ctx = target.context(graph);
        let pairs = parent_pairs(graph, &ctx.ids, id);
        if pairs.is_empty() {
            self.apply_zoom(target, vec![]);
            return;
        }
        // No camera change or edit is published until the worker has checked
        // the same revision that the user clicked.
        let revision = self.engineering_fingerprint();
        let g = graph.clone();
        let pins = self.datum_lock.pins.clone();
        let modified = self
            .engineering
            .plans
            .iter()
            .filter(|(_, p)| {
                !p.walls.is_empty()
                    || p.allowance.is_some()
                    || p.applied.as_ref().is_some_and(|m| m.recipe.changes_mesh())
            })
            .map(|(id, _)| id.clone())
            .collect::<HashSet<_>>();
        let (tx, rx) = mpsc::channel();
        self.brief.pending = Some(Pending {
            revision,
            target,
            receiver: rx,
        });
        self.brief.message = "正在核对父子装配面…".into();
        std::thread::spawn(move || {
            let _ = tx.send(measure(&g, &pairs, &pins, &modified));
            makepad_widgets::SignalToUI::set_ui_signal();
        });
    }
    fn apply_zoom(&mut self, mut target: Navigation, locks: Vec<SpatialCommentPin>) {
        let count = locks.len();
        if count > 0 {
            self.push_undo_snapshot();
            self.datum_lock.pins.extend(locks);
            self.refresh_tco();
        }
        self.selected_part_id = target.anchor.clone();
        self.expanded_unit_id = self.active_part().map(|p| p.unit_id.clone()).unwrap_or_default();
        self.restore_controls();
        target.panel = self.brief.view.panel;
        self.brief.view = target;
        let ctx = self.context();
        let frozen = self
            .datum_lock
            .pins
            .iter()
            .filter(|p| {
                ctx.ids.contains(&p.part_id) && p.region.as_ref().is_some_and(|z| z.kind == Region::Interface)
            })
            .count();
        self.brief.message = if count > 0 {
            format!("已冻结 {count} 个配合面 · 可撤销")
        } else if frozen > 0 {
            format!("当前范围有 {frozen} 个冻结面")
        } else {
            "未找到可确认的配合面，可手动冻结".into()
        };
        let subtotal = if ctx.ids.iter().all(|id| self.graph.as_ref()
            .and_then(|g| g.part_by_id(id)).is_some_and(|p| p.metrics.printable_solid())) {
            format!("¥{:.2}", ctx.total)
        } else {
            "待估".into()
        };
        self.push_receipt(format!(
            "L{} · {} 件 · 单台 {subtotal} · {}",
            ctx.level,
            ctx.ids.len(),
            self.brief.message
        ));
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            eprintln!("[studio-ready] zoom");
        }
    }

    pub(super) fn poll_zoom(&mut self) -> bool {
        let Some(p) = &self.brief.pending else {
            return false;
        };
        let result = match p.receiver.try_recv() {
            Ok(data) => data,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("接口检测中断".into()),
        };
        let pending = self.brief.pending.take().unwrap();
        if pending.revision != self.engineering_fingerprint()
            || self.saving()
            || self.close_guard_open
            || !matches!(self.top_stage, TopStage::Import | TopStage::Allocate)
        {
            self.brief.message = "工作区已更改，请重新选择层级".into();
        } else {
            match result {
                Ok(locks) => self.apply_zoom(pending.target, locks),
                Err(e) => {
                    self.apply_zoom(pending.target, vec![]);
                    self.brief.message = e.clone();
                    self.push_receipt(e);
                }
            }
        }
        true
    }
}

fn parent_pairs(g: &AssemblyGraph, ids: &HashSet<String>, anchor: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (i, a) in g.parts.iter().enumerate() {
        for (j, b) in g.parts.iter().enumerate().skip(i + 1) {
            let boundary = ids.contains(&a.part_id) != ids.contains(&b.part_id);
            let direct = a.parent_id.as_deref() == Some(link(&b.part_id))
                || b.parent_id.as_deref() == Some(link(&a.part_id));
            if !(boundary || direct && (a.part_id == anchor || b.part_id == anchor)) {
                continue;
            }
            if (0..3).any(|k| {
                a.metrics.bbox_min_mm[k] > b.metrics.bbox_max_mm[k] + 0.25
                    || b.metrics.bbox_min_mm[k] > a.metrics.bbox_max_mm[k] + 0.25
            }) {
                continue;
            }
            out.push((i, j));
        }
    }
    out
}
fn measure(
    g: &AssemblyGraph,
    pairs: &[(usize, usize)],
    pins: &[SpatialCommentPin],
    modified: &HashSet<String>,
) -> Result<Vec<SpatialCommentPin>, String> {
    use solid_moldflow::{bvh_undercut::TriMeshMm, datum_lock::interface_faces};
    let mut frozen = HashSet::new();
    let mut marks = Vec::new();
    let mut seq = pins.iter().map(|p| p.pin_num).max().unwrap_or(0);
    for pin in pins {
        if let (Some(id), Some(z)) = (pin.face_id, &pin.region) {
            if z.kind == Region::Interface {
                frozen.insert((pin.part_id.clone(), id));
            }
        }
    }
    let mut cache = HashMap::new();
    for &(i, j) in pairs {
        for k in [i, j] {
            if cache.contains_key(&k) {
                continue;
            }
            let p = &g.parts[k];
            let raw = spatial::triangles(p)?;
            let digest = modified
                .contains(&p.part_id)
                .then(|| solid_geometry::dfm::digest(&raw));
            let mesh = TriMeshMm::from_tris(raw.into_iter().map(|t| t.map(|v| v.map(f64::from))).collect())?;
            cache.insert(k, (mesh, digest));
        }
        let a = &cache[&i].0;
        let b = &cache[&j].0;
        for hits in interface_faces(a, b) {
            for (k, mate, (face_id, pos)) in [(i, j, hits.first), (j, i, hits.second)] {
                let part = &g.parts[k];
                if !frozen.insert((part.part_id.clone(), face_id)) {
                    continue;
                }
                let (data, digest) = &cache[&k];
                let face = data.tris[face_id].map(|p| p.map(|x| x as f32));
                let xyz = pos.map(|x| x as f32);
                if !solid_geometry::contains(&face, xyz) {
                    return Err("接口测点不在原始面内，请手动标注".into());
                }
                seq = seq.checked_add(1).ok_or("标注编号超限")?;
                let from_step = pins
                    .iter()
                    .filter(|p| p.part_id == part.part_id && p.applied)
                    .count();
                let note = format!(
                    "自动冻结 · ↔ {} · 间隙 {:.3} mm",
                    g.parts[mate].display_name, hits.gap_mm
                );
                marks.push(SpatialCommentPin {
                    pin_num: seq,
                    part_id: part.part_id.clone(),
                    part_name: part.display_name.clone(),
                    world_pos: xyz,
                    face_id: Some(face_id),
                    region: Some(Zone {
                        from_step,
                        kind: Region::Interface,
                        xyz,
                        radius_mm: 0.01,
                        face,
                    }),
                    offset: None,
                    surface_digest: digest.clone(),
                    note,
                    applied: false,
                });
            }
        }
    }
    Ok(marks)
}

/// Index the current manufactured geometry, including any applied edits.
/// This is a visual comparison only. A matching grid hash cannot authorize
/// a source substitution. Linking a STEP still requires full surface tests.
pub fn geometry_index(
    parts: &[PartNode],
    regions: &HashSet<String>,
    components: &mut solid_ingest::references::matching::ComponentIndex,
) -> HashMap<String, Vec<String>> {
    let mut by_sha: HashMap<String, Vec<String>> = HashMap::new();
    for p in parts {
        let Ok(points) = spatial::triangles(p) else {
            continue;
        };
        let faces = points
            .iter()
            .map(|tri| tri.map(|p| p.map(f64::from)))
            .collect::<Vec<_>>();
        let hash = solid_ingest::assembly::compute_tris_geometry_sha256(&faces);
        if regions.contains(&p.part_id) {
            components.add(&p.part_id, &faces);
        }
        by_sha.entry(hash).or_default().push(p.part_id.clone());
    }
    by_sha
}
