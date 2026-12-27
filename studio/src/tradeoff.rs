//! A frontier point is a proposal. Reconstruct its full member list from
//! the engine response, reprice it and verify the load study before review.
//! Only the explicit confirmation can replace the live design.
use super::engineering::ADVISE;
use super::*;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq)]
pub enum Axis {
    #[default]
    Batch,
    Score,
    Displacement,
}
impl Axis {
    fn group(self) -> &'static str {
        match self {
            Self::Batch => "",
            Self::Score => "quality_frontier",
            Self::Displacement => "stiffness_frontier",
        }
    }
    fn value(self) -> &'static str {
        if self == Self::Displacement {
            "max_member_disp_mm"
        } else {
            "composite_score"
        }
    }
}

#[derive(Default)]
pub(super) struct Explorer {
    pub revision: String,
    pub axis: Axis,
    points: Vec<[f64; 2]>,
    pub selected: Option<usize>,
    pub preview: Option<OptimizerPlan>,
    trace: TraceView,
    dimensions: [f64; 6],
    score: f64,
    reveal: bool,
}

#[derive(Default, Clone)]
pub struct TradePlot {
    pub axis: Axis,
    pub points: Vec<[f64; 2]>,
    pub selected: Option<usize>,
    pub limit_mm: Option<f64>,
}

fn amount(v: &Value) -> Result<f64, String> {
    v.as_f64()
        .filter(|x| x.is_finite() && *x >= 0.)
        .ok_or("工艺分析缺少有效数值".into())
}

impl StudioState {
    pub fn trade_plot(&self) -> TradePlot {
        let e = &self.engineering.explorer;
        if e.axis == Axis::Batch || self.current_report(ADVISE).is_none() {
            return TradePlot::default();
        }
        let mut limits = self
            .graph
            .iter()
            .flat_map(|g| &g.parts)
            .filter(|p| !p.metrics.is_tiny_hardware)
            .map(|p| self.load_case(&p.part_id).max_deflection_mm);
        let limit_mm = limits.next().filter(|v| limits.all(|x| (x - v).abs() < 1e-6));
        TradePlot {
            axis: e.axis,
            points: e.points.clone(),
            selected: e.selected,
            limit_mm,
        }
    }

    pub fn trade_scores(&self) -> Option<(f64, [f64; 6])> {
        let e = &self.engineering.explorer;
        e.preview.as_ref()?;
        self.current_report(ADVISE)?;
        Some((e.score, e.dimensions))
    }

    pub fn take_trade_reveal(&mut self) -> bool {
        std::mem::take(&mut self.engineering.explorer.reveal)
            && self.top_stage == TopStage::Allocate
            && self.current_report(ADVISE).is_some()
    }

    pub(super) fn stop_trade_preview(&mut self) {
        let e = &mut self.engineering.explorer;
        e.preview = None;
        e.selected = None;
        e.reveal = false;
    }

    pub(super) fn advisor_preview(&mut self, v: &Value) -> Result<String, String> {
        let count = v["quality_frontier"].as_array().ok_or("缺少可行前沿")?.len();
        let best = count.checked_sub(1).ok_or("没有达标的候选工艺")?;
        let e = self.trade_explorer(v, Axis::Score, best)?;
        let cost = e.points[best][0];
        if (cost - amount(&v["unit_cost_cny"])?).abs() > 0.005
            || (e.score - amount(&v["overall_composite_score"])?).abs() > 0.0051
            || !v["parts"].as_array().is_some_and(|a| {
                a.iter()
                    .enumerate()
                    .all(|(i, r)| r["chosen_process"] == v["quality_frontier"][best]["processes"][i])
            })
        {
            return Err("推荐工艺与可行前沿不一致".into());
        }
        if let Some(r) = &mut self.optimizer_result {
            r.review_idx = None;
        }
        self.engineering.explorer = e;
        let msg = format!(
            "{} 台 · {count} 组可行方案 · 推荐 ¥{cost:.2}/台 · 请预览差异后确认",
            self.batch_qty
        );
        self.push_chat(false, msg.clone());
        Ok(msg)
    }

