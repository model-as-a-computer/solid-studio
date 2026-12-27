//! Optimization is a read-only engine request. A proposal is usable only on
//! its starting revision, and the operator sees the diff before committing.
use super::*;
use serde_json::{json, Value};

pub(super) const OPTIMIZE: &str = "octos_optimize_design";

impl StudioState {
    pub fn run_autonomous_optimizer(&mut self, prompt: &str) {
        if self.graph.is_none() {
            self.push_receipt("请先载入模型");
            return;
        }
        let qty = extract_number_before(prompt, &["台", "units"])
            .or_else(|| extract_number_near(prompt, &["批量", "batch"]))
            .map(|v| (v.round() as u32).clamp(1, 50000))
            .unwrap_or(self.batch_qty);
        let load = extract_number_before(prompt, &["kg", "公斤"]).unwrap_or(self.fea_load_kg);
        if !(0.01..=20.).contains(&load) {
            self.push_receipt("负载应为 0.01–20 kg");
            return;
        }
        let budget = extract_number_before(prompt, &["万"])
            .map(|v| v as f64 * 10_000.)
            .or_else(|| extract_number_near(prompt, &["压到", "预算", "¥", "budget"]).map(|n| n as f64))
            .unwrap_or(self.advisor_goal.budget_cap_cny);
        let target = if budget > 0. { budget } else { 1e12 };
        let args = json!({"batch_qty":qty,"scale_batch":qty.max(self.advisor_goal.scale_batch),"target_unit_cost_cny":target,"min_load_kg":load,"min_fos":self.advisor_goal.target_safety});
        self.cancel_advisor_request();
        self.optimizer_result = None;
        self.request_analysis(OPTIMIZE, args, false);
        self.push_receipt(format!("正在比较 {qty} 台方案 · {load} kg · 原设计保持不变"));
    }

    pub(super) fn optimizer_reply(
        &mut self,
        revision: &str,
        args: &Value,
        v: &Value,
    ) -> Result<String, String> {
        if v["batch_qty"] != args["batch_qty"]
            || v["min_fos_req"] != args["min_fos"]
            || (v["min_load_kg"].as_f64().ok_or("缺少载荷")? - args["min_load_kg"].as_f64().unwrap_or(0.))
                .abs()
                > 1e-6
        {
            return Err("寻优回复与批量或载荷不符".into());
        }
        let graph = self.graph.as_ref().ok_or("未载入工程")?;
        let qty = v["batch_qty"].as_u64().ok_or("缺少批量")? as u32;
        let load = v["min_load_kg"].as_f64().unwrap() as f32;
        let min_fos_req = v["min_fos_req"].as_f64().ok_or("缺少安全系数要求")? as f32;
        let cap = args["target_unit_cost_cny"].as_f64().unwrap_or(0.);
        let mut plans = Vec::new();
        for row in v["plans"].as_array().ok_or("缺少方案明细")? {
            let (strategy, title) = match row["plan_id"].as_str() {
                Some("plan_a_cost_min") => (GlobalStrategy::ZeroMold, "A · 低模费"),
                Some("plan_b_balanced_star") => (GlobalStrategy::HybridOptimal, "B · 首批"),
                Some("plan_c_mass_steel") => (GlobalStrategy::AllSteel, "C · 放量"),
                _ => return Err("无效的方案编号".into()),
            };
            let mut assignments = Vec::new();
            let mut stress = HashMap::new();
            let mut reasons = Vec::new();
            if row["part_assignments"]
                .as_object()
                .is_none_or(|m| m.len() != graph.parts.len())
            {
                return Err("方案包含其他模型的零件".into());
            }
            for p in &graph.parts {
                let id = self.workspace.part_map.get(&p.part_id).ok_or("未匹配零件")?;
                let k = row["part_assignments"][id].as_str().ok_or("缺少零件工艺")?;
                let kind = ProcessKind::from_str_loose(k);
                if kind.wire_key() != k {
                    return Err("未知工艺".into());
                }
                if !self.brief.intent.allows(kind) {
                    return Err("候选工艺不在求解池内".into());
                }
                assignments.push((p.part_id.clone(), kind));
                if !p.metrics.is_tiny_hardware && !row["stress"][id].is_null() {
                    let values: [f32; 4] =
                        serde_json::from_value(row["stress"][id].clone()).map_err(|e| e.to_string())?;
                    stress.insert(p.part_id.clone(), values);
                }
            }
            let mut candidate = graph.clone();
            candidate.batch_qty = qty;
            candidate.apply_plan(&assignments, &self.advisor_goal.locked_part_ids)?;
            let cost = candidate.rollup.total_unit_cost_cny;
            let tool = candidate.rollup.total_tooling_cny;
            if (cost - row["unit_tco_cny"].as_f64().ok_or("缺少报价")?).abs() > 0.005 {
                return Err("工艺报价对账失败，未采用建议".into());
            }
            let min_fos = row["min_fos"].as_f64().ok_or("方案缺少安全系数")? as f32;
            let verified = self
                .assess(&stress)
                .is_ok_and(|r| r.all_safe && (r.weakest_fos - min_fos).abs() < 1e-5);
            if cost > cap {
                reasons.insert(0, format!("超出预算 ¥{:.2}/台", cost - cap));
            }
            if let Some(errors) = row["dfm_actions"].as_array() {
                reasons.extend(errors.iter().filter_map(|s| s.as_str().map(String::from)));
            }
            if !verified {
                reasons.insert(0, format!("未通过 {min_fos_req:.2}× / 变形复核"));
            }
            plans.push(OptimizerPlan {
                plan_id: row["plan_id"].as_str().unwrap().into(),
                short_title: title.into(),
                title_zh: title.into(),
                recommended: row["recommended"] == true,
                unit_tco_cny: cost,
                mold_capex_cny: tool,
                min_fos,
                meets_cost_target: cost <= cap,
                meets_fos_target: verified && row["meets_fos_target"] == true,
                dfm_unit_savings_cny: 0.,
                strategy,
                part_assignments: assignments,
                stress,
                apply_mold_dfm: false,
                apply_cnc_dfm: false,
                apply_sla_dfm: false,
                explanation_zh: reasons.join("\n"),
            });
        }
        if plans.len() != 3 {
            return Err("未返回完整的三个方案".into());
        }
        let hotspot = self.fea_cache.weakest_part_id.clone();
        let count = plans
            .iter()
            .filter(|p| p.meets_fos_target && p.meets_cost_target)
            .count();
        let summary = format!("{qty} 台 · {load} kg · {count}/3 达标 · 点击方案预览修改");
        self.optimizer_result = Some(OptimizerRunResult {
            revision: revision.into(),
            review_idx: None,
            goal_prompt: String::new(),
            batch_qty: qty,
            target_cost_cny: cap,
            load_kg: load,
            min_fos_req,
            plans,
            applied_idx: None,
            hotspot_part_id: hotspot,
            summary_zh: summary.clone(),
        });
        self.push_chat(false, summary.clone());
        Ok(summary)
    }

