//! One background comparison per selected mesh/resin. Dragging a gate
//! re-solves only the active layout. Mouse-up commits a single undo record.
use super::*;
use solid_domain::mold_inputs::{combined_tool, MoldInputs, ToolMetal};
use solid_moldflow::surface_fill::{self as flow, Gate, Layout, Plan, Solution, Surface};
use std::{collections::BTreeMap, sync::Arc};
pub(super) type Layouts = BTreeMap<String, Plan>;

#[derive(serde::Serialize, serde::Deserialize, Default, Copy, Clone, Debug, PartialEq, Eq)]
pub enum FillField {
    #[default]
    Arrival,
    Temperature,
    Pressure,
    Meetings,
    VentReview,
}

#[derive(Clone, Debug)]
pub struct FillPreview {
    pub key: String,
    pub surface: Arc<Surface>,
    pub results: Vec<Arc<Solution>>,
    pub layout: Layout,
    pub generation: u64,
}
impl FillPreview {
    pub fn selected(&self) -> &Solution {
        &self.results[self.layout.selected]
    }
    pub fn gates(&self) -> &[Gate] {
        &self.layout.gates[self.layout.selected]
    }
    pub fn percentage(&self, t: f32) -> f32 {
        self.surface.coverage(self.selected(), t) * 100.
    }
    pub fn range(&self, field: FillField) -> (f32, f32, &'static str) {
        let s = self.selected();
        let m = &s.metrics;
        match field {
            FillField::Arrival => (0., m.arrival_max_s as f32, "s"),
            FillField::Temperature => (m.lowest_front_c as f32, m.melt_c as f32, "°C"),
            FillField::Pressure => (0., s.scalars.iter().map(|s| s[2]).fold(0., f32::max), "MPa"),
            FillField::Meetings => (0., m.weld_length_mm as f32, "mm"),
            FillField::VentReview => (s.fronts.late_start_s, m.arrival_max_s as f32, "s"),
        }
    }
    fn plan(&self) -> Plan {
        let m = &self.selected().metrics;
        Plan {
            mesh_sha256: self.surface.mesh_sha256.clone(),
            layout: self.layout.clone(),
            material_id: m.material_id.clone(),
            cavities: m.cavities,
            quote: m.quote(),
            thermal: m.thermal,
        }
    }
}
/// Bind an Octos proposal to the exact solution the operator reviewed.
/// Arc identity also invalidates proposals on an undo/reload of that solution.
#[derive(Clone, Debug)]
pub(super) struct GateEdit {
    source: Arc<FillPreview>,
    result: Arc<FillPreview>,
    pub(super) detail: String,
}

#[derive(Default)]
pub(super) struct Job {
    key: String,
    rx: Option<Receiver<Result<FillPreview, String>>>,
    live: Option<Arc<FillPreview>>,
    before_drag: Option<Arc<FillPreview>>,
    error: String,
    pub(super) field: FillField,
}
fn compare(
    key: String,
    p: PartNode,
    resin: String,
    cavities: u8,
    tool: ToolMetal,
    conformal: bool,
    saved: Option<Plan>,
) -> Result<FillPreview, String> {
    let surface = Arc::new(Surface::new(super::spatial::triangles(&p)?)?);
    let layout = match saved {
        Some(plan) if plan.mesh_sha256 == surface.mesh_sha256 => plan.layout,
        _ => surface.layout()?,
    };
    let results = surface
        .compare_studies(&resin, cavities, &layout, tool, conformal)?
        .into_iter()
        .map(Arc::new)
        .collect();
    Ok(FillPreview {
        key,
        surface,
        layout,
        results,
        generation: 0,
    })
}