    fn trade_explorer(&self, v: &Value, axis: Axis, index: usize) -> Result<Explorer, String> {
        let current = self.graph.as_ref().ok_or("请先载入模型")?;
        let mut candidate = current.clone();
        let cap = self.advisor_goal.budget_cap_cny;
        let revision = self.engineering_fingerprint();
        if v["studio_revision"] != revision || v["initial_batch"] != self.batch_qty || v["feasible"] != true {
            return Err("方案已过期，请重新计算".into());
        }
        let rows = v[axis.group()].as_array().ok_or("缺少工艺权衡")?;
        let row = rows.get(index).ok_or("没有可比较的方案")?;
        let points = rows
            .iter()
            .map(|r| Ok([amount(&r["unit_cost_cny"])?, amount(&r[axis.value()])?]))
            .collect::<Result<Vec<_>, String>>()?;
        if points.iter().any(|p| cap > 0. && p[0] > cap)
            || !points.windows(2).all(|pair| {
                pair[0][0] < pair[1][0]
                    && if axis == Axis::Score {
                        pair[0][1] < pair[1][1]
                    } else {
                        pair[0][1] > pair[1][1]
                    }
            })
        {
            return Err("前沿包含超预算或受支配的方案".into());
        }

        let members = v["parts"].as_array().ok_or("推荐缺少零件")?;
        let processes = row["processes"].as_array().ok_or("缺少工艺列表")?;
        if members.len() != current.parts.len() || members.len() != processes.len() || members.is_empty() {
            return Err("推荐的零件清单不完整".into());
        }
        let mut options = HashMap::new();
        for r in v["feasible_options"].as_array().ok_or("缺少候选工艺校核")? {
            let key = (
                r["part_id"].as_str().ok_or("零件无编号")?,
                r["process"].as_str().ok_or("工艺无编号")?,
            );
            if options.insert(key, r).is_some() {
                return Err("候选工艺重复".into());
            }
        }
        let mut assignments = Vec::new();
        let mut stress = HashMap::new();
        let mut dimensions = [0.; 6];
        let mut peak = 0.0_f64;
        let (mut total, mut tooling, mut score) = (0., 0., 0.);
        for (p, k) in members.iter().zip(processes) {
            let engine_id = p["part_id"].as_str().ok_or("零件无编号")?;
            let (id, _) = self
                .workspace
                .part_map
                .iter()
                .find(|(_, b)| *b == engine_id)
                .ok_or("候选中有其他模型的零件")?;
            let name = k.as_str().ok_or("缺少工艺")?;
            let kind = ProcessKind::from_str_loose(name);
            if kind.wire_key() != name
                || !self.brief.intent.allows(kind)
                || p["eliminated"]
                    .as_array()
                    .is_none_or(|a| a.iter().any(|e| e["process"] == name))
            {
                return Err(format!("{} 工艺不满足当前约束", id));
            }
            let option = options.get(&(engine_id, name)).ok_or("候选工艺没有通过校核")?;
            assignments.push((id.clone(), kind));
            if kind != ProcessKind::StandardHardware {
                let s: [f32; 4] =
                    serde_json::from_value(option["stress"].clone()).map_err(|_| "缺少静载数据")?;
                peak = peak.max(s[3] as f64);
                stress.insert(id.clone(), s);
            }
            total += amount(&option["unit_cost_cny"])?;
            tooling += amount(&option["tooling_cost_cny"])?;
            score += amount(&option["composite_score"])?;
            for (i, x) in dimensions.iter_mut().enumerate() {
                *x += amount(&option["dimensions"][i])?;
            }
        }
        score /= members.len() as f64;
        for x in &mut dimensions {
            *x /= members.len() as f64;
        }
        candidate.apply_plan(&assignments, &self.advisor_goal.locked_part_ids)?;
        let cost = candidate.rollup.total_unit_cost_cny;
        if (total - cost).abs() > 0.005
            || (cost - points[index][0]).abs() > 0.005
            || (tooling - candidate.rollup.total_tooling_cny).abs() > 0.005
            || (score - amount(&row["composite_score"])?).abs() > 1e-5
        {
            return Err("报价、模费或评分与候选工艺不一致".into());
        }
        let (min_fos, load_note) = if stress.is_empty() {
            (0., "仅采购件 · 无自制件静载校核".into())
        } else {
            let report = self.assess(&stress)?;
            if !report.all_safe || (peak - amount(&row["max_member_disp_mm"])?).abs() > 1e-5 {
                return Err("候选工艺未通过当前静载与变形约束".into());
            }
            (
                report.weakest_fos,
                format!(
                    "{} kg · 各件独立校核\n最低安全系数 {:.2}× · 最大位移 {peak:.4} mm",
                    self.fea_load_kg, report.weakest_fos
                ),
            )
        };
        let title = format!(
            "{} {}/{}",
            if axis == Axis::Score { "综合" } else { "刚度" },
            index + 1,
            points.len()
        );
        let plan = OptimizerPlan {
            plan_id: format!("{}-{index}", axis.group()),
            short_title: title.clone(),
            title_zh: title,
            recommended: axis == Axis::Score && index + 1 == points.len(),
            unit_tco_cny: cost,
            mold_capex_cny: tooling,
            min_fos,
            meets_cost_target: true,
            meets_fos_target: true,
            dfm_unit_savings_cny: 0.,
            strategy: self.strategy,
            part_assignments: assignments,
            stress,
            apply_mold_dfm: false,
            apply_cnc_dfm: false,
            apply_sla_dfm: false,
            explanation_zh: format!(
                "模费 ¥{:.2} → ¥{tooling:.2} · 综合 {score:.1} 分\n{load_note}",
                current.rollup.total_tooling_cny
            ),
        };
        let trace = TraceView {
            trace: self.trace_for_plan(v, &plan).map(std::sync::Arc::new),
            mode: self.engineering.explorer.trace.mode,
        };
        Ok(Explorer {
            axis,
            revision,
            points,
            score,
            dimensions,
            trace,
            selected: Some(index),
            preview: Some(plan),
            reveal: true,
        })
    }

