//! One load case per manufactured part, in model coordinates. The applied
//! kg value represents an equivalent static force on each member. This is
//! not a joint/contact simulation or an impact qualification.
use super::{engineering::STRESS, *};
use crate::{model::FeaPartStress, v3_engine::LoadScenario};
use serde_json::{json, Value};
use solid_moldflow::mechanics::{Case, Face, Materials, Programs, Spec};
use std::collections::BTreeMap;
pub type Boundaries = BTreeMap<String, Case>;

impl StudioState {
    pub fn load_case(&self, id: &str) -> Case {
        self.engineering.boundaries.get(id).cloned().unwrap_or_else(|| {
            let (scenario, axis) = match self.advisor_goal.scenario {
                LoadScenario::DropEnclosure => ("drop_enclosure", "-z"),
                LoadScenario::RotaryTorque => ("torque", "+y"),
                LoadScenario::PrecisionMount => ("fastener_clamp", "-z"),
                _ => ("cantilever_load", "-z"),
            };
            Case {
                scenario: scenario.into(),
                force_axis: axis.into(),
                ..Case::default()
            }
        })
    }
    pub(super) fn mechanical_spec(&self, id: &str) -> Spec {
        Spec {
            mold: self.mold_inputs(id),
            boundary: self.load_case(id),
            materials: Materials {
                filament: self.material_for(ProcessKind::Fdm),
                powder: self.sls.grade(id).into(),
                resin: self.mold.material_id.clone(),
            },
        }
    }

    pub(super) fn mechanical_programs(&self) -> Programs {
        let Some(g) = &self.graph else {
            return Programs::new();
        };
        g.parts
            .iter()
            .filter(|p| !p.is_purchased())
            .filter_map(|p| {
                Some((
                    self.workspace.part_map.get(&p.part_id)?.clone(),
                    self.mechanical_spec(&p.part_id),
                ))
            })
            .collect()
    }

    fn fresh_summary(&self, revision: String) -> FeaAssemblySummary {
        FeaAssemblySummary {
            revision,
            load_kg: self.fea_load_kg,
            target: self.advisor_goal.target_safety,
            note: "待求解".into(),
            ..Default::default()
        }
    }

    pub(super) fn refresh_load_status(&mut self) {
        let rev = self.engineering_fingerprint();
        if rev != self.fea_cache.revision {
            self.fea_cache = self.fresh_summary(rev);
            self.engineering.stress_attempt.clear();
        }
        self.tco_cache.safety_factor = if self.fea_cache.complete {
            self.fea_cache.weakest_fos
        } else {
            0.
        };
    }

    pub(super) fn ensure_stress(&mut self) -> bool {
        if !self.engine_ready()
            || self.graph.as_ref().is_none_or(|g| {
                g.color_mode != ColorCodeMode::StressHeatmap && self.top_stage != TopStage::Allocate
            })
        {
            return false;
        }
        self.refresh_load_status();
        if self.fea_cache.complete || self.engineering.stress_attempt == self.fea_cache.revision {
            return false;
        }
        self.request_stress();
        true
    }
    pub fn request_stress(&mut self) {
        if self.graph.is_none() {
            return;
        }
        self.refresh_load_status();
        self.engineering.stress_attempt = self.fea_cache.revision.clone();
        self.fea_cache = self.fresh_summary(self.engineering.stress_attempt.clone());
        self.fea_cache.note = "正在逐件求解".into();
        self.tco_cache.safety_factor = 0.;
        self.request_analysis(
            STRESS,
            json!({"load_n":self.fea_load_kg as f64*9.81,
            "target_fos":self.advisor_goal.target_safety}),
            false,
        );
    }