    pub fn review_candidate(&self) -> Option<(&OptimizerPlan, u32, f32)> {
        if self.top_stage == TopStage::Allocate {
            let trade = &self.engineering.explorer;
            if let Some(p) = trade.preview.as_ref() {
                if trade.revision != self.engineering_fingerprint() {
                    return None;
                }
                return Some((p, self.batch_qty, self.fea_load_kg));
            }
        }
        let result = self.optimizer_result.as_ref()?;
        let plan = result.plans.get(result.review_idx?)?;
        if result.revision != self.engineering_fingerprint() {
            return None;
        }
        Some((plan, result.batch_qty, result.load_kg))
    }

    pub fn review_stress(&self) -> Option<FeaAssemblySummary> {
        let (plan, _, load) = self.review_candidate()?;
        let mut study = self.assess(&plan.stress).ok()?;
        study.load_kg = load;
        study.revision.clear();
        Some(study)
    }

    pub fn plan_preview(&self) -> Option<(&OptimizerPlan, AssemblyGraph, String)> {
        let (plan, qty, load) = self.review_candidate()?;
        let rev = self.engineering_fingerprint();
        let current = self.graph.as_ref()?;
        let mut candidate = current.clone();
        candidate.batch_qty = qty;
        candidate
            .apply_plan(&plan.part_assignments, &self.advisor_goal.locked_part_ids)
            .ok()?;
        candidate.color_mode = if self.top_stage == TopStage::Allocate {
            current.color_mode
        } else {
            ColorCodeMode::Process
        };
        let old = current.rollup.total_unit_cost_cny;
        let cost = candidate.rollup.total_unit_cost_cny;
        let mut detail = vec![format!(
            "{} · {} · ¥{old:.2}→{cost:.2}/台 ({:+.2})",
            plan.short_title,
            rev.get(..6).unwrap_or("—"),
            cost - old
        )];
        if self.batch_qty != qty {
            detail.push(format!("批量 {}→{}", self.batch_qty, qty));
        }
        if self.fea_load_kg != load {
            detail.push(format!("载荷 {}→{} kg", self.fea_load_kg, load));
        }
        if self.advisor_goal.scale_batch < qty {
            detail.push(format!("放量 {}→{}", self.advisor_goal.scale_batch, qty));
        }
        if !plan.explanation_zh.is_empty() {
            detail.push(plan.explanation_zh.clone());
        }
        let mut count = 0;
        for (p, next) in current.parts.iter().zip(&candidate.parts) {
            if p.assigned_process != next.assigned_process {
                let id = &self.workspace.part_map.get(&p.part_id)?;
                detail.push(format!(
                    "{id} · {}\n{} → {} · 待确认",
                    p.display_name,
                    p.assigned_process.short_tag(),
                    next.assigned_process.short_tag()
                ));
                count += 1;
            }
        }
        if count == 0 {
            detail.push("工艺无变化".into());
        }
        Some((plan, candidate, detail.join("\n")))
    }
    pub fn review_optimizer_plan(&mut self, idx: usize) {
        self.stop_trade_preview();
        let Some(result) = self.optimizer_result.as_mut() else {
            return;
        };
        if idx >= result.plans.len() {
            return;
        }
        result.review_idx = Some(idx);
        if self.ai_follow && self.top_stage != TopStage::Allocate {
            self.enter_allocate_stage();
        }
    }