    pub fn explore_mix(&mut self, axis: Axis, index: Option<usize>) {
        if axis == Axis::Batch {
            self.engineering.explorer = Explorer::default();
            return;
        }
        let Some(v) = self.current_report(ADVISE) else {
            self.push_receipt("请先计算约束内的工艺方案");
            return;
        };
        let i = index.unwrap_or_else(|| {
            v[axis.group()]
                .as_array()
                .map_or(0, |r| r.len().saturating_sub(1))
        });
        match self.trade_explorer(v, axis, i) {
            Ok(e) => {
                if let Some(r) = &mut self.optimizer_result {
                    r.review_idx = None;
                }
                self.engineering.explorer = e;
            }
            Err(reason) => {
                self.stop_trade_preview();
                self.push_receipt(reason);
            }
        }
    }

    pub(super) fn resolve_mix(&mut self, accept: bool) {
        if !accept {
            self.stop_trade_preview();
            return;
        }
        let e = &self.engineering.explorer;
        let result = self
            .current_report(ADVISE)
            .ok_or_else(|| "来源版本已变化，请重新计算".to_string())
            .and_then(|v| self.trade_explorer(v, e.axis, e.selected.ok_or("请先选择方案")?));
        let verified = match result {
            Ok(e) => e,
            Err(reason) => {
                self.stop_trade_preview();
                self.push_receipt(reason);
                return;
            }
        };
        let Some(plan) = verified.preview else { return };
        if e.preview.as_ref().is_none_or(|p| {
            p.part_assignments != plan.part_assignments || p.unit_tco_cny != plan.unit_tco_cny
        }) {
            self.stop_trade_preview();
            self.push_receipt("方案变化，请重新预览");
            return;
        }
        self.stop_trade_preview();
        let Some(mut graph) = self.graph.clone() else {
            return;
        };
        if let Err(reason) = graph.apply_plan(&plan.part_assignments, &self.advisor_goal.locked_part_ids) {
            self.push_receipt(reason);
            return;
        }
        let count = graph
            .parts
            .iter()
            .zip(&self.graph.as_ref().unwrap().parts)
            .filter(|(a, b)| a.assigned_process != b.assigned_process)
            .count();
        if count == 0 {
            self.push_receipt("与当前工艺分配相同，未新增撤销记录");
            return;
        }
        self.push_undo_snapshot();
        graph.color_mode = ColorCodeMode::Process;
        self.graph = Some(graph);
        self.refresh_tco();
        if let Ok(report) = self.assess(&plan.stress) {
            self.tco_cache.safety_factor = report.weakest_fos;
            self.fea_cache = report;
        }
        self.advisor_result.recommended_assignments = plan.part_assignments;
        self.advisor_result.first_batch_unit_cny = self.tco_cache.active_unit_tco_cny;
        self.advisor_result.total_tooling_cny = self.tco_cache.active_tooling_cny;
        self.advisor_result.composite_score = verified.score.round() as u8;
        for (a, b) in self.advisor_result.dim_scores.iter_mut().zip(verified.dimensions) {
            *a = b.round() as u8;
        }
        let receipt = format!(
            "{} 台 · 已更新 {count} 件工艺 · 单台 ¥{:.2} · 可撤销",
            self.batch_qty, plan.unit_tco_cny
        );
        self.push_chat(false, receipt.clone());
        self.push_receipt(receipt.clone());
        self.status_toast = receipt;
    }
}