    fn verify_member_stress(
        &self,
        p: &PartNode,
        id: &str,
        row: &Value,
        force: f64,
        target: f32,
    ) -> Result<[f32; 4], String> {
        let r = &row["result"];
        let spec = self.mechanical_spec(&p.part_id);
        let b = spec.boundary;
        let proc = p.assigned_process.wire_key();
        let kind = solid_domain::ProcessKind::from_str_loose(proc).ok_or("未知制造工艺")?;
        let material = spec.materials.structural(kind)?;
        if row["process"] != proc
            || r["part_id"] != *id
            || r["material_id"] != material.material_id
            || r["load_axis"] != b.force_axis
            || !near(&r["yield_mpa"], material.yield_mpa)
            || !near(&r["modulus_mpa"], material.modulus_mpa)
            || !near(&r["load_n"], force)
            || !near(&r["target_fos"], target as f64)
            || !near(&r["deflection_limit_mm"], b.max_deflection_mm)
            || (b.fixed != Face::Auto && r["fixed_end"] != b.fixed.label())
            || (b.loaded != Face::Auto && r["load_face"] != b.loaded.label())
            || [
                "fixed_node_count",
                "loaded_node_count",
                "hex_element_count",
                "pcg_iterations",
            ]
            .iter()
            .any(|key| r[*key].as_u64().unwrap_or(0) == 0)
            || !r["pcg_residual"]
                .as_f64()
                .is_some_and(|n| (0.0..=1e-5).contains(&n))
        {
            return Err(format!("{id} 静载求解未收敛或边界、材料与当前分配不符"));
        }
        let proof: solid_domain::FeaLoadReport =
            serde_json::from_value(r.clone()).map_err(|e| e.to_string())?;
        if !b.matches_field(&spatial::triangles(p)?, &proof)
            || !proof.valid_strength(
                proc,
                p.metrics.bbox_size_mm.map(f64::from),
                b.fdm_orientation_deg,
            )
            || (proof.verdict == "PASS")
                != (proof.min_fos >= target as f64 && proof.max_disp_mm <= b.max_deflection_mm)
        {
            return Err(format!("{id} 安全系数、层间强度或变形判定冲突"));
        }
        Ok(proof.summary_values().map(|v| v as f32))
    }

    fn build_partial_summary(
        &self,
        values: &HashMap<String, [f32; 4]>,
        part_errors: BTreeMap<String, String>,
        body_count: usize,
        problem: &str,
    ) -> FeaAssemblySummary {
        let mut out = self.fresh_summary(self.engineering_fingerprint());
        out.part_errors = part_errors;
        let Some(g) = &self.graph else {
            out.note = problem.to_string();
            return out;
        };
        let mut worst = 0.0f32;
        let mut weakest = String::new();
        for p in g.parts.iter().filter(|p| !p.is_purchased()) {
            let Some(&[factor, stress, strength, disp]) = values.get(&p.part_id) else {
                continue;
            };
            if [factor, stress, strength, disp]
                .iter()
                .any(|n| !n.is_finite() || *n <= 0.)
                || (factor * stress - strength).abs() > strength * 1e-4
            {
                continue;
            }
            let limit = self.load_case(&p.part_id).max_deflection_mm as f32;
            let usage = (out.target / factor).max(disp / limit);
            let risk = factor < out.target || disp > limit;
            if usage > worst {
                worst = usage;
                weakest = p.part_id.clone();
            }
            if out.parts.is_empty() || out.weakest_fos > factor {
                out.weakest_fos = factor;
            }
            out.risk_count += usize::from(risk);
            out.fracture_count += usize::from(factor < 1.);
            out.peak_stress_mpa = out.peak_stress_mpa.max(stress);
            out.parts.insert(
                p.part_id.clone(),
                FeaPartStress {
                    part_id: p.part_id.clone(),
                    display_name: p.display_name.clone(),
                    min_fos: factor,
                    governing_stress_mpa: stress,
                    yield_mpa: strength,
                    tip_deflection_mm: disp,
                    stress_ratio: usage,
                    deflection_limit_mm: limit,
                    at_risk: risk,
                    fracture_danger: factor < 1.,
                },
            );
        }
        if let Some(critical) = out.parts.get(&weakest) {
            out.weakest_part_name = critical.display_name.clone();
            out.weakest_part_id = weakest;
        }
        out.complete = false;
        out.all_safe = false;
        out.note = if out.parts.is_empty() {
            problem.to_string()
        } else {
            format!("已求解 {}/{} 件（整机未验证）· {problem}", out.parts.len(), body_count)
        };
        out
    }

