//! A fit study never modifies the document. The explicit Apply action
//! replays the approved datum rules on a separate graph, verifies each
//! output hash, then commits one undoable change and requests a new study.
use super::*;
use solid_domain::{AssemblyDeformedFitReport as Fit, AssemblyMonteCarloYieldReport as Sample, FitProposal};
use solid_geometry::allowance::{Kind, Plan};
use std::collections::BTreeMap;

#[derive(Default, Clone)]
pub(super) struct Edit {
    revision: String,
    message: String,
    plans: BTreeMap<String, Plan>,
    check: Option<Check>,
}

#[derive(Clone)]
pub(super) struct Check {
    revision: String,
    values: Vec<(String, f64)>,
    count: usize,
    seed: u64,
    cpk: f64,
    previous: f64,
}

impl Check {
    fn values(f: &Fit) -> Vec<(String, f64)> {
        f.pairs
            .iter()
            .map(|q| (q.pair_id.clone(), q.deformed_clearance_mm))
            .collect()
    }
    fn matches(&self, f: &Fit, s: &Sample) -> bool {
        s.trials == 1000
            && s.seed == self.seed
            && s.passing_trials == self.count
            && s.cpk_pre == self.cpk
            && !s.incomplete
            && f.pairs.len() == self.values.len()
            && self
                .values
                .iter()
                .zip(&f.pairs)
                .all(|((id, g), p)| *id == p.pair_id && (p.deformed_clearance_mm - g).abs() < 1e-5)
    }
}

impl StudioState {
    pub fn fit_offer(&self) -> (&str, bool) {
        let edit = &self.engineering.fit_edit;
        if edit.revision.is_empty() || edit.revision != self.physical_fit.revision {
            return ("", false);
        }
        (&edit.message, edit.check.is_some())
    }

    fn validated_plans(&self, trial: &FitProposal) -> Result<BTreeMap<String, Plan>, String> {
        let graph = self.graph.as_ref().ok_or("缺少当前装配")?;
        let mut mapped = BTreeMap::new();
        let mut constraints = spatial::changes(&self.datum_lock.pins);
        for (engine, plan) in &trial.plans {
            let id = self
                .workspace
                .part_map
                .iter()
                .find(|(_, v)| *v == engine)
                .map(|(id, _)| id)
                .ok_or("补偿零件标识不符")?;
            let p = graph.part_by_id(id).ok_or("找不到补偿对象")?;
            if p.assigned_process.wire_key() != plan.process
                || p.metrics.is_tiny_hardware
                || p.decision_state == DecisionState::Committed
                || self.advisor_goal.locked_part_ids.contains(id)
            {
                return Err(format!("{id} 已定型、锁定或不可改动"));
            }
            if self
                .engineering
                .plans
                .get(id)
                .and_then(|p| p.allowance.as_ref())
                .is_some()
            {
                return Err("已应用基准补偿 · 禁止重复偏移".into());
            }
            if self
                .datum_lock
                .pins
                .iter()
                .any(|q| &q.part_id == id && q.surface_digest.is_some())
            {
                return Err(format!("{id} 已标注加工面，请先核对"));
            }
            if plan.rules.iter().any(|r| r.kind == Kind::Insert) {
                return Err("嵌件规格需单独确认".into());
            }
            let zones = constraints.remove(id).unwrap_or_default().zones;
            solid_geometry::allowance::replay(&spatial::triangles(p)?, plan, &zones)?;
            mapped.insert(id.clone(), plan.clone());
        }
        Ok(mapped)
    }