impl StudioState {
    fn fill_key(&self) -> Option<String> {
        let p = self.active_part()?;
        Some(format!(
            "{}|{}|{}|{}|{:?}|{}",
            p.part_id,
            p.meshbin_path,
            self.mold.material_id,
            self.mold.cavities,
            self.mold.steel,
            self.mold.conformal()
        ))
    }
    pub fn fill_preview(&self) -> Option<&Arc<FillPreview>> {
        let v = self.filling.live.as_ref()?;
        (v.key == self.fill_key()?).then_some(v)
    }
    pub fn flow_selected(&self) -> bool {
        let Some(v) = self.fill_preview() else {
            return false;
        };
        self.filling.before_drag.is_none()
            && v.selected().metrics.warning.is_empty()
            && self
                .engineering
                .layouts
                .get(&self.selected_part_id)
                .is_some_and(|p| {
                    p.layout == v.layout
                        && p.mesh_sha256 == v.surface.mesh_sha256
                        && p.cavities == self.mold.cavities
                        && p.material_id == self.mold.material_id
                        && p.rate(self.mold.steel.metal(), self.mold.conformal())
                            == Some(v.selected().metrics.quote())
                        && p.quote == v.selected().metrics.quote()
                })
    }
    pub(super) fn mold_inputs(&self, id: &str) -> MoldInputs {
        MoldInputs {
            tool: self.mold.steel.metal(),
            cavities: self.mold.cavities,
            feed: self.engineering.layouts.get(id).and_then(Plan::feed),
        }
    }

    pub(super) fn stale_mold_rate(&self, id: &str) -> bool {
        self.engineering.layouts.get(id).is_some_and(|p| {
            p.cavities != self.mold.cavities
                || p.material_id != self.mold.material_id
                || p.rate(self.mold.steel.metal(), self.mold.conformal()) != Some(p.quote)
        })
    }

    pub(super) fn stale_mold_part(&self) -> Option<String> {
        self.graph
            .as_ref()?
            .parts
            .iter()
            .find(|p| p.assigned_process == ProcessKind::Mold && self.stale_mold_rate(&p.part_id))
            .map(|p| p.display_name.clone())
    }

    pub(super) fn mold_method(&self, id: &str) -> MoldVariant {
        self.engineering.plans.get(id).map(|p| p.mold).unwrap_or_default()
    }

    pub fn mold_variant_quote(&self, p: &PartNode, variant: MoldVariant) -> (f64, f64) {
        let combined = self.graph.as_ref().is_some_and(|g| {
            g.units
                .iter()
                .any(|u| u.unit_id == p.unit_id && u.locked_indivisible && u.part_ids.len() > 1)
        });
        let [piece, runner] = p.fill_quote.unwrap_or_else(|| [self.mold.budget_piece(p), 0.]);
        let tool = combined_tool(self.mold.tool_price(p, variant), runner, combined);
        let count = solid_domain::mold_inputs::sets(
            self.mold.steel.metal().capacity(self.mold.cavities),
            self.batch_qty as f64,
        );
        solid_geometry::machining::quote(true, piece, tool * count, self.batch_qty as f64)
    }