    pub(super) fn resolve_stress(&mut self, reply: &Value) -> Result<String, String> {
        let g = self.graph.as_ref().ok_or("未载入工程")?;
        let force = self.fea_load_kg as f64 * 9.81;
        let target = self.advisor_goal.target_safety;
        let bodies: Vec<&PartNode> = g.parts.iter().filter(|p| !p.is_purchased()).collect();
        let engine_to_local: HashMap<&str, &str> = self
            .workspace
            .part_map
            .iter()
            .map(|(local, eng)| (eng.as_str(), local.as_str()))
            .collect();
        if reply["complete"] != true || !reply["errors"].as_object().is_some_and(|m| m.is_empty()) {
            let mut part_errors = BTreeMap::new();
            if let Some(errors) = reply["errors"].as_object() {
                for (eng_id, msg) in errors {
                    let local = engine_to_local
                        .get(eng_id.as_str())
                        .copied()
                        .unwrap_or(eng_id.as_str());
                    part_errors.insert(
                        local.to_string(),
                        msg.as_str().unwrap_or("缺少结果").to_string(),
                    );
                }
            }
            let mut partial_values = HashMap::new();
            if reply["scope"] == "independent_member_static_load"
                && near(&reply["load_n"], force)
                && near(&reply["target_fos"], target as f64)
            {
                if let Some(members) = reply["members"].as_object() {
                    for p in &bodies {
                        if let Some(eng_id) = self.workspace.part_map.get(&p.part_id) {
                            if let Some(row) = members.get(eng_id) {
                                if let Ok(vals) =
                                    self.verify_member_stress(p, eng_id, row, force, target)
                                {
                                    partial_values.insert(p.part_id.clone(), vals);
                                }
                            }
                        }
                    }
                }
            }
            let problem = reply["errors"]
                .as_object()
                .and_then(|errors| errors.iter().next())
                .map(|(id, msg)| format!("{id} · {}", msg.as_str().unwrap_or("缺少结果")))
                .unwrap_or_else(|| "没有可验证的自制件".into());
            let partial =
                self.build_partial_summary(&partial_values, part_errors, bodies.len(), &problem);
            self.tco_cache.safety_factor = 0.;
            self.fea_cache = partial;
            return Err(problem);
        }
        if reply["scope"] != "independent_member_static_load"
            || !near(&reply["load_n"], force)
            || !near(&reply["target_fos"], target as f64)
            || reply["members"]
                .as_object()
                .is_none_or(|m| m.len() != bodies.len())
        {
            return Err("当前工况、载荷或零件数量与受力回执不符".into());
        }
        let mut values = HashMap::new();
        for p in &bodies {
            let id = self.workspace.part_map.get(&p.part_id).ok_or("受力零件缺失")?;
            let row = &reply["members"][id];
            let vals = self.verify_member_stress(p, id, row, force, target)?;
            values.insert(p.part_id.clone(), vals);
        }
        let out = self.assess(&values)?;
        if (reply["passed"] == true) != out.all_safe
            || reply["risks"]
                .as_array()
                .is_none_or(|v| v.len() != out.risk_count)
        {
            return Err("受力判定与逐件结果不一致".into());
        }
        let message = format!(
            "逐件静载 · {:.2} kg · {} · {}",
            self.fea_load_kg,
            out.label(),
            if out.all_safe {
                "通过".into()
            } else {
                format!("{} 件未达标 · {}", out.risk_count, out.critical_check().unwrap_or_else(||out.note.clone()))
            }
        );
        self.tco_cache.safety_factor = out.weakest_fos;
        self.fea_cache = out;
        Ok(message)
    }

