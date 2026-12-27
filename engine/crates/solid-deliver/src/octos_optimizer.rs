//! Process plans use the submitted unit structure, selected grades, prices
//! and static load conditions. Only feasible plans can be recommended.
use crate::{
    process_deliverables::load_any_assembly_for_v24,
    structural::{Study},
};
use serde_json::Value;
use solid_domain::{
    AssemblyGraph, OctosCandidatePlan, OctosOptimizationReport, OptimizerUnitAssignment, PartNode,
    ProcessKind,
};
use solid_moldflow::mechanics::Programs;
use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

#[derive(Debug, Clone)]
pub struct OctosOptimizeRequest<'a> {
    pub assembly_path: Option<&'a Path>,
    pub active_assembly: Option<&'a AssemblyGraph>,
    pub batch_qty: u32,
    pub target_unit_cost_cny: f64,
    pub min_load_kg: f64,
    pub min_fos: f64,
    pub locked_part_ids: &'a [String],
}

/// Tool 56 entry point: run full 3-stage autonomous multi-step generative optimization.
#[allow(clippy::disallowed_types, clippy::disallowed_methods)]
pub fn octos_optimize_design(
    req: &OctosOptimizeRequest<'_>,
) -> Result<OctosOptimizationReport, String> {
    optimize(req, None, &Value::Null, req.batch_qty.max(5000))
}

struct OptionRow {
    kind: ProcessKind,
    price: f64,
    tool: f64,
    scaled: f64,
    margin: f64,
    errors: Vec<String>,
}

fn prices(
    p: &PartNode,
    k: ProcessKind,
    rates: &Value,
    batch: u32,
    scale: u32,
    shared: bool,
) -> Option<(f64, f64, f64)> {
    if !rates.is_null() {
        let (unit, tool) = crate::release::quoted_price(rates, &p.part_id, k, batch)?;
        return Some((
            unit,
            tool,
            crate::release::quoted_price(rates, &p.part_id, k, scale)?.0,
        ));
    }
    let quote = |n| {
        solid_ingest::assembly::quote_for_unit(&p.metrics, n, p.steel_tool(), shared)
            .1
            .into_iter()
            .find(|q| q.process == k)
    };
    let q = quote(batch)?;
    Some((
        q.unit_cost_cny,
        q.tooling_cost_cny,
        quote(scale)?.unit_cost_cny,
    ))
}

pub fn optimize(
    req: &OctosOptimizeRequest<'_>,
    settings: Option<&Programs>,
    rates: &Value,
    scale: u32,
) -> Result<OctosOptimizationReport, String> {
    optimize_with_pool(req,settings,rates,scale,&Value::Null)
}