    pub(super) fn verify_and_offer(&mut self, fit: &Fit, mc: &Sample) -> Result<(), String> {
        let revision = self.engineering_fingerprint();
        let mut edit = Edit {
            revision: revision.clone(),
            ..Default::default()
        };
        if let Some(expected) = self
            .engineering
            .fit_check
            .take()
            .filter(|c| c.revision == revision)
        {
            if !expected.matches(fit, mc) {
                return Err("应用后复测与试算不一致 · 结果无效，可撤销补偿".into());
            }
            edit.message = format!(
                "复测符合试算 · 良率 {:.1}% → {:.1}% · Cpk {:.2} · 待确认",
                expected.previous, mc.pre_fix_yield_pct, mc.cpk_pre
            );
        } else if let Some(trial) = &fit.proposal {
            if !trial.improves(fit, mc) {
                return Err("补偿未通过同条件对照复测".into());
            }
            match self.validated_plans(trial) {
                Ok(plans) => {
                    let after = &trial.sampling;
                    for (id, plan) in &plans {
                        for r in &plan.rules {
                            let label = match r.kind {
                                Kind::Bore => "孔径",
                                Kind::End { .. } => ["X 面", "Y 面", "Z 面"][r.axis],
                                Kind::Insert => return Err("嵌件请单独确认".into()),
                            };
                            edit.message.push_str(&format!(
                                "{id} · {label} {:.3} → {:.3} mm\n",
                                r.before_mm, r.after_mm
                            ));
                        }
                    }
                    edit.message.push_str(&format!(
                        "试算 {:.1}% → {:.1}% · Cpk {:.2} → {:.2}\n{} · 仅静态试算，应用后复核运动",
                        mc.pre_fix_yield_pct,
                        after.pre_fix_yield_pct,
                        mc.cpk_pre,
                        after.cpk_pre,
                        if after.yield_gate_pass {
                            "达到 98% 目标"
                        } else {
                            "仍低于 98%"
                        }
                    ));
                    edit.plans = plans;
                    edit.check = Some(Check {
                        revision: String::new(),
                        values: Check::values(&trial.after),
                        count: after.passing_trials,
                        seed: after.seed,
                        cpk: after.cpk_pre,
                        previous: mc.pre_fix_yield_pct,
                    });
                }
                Err(note) => edit.message = note,
            }
        } else if !fit.proposal_note.is_empty() && !mc.yield_gate_pass {
            edit.message = fit.proposal_note.clone();
        }
        self.engineering.fit_edit = edit;
        Ok(())
    }

    pub fn apply_fit_plan(&mut self) -> Result<(), String> {
        if self.saving() || self.adapting() || !self.engine_ready() || self.close_guard_open {
            return Err("请在当前操作结束后重新核对".into());
        }
        let edit = self.engineering.fit_edit.clone();
        if edit.revision != self.engineering_fingerprint()
            || self.current_report("assembly_verify_deformed_fit").is_none()
        {
            return Err("设计已变更，请重新核对试装".into());
        }
        let mut check = edit.check.ok_or("没有可应用的试算补偿")?;
        let mut plans = self.engineering.plans.clone();
        let mut next = self.graph.clone().ok_or("缺少装配体")?;
        for (id, plan) in &edit.plans {
            let p = next.part_by_id_mut(id).ok_or("补偿对象缺失")?;
            if plan.process != p.assigned_process.wire_key()
                || p.decision_state == DecisionState::Committed
                || self.advisor_goal.locked_part_ids.contains(id)
                || p.metrics.is_tiny_hardware
                || solid_geometry::dfm::digest(&spatial::triangles(p)?) != plan.input_sha256
            {
                return Err(format!("{id} 已变更或受保护"));
            }
            let change = plans.entry(id.clone()).or_default();
            if change.allowance.is_some() {
                return Err("不可重复补偿".into());
            }
            change.allowance = Some(plan.clone());
            p.decision_state = DecisionState::Pending;
            p.refresh_colors();
        }
        let base = self.workspace.base.as_ref().ok_or("缺少初始网格")?;
        spatial::rebuild(base, &mut next, &self.datum_lock.pins, self.batch_qty, &plans)?;
        for (id, plan) in &edit.plans {
            let p = next.part_by_id(id).ok_or("补偿对象缺失")?;
            if !p.metrics.is_watertight
                || p.metrics.is_tiny_hardware
                || solid_geometry::dfm::digest(&spatial::triangles(p)?) != plan.output_sha256
            {
                return Err(format!("{id} 补偿后复测失败，保留原设计"));
            }
        }
        self.push_undo_snapshot();
        self.stop_all_playback();
        self.engineering.plans = plans;
        self.graph = Some(next);
        for id in edit.plans.keys() {
            self.invalidate_shape_inputs(id);
        }
        self.refresh_tco();
        check.revision = self.engineering_fingerprint();
        self.engineering.fit_check = Some(check);
        self.refresh_edited_slice();
        self.request_fit();
        self.push_receipt(format!(
            "已调整 {} 件 · 正在重新核对成品、良率和运动 · 可撤销",
            edit.plans.len()
        ));
        Ok(())
    }
}