    pub(super) fn refresh_fill_prices(&mut self) {
        let Some(g) = self.graph.as_mut() else { return };
        for p in &mut g.parts {
            let rate = self.engineering.layouts.get_mut(&p.part_id).and_then(|plan| {
                if plan.material_id != self.mold.material_id
                    || plan.cavities != self.mold.cavities
                    || !super::spatial::triangles(p)
                        .is_ok_and(|ts| solid_geometry::dfm::digest(&ts) == plan.mesh_sha256)
                {
                    return None;
                }
                plan.quote = plan.rate(self.mold.steel.metal(), self.mold.conformal())?;
                Some(plan.quote)
            });
            let variant = self
                .engineering
                .plans
                .get(&p.part_id)
                .map(|v| v.mold)
                .unwrap_or_default();
            self.mold.price_part(p, variant, rate);
        }
    }
    pub(super) fn poll_fill(&mut self) -> bool {
        if self.top_stage != TopStage::Adapt
            || self.adapt_process != AdaptProcess::Mold
            || self.adapt_sub_tab != AdaptSubTab::ProcessSim
            || self.mold.sub_mode != MoldSubMode::Moldflow
        {
            if let Some(before) = self.filling.before_drag.take() {
                self.filling.live = Some(before);
            }
            return false;
        }
        let Some(key) = self.fill_key() else {
            return false;
        };
        if key != self.filling.key {
            let part = self.active_part().unwrap().clone();
            let resin = self.mold.material_id.clone();
            let plan = self.engineering.layouts.get(&part.part_id).cloned();
            let cavities = self.mold.cavities;
            let tool = self.mold.steel.metal();
            let conformal = self.mold.conformal();
            let (tx, rx) = mpsc::channel();
            self.filling = Job {
                key: key.clone(),
                rx: Some(rx),
                field: self.filling.field,
                ..Default::default()
            };
            std::thread::spawn(move || {
                let _ = tx.send(compare(key, part, resin, cavities, tool, conformal, plan));
                SignalToUI::set_ui_signal();
            });
            return true;
        }
        let Some(rx) = &self.filling.rx else {
            return false;
        };
        let ev = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err("充模求解中断".into()),
        };
        self.filling.rx = None;
        match ev {
            Ok(v) => {
                self.filling.live = Some(Arc::new(v));
                if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                    eprintln!("[studio-ready] fill");
                }
            }
            Err(e) => self.filling.error = e,
        }
        true
    }
    pub fn fill_field(&self) -> FillField {
        self.filling.field
    }
    pub fn set_fill_field(&mut self, field: FillField) {
        self.filling.field = field;
    }
    pub fn fill_cost(&self, i: usize) -> Option<f64> {
        self.solution_cost(self.fill_preview()?.results.get(i)?)
    }
    fn solution_cost(&self, solution: &Solution) -> Option<f64> {
        let p = self.active_part()?;
        let combined = self
            .graph
            .as_ref()?
            .units
            .iter()
            .any(|u| u.unit_id == p.unit_id && u.locked_indivisible && u.part_ids.len() > 1);
        let base = p.quote_for(ProcessKind::Mold)?.tooling_cost_cny;
        let m = &solution.metrics;
        Some(m.estimated_cost(self.batch_qty, base, combined, p.mold_capacity))
    }
    pub fn fill_label(&self) -> String {
        let Some(f) = self.fill_preview() else {
            return if self.filling.error.is_empty() {
                "正在求解四组浇口".into()
            } else {
                self.filling.error.clone()
            };
        };
        let m = &f.selected().metrics;
        format!(
            "G{} · 表面覆盖 {:.1}% · {:.3}/{:.3} s",
            f.layout.selected,
            f.percentage(self.mold.phase_t),
            m.arrival_max_s * self.mold.phase_t as f64,
            m.arrival_max_s
        )
    }
    pub fn fill_detail(&self) -> String {
        let Some(f) = self.fill_preview() else {
            return self.fill_label();
        };
        let m = &f.selected().metrics;
        let i = f.layout.selected;
        let note = if !self.filling.error.is_empty() {
            &self.filling.error
        } else if !m.warning.is_empty() {
            &m.warning
        } else if self.filling.before_drag.is_some() {
            "拖动中 · 释放后重算冷却与报价"
        } else if self.stale_mold_rate(&self.selected_part_id) {
            "输入已变 · 请重新选择浇口"
        } else if self.flow_selected() {
            "当前零件已采用"
        } else {
            "点击方案采用，拖动圆点改浇口"
        };
        let delta = self.fill_cost(i).unwrap_or_default() - self.fill_cost(0).unwrap_or_default();
        let fronts = &f.selected().fronts;
        if self.fill_field() == FillField::VentReview {
            if let Some(zone) = fronts.vent_review.first() {
                let [x, y, z] = zone.point_mm;
                return format!("最后 10% 时间 · {} 个排气复核区\n最大区 {:.2} mm² · 末点 {:.3} s\n面 #{} · ({x:.1}, {y:.1}, {z:.1}) mm\n表面晚填区，未求解气体压力\n{note}",
                    fronts.vent_review.len(), zone.area_mm2, zone.arrival_s, zone.face);
            }
        } else if self.fill_field() == FillField::Meetings {
            return format!("G{i} · 流动前沿汇合线 {:.2} mm\n{} 段 · {} 个浇口 · {:.1} mm/s\n只显示不同浇口的前沿交界\n表面估算，熔接强度待验证\n{note}",
                m.weld_length_mm, fronts.meetings.len(), f.gates().len(), fronts.graph_speed_mm_s);
        }
        format!("{} · {} 穴 · 相对 G0 {:+.2} 元\n流长 {:.1} mm · 等效壁厚 {:.2} mm\n注射 {:.2} MPa · 锁模 {:.2} t\n前沿 {:.1}–{:.1} °C · 汇合线 {:.1} mm\n{note}",
            flow::LABELS[i],m.cavities,delta,m.travel_mm,f.surface.thickness_mm,m.pressure_mpa,m.clamp_t,
            m.lowest_front_c,m.melt_c,m.weld_length_mm)
    }
    pub fn fill_option(&self, i: usize) -> String {
        let Some(v) = self.fill_preview() else {
            return flow::LABELS[i].into();
        };
        let m = &v.results[i].metrics;
        if m.thermal.is_none() {
            return format!("{} · 拖动中 · 报价待重算", flow::LABELS[i]);
        }
        format!(
            "{} · {:.2}s · {:.2}t · ¥{:.2}",
            flow::LABELS[i],
            m.arrival_max_s,
            m.clamp_t,
            self.fill_cost(i).unwrap_or_default()
        )
    }
    fn accept_layout(&mut self) {
        let Some(v) = self.fill_preview() else {
            return;
        };
        let plan = v.plan();
        let id = self.selected_part_id.clone();
        if self.engineering.layouts.get(&id).is_some_and(|p| {
            p.layout == plan.layout
                && p.mesh_sha256 == plan.mesh_sha256
                && p.material_id == plan.material_id
                && p.cavities == plan.cavities
                && p.quote == plan.quote
                && p.thermal == plan.thermal
        }) {
            return;
        }
        self.push_undo_snapshot();
        let candidate = plan.layout.selected;
        self.engineering.layouts.insert(id.clone(), plan);
        if let Some(g) = self.graph.as_mut() {
            if g.part_by_id(&id)
                .is_some_and(|p| p.assigned_process == ProcessKind::Mold)
            {
                let _ = g.assign_member(&id, ProcessKind::Mold, DecisionState::Exploring, false);
            }
        }
        self.refresh_tco();
        self.push_receipt(format!(
            "已更新 G{candidate} 浇口 · 单件估算 ¥{:.2} · 表面流动估算",
            self.fill_cost(candidate).unwrap_or_default()
        ));
    }
    pub fn select_fill_layout(&mut self, i: usize) {
        if i >= 4 || self.fill_preview().is_none() {
            return;
        }
        self.filling.before_drag = None;
        self.filling.error.clear();
        let v = Arc::make_mut(self.filling.live.as_mut().unwrap());
        v.layout.selected = i;
        v.generation += 1;
        self.accept_layout();
    }
    fn editing_gates(&self) -> bool {
        self.top_stage == TopStage::Adapt
            && self.adapt_process == AdaptProcess::Mold
            && self.adapt_scope == AdaptScopeMode::SinglePart
            && self.adapt_sub_tab == AdaptSubTab::ProcessSim
            && self.mold.sub_mode == MoldSubMode::Moldflow
    }

    fn gate_result(
        &self,
        current: &FillPreview,
        gate: usize,
        face: usize,
        xyz: [f32; 3],
        finished: bool,
    ) -> Result<FillPreview, String> {
        let i = current.layout.selected;
        let mut gates = current.gates().to_vec();
        let target = gates.get_mut(gate).ok_or("当前方案没有该浇口")?;
        target.face = face;
        target.point_mm = xyz;
        let solution = if finished {
            current.surface.study(
                &self.mold.material_id,
                self.mold.cavities,
                i,
                &gates,
                self.mold.steel.metal(),
                self.mold.conformal(),
            )
        } else {
            current
                .surface
                .solve(&self.mold.material_id, self.mold.cavities, i, &gates)
        }?;
        let mut next = current.clone();
        next.results[i] = Arc::new(solution);
        next.layout.gates[i] = gates;
        next.generation += 1;
        Ok(next)
    }

    pub(super) fn prepare_gate(&self, n: usize, xyz: [f32; 3]) -> Result<GateEdit, String> {
        if !self.editing_gates() {
            return Err("请在单件注塑的模流页选择浇口方案。".into());
        }
        if self.filling.before_drag.is_some() {
            return Err("请先完成当前浇口拖动。".into());
        }
        let source = self.fill_preview().ok_or("请等待当前零件的充模估算完成。")?;
        let index = n.checked_sub(1).ok_or("浇口编号从 1 开始")?;
        let gate = source.gates().get(index).ok_or("当前方案没有该浇口")?;
        let [x, y, z] = gate.point_mm;
        if gate.point_mm == xyz {
            return Err("该浇口已在指定位置。".into());
        }
        let face = source
            .surface
            .original
            .iter()
            .position(|t| solid_geometry::contains(t, xyz))
            .ok_or("坐标不在当前模型表面，请按原始 XYZ 输入毫米坐标。")?;
        let result = Arc::new(self.gate_result(source, index, face, xyz, true)?);
        let before = self.solution_cost(source.selected()).ok_or("缺少原方案价格")?;
        let after = self.solution_cost(result.selected()).ok_or("缺少新方案价格")?;
        let a = &source.selected().metrics;
        let b = &result.selected().metrics;
        let [nx, ny, nz] = xyz;
        let detail=format!(
            "G{} · 浇口 {n} · XYZ mm\n({x}, {y}, {z}) → ({nx}, {ny}, {nz})\n充模 {:.3} → {:.3} s · 锁模 {:.2} → {:.2} t\n单件估算 ¥{before:.2} → ¥{after:.2}{}",
            source.layout.selected,a.arrival_max_s,b.arrival_max_s,a.clamp_t,b.clamp_t,
            if b.warning.is_empty(){String::new()}else{format!("\n{}",b.warning)}
        );
        Ok(GateEdit {
            source: source.clone(),
            result,
            detail,
        })
    }

    pub(super) fn confirm_gate(&mut self, edit: GateEdit) -> Result<(), String> {
        if !self.editing_gates()
            || self.filling.before_drag.is_some()
            || self.fill_preview().is_none_or(|v| !Arc::ptr_eq(v, &edit.source))
        {
            return Err("模流方案或浇口已改变，请重新输入。".into());
        }
        self.mold.playing = false;
        self.filling.error.clear();
        self.filling.live = Some(edit.result);
        self.accept_layout();
        Ok(())
    }

    pub fn move_fill_gate(&mut self, key: &str, gate: usize, hit: Option<(usize, [f32; 3])>, finished: bool) {
        if !self.editing_gates()
            || self
                .fill_preview()
                .is_none_or(|v| v.key != key || gate >= v.gates().len())
        {
            return;
        }
        self.mold.playing = false;
        if self.filling.before_drag.is_none() {
            self.filling.before_drag = self.filling.live.clone();
        }
        let result = if let Some((face, point_mm)) = hit {
            let current = self.fill_preview().unwrap();
            self.gate_result(current, gate, face, point_mm, finished)
        } else {
            Err("浇口必须落在零件表面".into())
        };
        match result {
            Ok(next) => {
                self.filling.live = Some(Arc::new(next));
                self.filling.error.clear();
                if finished {
                    self.filling.before_drag = None;
                    self.accept_layout();
                }
            }
            Err(e) => {
                self.filling.error = e.clone();
                if finished {
                    self.filling.live = self.filling.before_drag.take();
                    self.push_receipt(format!("{e} · 位置未更改"));
                }
            }
        }
    }
}