    pub fn resolve_plan(&mut self, accept: bool) {
        if self.engineering.explorer.preview.is_some() {
            self.resolve_mix(accept);
            return;
        }
        let Some(idx) = self.optimizer_result.as_ref().and_then(|r| r.review_idx) else {
            return;
        };
        if accept {
            self.apply_optimizer_plan(idx);
        } else {
            self.optimizer_result.as_mut().unwrap().review_idx = None;
        }
    }

    pub fn apply_optimizer_plan(&mut self, idx: usize) -> bool {
        let Some(result) = self.optimizer_result.as_ref() else {
            return false;
        };
        if result.revision != self.engineering_fingerprint() {
            self.push_receipt("来源版本已变化，请重新寻优");
            return false;
        }
        let Some(plan) = result.plans.get(idx) else {
            return false;
        };
        if result.review_idx != Some(idx) || !plan.meets_cost_target || !plan.meets_fos_target {
            self.push_receipt("请先查看变更，只有达标方案可应用");
            return false;
        }
        let Some(mut g) = self.graph.clone() else {
            return false;
        };
        g.batch_qty = result.batch_qty;
        if g.apply_plan(&plan.part_assignments, &self.advisor_goal.locked_part_ids)
            .is_err()
            || (g.rollup.total_unit_cost_cny - plan.unit_tco_cny).abs() > 0.01
        {
            self.push_receipt("分配或报价已变化，请重新寻优");
            return false;
        }
        let (qty, load) = (result.batch_qty, result.load_kg);
        if self.batch_qty == qty
            && self.fea_load_kg == load
            && g.parts
                .iter()
                .zip(&self.graph.as_ref().unwrap().parts)
                .all(|(a, b)| a.assigned_process == b.assigned_process)
        {
            self.optimizer_result.as_mut().unwrap().review_idx = None;
            self.push_receipt("方案与当前分配一致，未新增撤销记录");
            return false;
        }
        self.push_undo_snapshot();
        self.batch_qty = qty;
        self.fea_load_kg = load;
        self.advisor_goal.scale_batch = self.advisor_goal.scale_batch.max(qty);
        self.graph = Some(g);
        let revision = self.engineering_fingerprint();
        let res = self.optimizer_result.as_mut().unwrap();
        res.applied_idx = Some(idx);
        res.review_idx = None;
        res.revision = revision;
        self.refresh_tco();
        self.push_receipt(format!(
            "已应用方案 · ¥{:.2}/台 · 安全 {:.2}×",
            self.tco_cache.active_unit_tco_cny, self.fea_cache.weakest_fos
        ));
        true
    }

    pub(super) fn sync_optimizer_stress(&mut self) {
        let Some(res) = self.optimizer_result.as_ref() else {
            return;
        };
        if res.revision != self.engineering_fingerprint() {
            self.optimizer_result = None;
            return;
        }
        let Some(plan) = res.applied_idx.and_then(|i| res.plans.get(i)) else {
            return;
        };
        if let Ok(exact) = self.assess(&plan.stress) {
            self.tco_cache.safety_factor = exact.weakest_fos;
            self.fea_cache = exact;
        }
    }
}