    pub(super) fn assess(&self, values: &HashMap<String, [f32; 4]>) -> Result<FeaAssemblySummary, String> {
        let g = self.graph.as_ref().ok_or("没有装配")?;
        let mut out = self.fresh_summary(self.engineering_fingerprint());
        let mut worst = 0.;
        let mut weakest = String::new();
        for p in g.parts.iter().filter(|p| !p.is_purchased()) {
            let [factor, stress, strength, disp] = *values.get(&p.part_id).ok_or("受力结果缺项")?;
            if [factor, stress, strength, disp]
                .iter()
                .any(|n| !n.is_finite() || *n <= 0.)
                || (factor * stress - strength).abs() > strength * 1e-4
            {
                return Err("应力数据不完整".into());
            }
            let limit = self.load_case(&p.part_id).max_deflection_mm as f32;
            let usage = (out.target / factor).max(disp / limit);
            let risk = factor < out.target || disp > limit;
            if usage > worst {
                worst = usage;
                weakest = p.part_id.clone();
            }
            if out.parts.is_empty() || out.weakest_fos > factor {
                out.weakest_fos = factor;
            }
            out.risk_count += usize::from(risk);
            out.fracture_count += usize::from(factor < 1.);
            out.peak_stress_mpa = out.peak_stress_mpa.max(stress);
            out.parts.insert(
                p.part_id.clone(),
                FeaPartStress {
                    part_id: p.part_id.clone(),
                    display_name: p.display_name.clone(),
                    min_fos: factor,
                    governing_stress_mpa: stress,
                    yield_mpa: strength,
                    tip_deflection_mm: disp,
                    stress_ratio: usage,
                    deflection_limit_mm: limit,
                    at_risk: risk,
                    fracture_danger: factor < 1.,
                },
            );
        }
        if values.is_empty() || values.len() != out.parts.len() {
            return Err("缺少当前自制件的完整校核".into());
        }
        let critical = &out.parts[&weakest];
        out.weakest_part_name = critical.display_name.clone();
        out.weakest_part_id = weakest;
        out.complete = true;
        out.all_safe = out.risk_count == 0;
        out.note = format!(
            "{} · {:.3}/{:.2} mm",
            critical.display_name, critical.tip_deflection_mm, critical.deflection_limit_mm
        );
        Ok(out)
    }

    pub fn strengthen_risky_parts_to_cnc(&mut self) -> usize {
        self.refresh_load_status();
        if !self.fea_cache.complete {
            self.request_stress();
            self.push_receipt("正在重新校核，未修改工艺");
            return 0;
        }
        if self.fea_cache.all_safe {
            self.push_receipt("各自制件均满足当前静载和变形限值");
            return 0;
        }
        let Some(mut graph) = self.graph.clone() else {
            return 0;
        };
        let pinned = &self.advisor_goal.locked_part_ids;
        let mut plan = graph
            .parts
            .iter()
            .map(|p| {
                let change = self.fea_cache.parts.get(&p.part_id).is_some_and(|s| s.at_risk);
                (
                    p.part_id.clone(),
                    if change {
                        ProcessKind::Cnc
                    } else {
                        p.assigned_process
                    },
                )
            })
            .collect::<Vec<_>>();
        graph.atomic_plan(&mut plan, pinned);
        let changed = graph
            .parts
            .iter()
            .zip(&plan)
            .filter(|(p, (_, k))| p.assigned_process != *k)
            .count();
        if changed == 0 || graph.apply_plan(&plan, self.assignment_rules()).is_err() {
            self.push_receipt("未达标零件已是 CNC 或受锁定约束，未修改");
            return 0;
        }
        let delta = graph.rollup.total_unit_cost_cny - self.tco_cache.active_unit_tco_cny;
        self.push_undo_snapshot();
        self.graph = Some(graph);
        self.refresh_tco();
        self.request_stress();
        self.push_receipt(format!("{changed} 件改为 CNC · ¥{delta:+.2}/台 · 正在复核静载"));
        changed
    }
}
fn near(v: &Value, expected: f64) -> bool {
    v.as_f64()
        .is_some_and(|n| (n - expected).abs() <= 1e-6 * expected.abs().max(1.))
}