pub fn optimize_with_pool(req:&OctosOptimizeRequest<'_>, settings:Option<&Programs>, rates:&Value,
    scale:u32, pool:&Value)->Result<OctosOptimizationReport,String>{
    let allowed=crate::structural::process_pool(pool)?;
    let start = std::time::Instant::now();
    let batch = req.batch_qty;
    let cap = req.target_unit_cost_cny;
    if !(1..=1_000_000).contains(&batch)
        || !(batch..=1_000_000).contains(&scale)
        || !cap.is_finite()
        || cap < 0.
    {
        return Err("批量、放量批次或预算无效".into());
    }
    let owned;
    let g = if let Some(path) = req.assembly_path {
        let tmp = std::env::temp_dir().join(format!("octos-{}", std::process::id()));
        owned = load_any_assembly_for_v24(path, batch, &tmp)?;
        &owned
    } else {
        req.active_assembly.ok_or("Assembly required")?
    };
    let locks: HashSet<_> = req.locked_part_ids.iter().map(String::as_str).collect();
    if settings.is_some()
        && locks
            .iter()
            .any(|id| !g.parts.iter().any(|p| p.part_id == *id))
    {
        return Err("方案包含其他工程的锁定件".into());
    }
    let study = Study::run(g, settings, req.min_load_kg * 9.81, req.min_fos, true)?;
    let mut groups: BTreeMap<(bool, String), Vec<&PartNode>> = BTreeMap::new();
    for p in &g.parts {
        let key = if g
            .units
            .iter()
            .any(|u| u.unit_id == p.unit_id && u.locked_indivisible)
        {
            (true, p.unit_id.clone())
        } else {
            (false, p.part_id.clone())
        };
        groups.entry(key).or_default().push(p);
    }
    let strategies = [
        ("plan_a_cost_min", "A · 优先低模费"),
        ("plan_b_balanced_star", "B · 首批单价"),
        ("plan_c_mass_steel", "C · 放量单价"),
    ];
    let mut plans = vec![];
    for (strategy, (plan_id, title)) in strategies.into_iter().enumerate() {
        let mut assignments = BTreeMap::new();
        let mut units = Vec::new();
        let mut stress = BTreeMap::new();
        let mut errors = vec![];
        let (mut price, mut tool, mut scaled) = (0., 0., 0.);
        for ((locked, id), parts) in &groups {
            let mut options = vec![];
            for k in allowed
                .iter().copied()
                .chain([ProcessKind::StandardHardware])
            {
                if parts.iter().any(|p| {
                    p.is_purchased() != (k == ProcessKind::StandardHardware)
                        || (locks.contains(p.part_id.as_str()) && p.assigned_process != k)
                }) {
                    continue;
                }
                let mut row = OptionRow {
                    kind: k,
                    price: 0.,
                    tool: 0.,
                    scaled: 0.,
                    margin: f64::INFINITY,
                    errors: vec![],
                };
                for p in parts {
                    let Some((cost, tool, scaled)) = prices(p, k, rates, batch, scale, *locked && parts.len() > 1) else {
                        row.price = f64::INFINITY;
                        break;
                    };
                    row.price += cost;
                    row.tool += tool;
                    row.scaled += scaled;
                    if k == ProcessKind::StandardHardware {
                        continue;
                    }
                    if let Some(e) = study.process_limit(p, k) {
                        row.errors.push(format!("{} · {e}", p.part_id));
                    }
                    if let Some(r) = study.get(p, k) {
                        let limit = r.deflection_limit_mm.unwrap_or(0.);
                        let ratio = (r.min_fos / study.target).min(limit / r.max_disp_mm);
                        row.margin = row.margin.min(ratio);
                        if r.verdict != "PASS" {
                            row.errors.push(format!(
                                "{} · {:.2}× / {:.3} mm",
                                p.part_id, r.min_fos, r.max_disp_mm
                            ));
                        }
                    } else {
                        row.margin = 0.;
                        row.errors.push(format!(
                            "{} · {}",
                            p.part_id,
                            study
                                .errors
                                .get(&p.part_id)
                                .map_or("材料结果缺失", String::as_str)
                        ));
                    }
                }
                if row.price.is_finite() {
                    options.push(row);
                }
            }
            // If a group has no feasible process, show its best measured margin
            // and failure instead of a synthetic pass or a fabricated upgrade.
            let best = options
                .iter()
                .min_by(|a, b| {
                    let rank = |o: &OptionRow| {
                        if !o.errors.is_empty() {
                            (-o.margin, o.price)
                        } else {
                            match strategy {
                                0 => (o.tool, o.price),
                                1 => (o.price, o.tool),
                                _ => (o.scaled, o.price),
                            }
                        }
                    };
                    let (x, y) = rank(a);
                    let (u, v) = rank(b);
                    a.errors
                        .len()
                        .cmp(&b.errors.len())
                        .then(x.total_cmp(&u))
                        .then(y.total_cmp(&v))
                        .then(b.margin.total_cmp(&a.margin))
                })
                .ok_or_else(|| format!("没有符合锁定与报价约束的制造工艺 · {id}"))?;
            let k = best.kind;
            price += best.price;
            tool += best.tool;
            scaled += best.scaled;
            errors.extend(best.errors.iter().cloned());
            let mut materials = std::collections::BTreeSet::new();
            for p in parts {
                assignments.insert(p.part_id.clone(), k);
                if let Some(r) = study.get(p, k) {
                    stress.insert(
                        p.part_id.clone(),
                        r.summary_values(),
                    );
                    materials.insert(r.material_id.clone());
                }
            }
            if k == ProcessKind::StandardHardware {
                materials.insert("standard_catalog".into());
            }
            units.push(OptimizerUnitAssignment {
                unit_id: id.clone(),
                display_name: parts[0].display_name.clone(),
                process: k,
                material_id: materials.into_iter().collect::<Vec<_>>().join("/"),
                part_count: parts.len(),
                unit_cost_cny: best.price,
                tooling_cny: best.tool,
                locked: *locked || parts.iter().any(|p| locks.contains(p.part_id.as_str())),
            });
        }
        let min_fos = stress
            .values()
            .map(|s| s[0])
            .min_by(f64::total_cmp)
            .unwrap_or(0.);
        let valid = errors.is_empty()
            && !stress.is_empty()
            && stress.len()
                == g.parts
                    .iter()
                    .filter(|p| !p.is_purchased())
                    .count();
        let meets = price <= cap;
        let explanation=format!("{title} · 首批 {batch} 台 ¥{price:.2}/台 · 放量 {scale} 台 ¥{scaled:.2}/台 · 最低安全 {min_fos:.2}× · {}",
            errors.first().map_or(if !valid{"未完成承载校核"}else if !meets{"超出预算"}else{"满足约束"},String::as_str));
        plans.push(OctosCandidatePlan {
            part_assignments: assignments,
            stress,
            plan_id: plan_id.into(),
            title_zh: title.into(),
            recommended: false,
            unit_tco_cny: price,
            mold_capex_cny: tool,
            min_fos,
            meets_cost_target: meets,
            meets_fos_target: valid,
            dfm_unit_savings_cny: 0.,
            unit_assignments: units,
            dfm_actions: errors,
            explanation_zh: explanation,
        });
    }
    let selected = plans
        .iter()
        .enumerate()
        .filter(|(_, p)| p.meets_fos_target && p.meets_cost_target)
        .min_by(|(_, a), (_, b)| {
            a.unit_tco_cny
                .total_cmp(&b.unit_tco_cny)
                .then(b.min_fos.total_cmp(&a.min_fos))
        })
        .map(|(i, _)| i);
    let mut upgraded = vec![];
    let mut recommended = String::new();
    let summary = if let Some(i) = selected {
        let p = &mut plans[i];
        p.recommended = true;
        recommended = p.plan_id.clone();
        for member in &g.parts {
            if p.part_assignments[&member.part_id] != member.assigned_process
                && study
                    .get(member, member.assigned_process)
                    .is_some_and(|r| r.verdict != "PASS")
            {
                upgraded.push(member.part_id.clone());
            }
        }
        p.explanation_zh.clone()
    } else {
        "没有同时满足载荷、变形和预算的方案，请检查单件结果与约束".into()
    };
    Ok(OctosOptimizationReport {
        assembly_name: g.assembly_name.clone(),
        batch_qty: batch,
        target_unit_cost_cny: cap,
        min_load_kg: req.min_load_kg,
        min_fos_req: req.min_fos,
        locked_part_ids: req.locked_part_ids.to_vec(),
        solve_time_ms: start.elapsed().as_millis() as u64,
        fea_audited_parts: study.rows.len(),
        fea_upgraded_parts: upgraded,
        recommended_plan_id: recommended,
        summary_zh: summary,
        plans,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn octos_optimizer_returns_three_quantitative_plans_respecting_locks() {
        let tmp = std::env::temp_dir().join(format!("solid_octos_opt_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let stl = tmp.join("robot_pod.stl");
        let mut ascii = String::new();
        for (name, dims, shift) in [
            ("base_link", [140.0, 90.0, 32.0], [0.0, 0.0, 16.0]),
            ("arm_strut", [150.0, 14.0, 8.0], [0.0, 0.0, 44.0]),
        ] {
            let tris = solid_ingest::assembly::make_box_triangles(dims);
            ascii.push_str(&format!("solid {}\n", name));
            for [a, b, c] in tris {
                ascii.push_str("  facet normal 0 0 1\n    outer loop\n");
                for p in [a, b, c] {
                    ascii.push_str(&format!(
                        "      vertex {:.4} {:.4} {:.4}\n",
                        p[0] + shift[0],
                        p[1] + shift[1],
                        p[2] + shift[2]
                    ));
                }
                ascii.push_str("    endloop\n  endfacet\n");
            }
            ascii.push_str(&format!("endsolid {}\n", name));
        }
        std::fs::write(&stl, ascii).unwrap();

        let rep = octos_optimize_design(&OctosOptimizeRequest {
            assembly_path: Some(&stl),
            active_assembly: None,
            batch_qty: 200,
            target_unit_cost_cny: 10_000.0,
            min_load_kg: 1.0,
            min_fos: 2.0,
            locked_part_ids: &["base_link".to_string()],
        })
        .expect("octos_optimize_design must succeed");

        assert_eq!(rep.plans.len(), 3);
        assert_eq!(rep.plans[0].plan_id, "plan_a_cost_min");
        assert_eq!(rep.plans[1].plan_id, "plan_b_balanced_star");
        assert_eq!(rep.plans[2].plan_id, "plan_c_mass_steel");
        assert!(rep.fea_audited_parts >= 2);
        assert_eq!(rep.plans.iter().filter(|p| p.recommended).count(), 1);
        assert!(rep.plans.iter().all(|p| p.unit_tco_cny > 0.0));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