#[derive(Clone, Default)]
pub struct TraceView {
    pub trace: Option<std::sync::Arc<Comparison>>,
    pub mode: u8,
}
pub struct Comparison {
    pub part: String,
    pub label: String,
    pub points: Vec<solid_geometry::Triangle>,
    pub before: solid_domain::TraceAlternative,
    pub after: solid_domain::TraceAlternative,
    pub factor: f32,
}
impl TraceView {
    pub fn scale(&self) -> f32 {
        match self.mode {
            0 => self.trace.as_ref().map_or(0., |p| p.factor),
            1 => 1.,
            _ => 0.,
        }
    }
    pub fn caption(&self) -> String {
        match self.scale() {
            0. => "挠度 · 关".into(),
            n => format!("挠度 {n:.0}×"),
        }
    }
}

impl StudioState {
    fn trace_for_plan(&self, report: &Value, plan: &OptimizerPlan) -> Option<Comparison> {
        let trace: solid_domain::MemberTrace =
            serde_json::from_value(report["critical_member_trace"].clone()).ok()?;
        let (id, _) = self
            .workspace
            .part_map
            .iter()
            .find(|(_, eid)| **eid == trace.part_id)?;
        let part = self.graph.as_ref()?.part_by_id(id)?;
        let proposal = plan.part_assignments.iter().find(|(k, _)| k == id)?.1;
        if trace.process.as_str() != part.assigned_process.wire_key() || trace.input_edges_mm.is_empty() {
            return None;
        }
        let before = trace
            .alternatives
            .iter()
            .find(|a| a.process == trace.process)?
            .clone();
        let after = trace
            .alternatives
            .iter()
            .find(|a| a.process.as_str() == proposal.wire_key())?
            .clone();
        for response in [&before, &after] {
            if response.displacements_mm.len() != trace.input_edges_mm.len()
                || response.max_disp_mm <= 0.
                || !response.max_disp_mm.is_finite()
            {
                return None;
            }
        }
        if (after.max_disp_mm - plan.stress.get(id)?[3] as f64).abs() > 1e-5 {
            return None;
        }
        let span = part.metrics.bbox_size_mm.iter().copied().fold(0.0_f32, f32::max);
        let factor = (span * 0.125 / before.max_disp_mm.max(after.max_disp_mm) as f32)
            .floor()
            .clamp(1., 250.);
        Some(Comparison {
            part: id.clone(),
            label: part.display_name.clone(),
            before,
            after,
            points: trace.input_edges_mm,
            factor,
        })
    }
    pub fn trade_trace(&self) -> TraceView {
        let e = &self.engineering.explorer;
        if self.top_stage != TopStage::Allocate
            || e.preview.is_none()
            || self.current_report(ADVISE).is_none()
        {
            return TraceView::default();
        }
        e.trace.clone()
    }
    pub fn cycle_trade_trace(&mut self) {
        let t = &mut self.engineering.explorer.trace;
        if t.trace.is_some() {
            t.mode = (t.mode + 1) % 3;
        }
    }
}
