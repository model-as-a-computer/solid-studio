//! Tool 44. Price the same members and processes used for the load check.
//! Keep the proposal separate from the live assembly until all guards pass.
use solid_domain::{
    AssemblyGraph, DecisionState, ManufacturingUnit, ParetoUnitAllocation, ProcessKind,
    ProcessMixOptimizationReport, TcoCurvePoint, TcoRampCurves,
};
use solid_ingest::assembly::{default_unit_id, default_unit_name, quote_for_unit};
use solid_moldflow::{
    mechanics::Programs,
    member::{Study, MANUFACTURED},
};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, PartialEq)]
enum Route {
    Print,
    Hybrid,
    Steel,
}
impl Route {
    fn steel(self) -> bool {
        self == Self::Steel
    }
    fn name(self) -> &'static str {
        match self {
            Self::Print => "zero_mold",
            Self::Hybrid => "balanced_optimal",
            Self::Steel => "steel_mass",
        }
    }
}
fn money(x: f64) -> f64 {
    (100. * x).round() / 100.
}

pub(crate) fn validate(asm: &AssemblyGraph, batch: u32) -> Result<(), String> {
    if !(1..=1_000_000).contains(&batch) || asm.parts.is_empty() {
        return Err("Invalid batch or empty model".into());
    }
    let mut parts = HashSet::new();
    let mut units = HashSet::new();
    for u in &asm.units {
        if !units.insert(&u.unit_id) {
            return Err(format!("Duplicate unit {}", u.unit_id));
        }
        let members = asm.parts.iter().filter(|p| p.unit_id == u.unit_id);
        if members.clone().count() != u.part_ids.len()
            || members.clone().any(|p| !u.part_ids.contains(&p.part_id))
            || (u.locked_indivisible
                && (u.part_ids.is_empty() || members.clone().any(|p| p.assigned_process != u.process)))
        {
            return Err(format!("Inconsistent manufacturing unit {}", u.unit_id));
        }
    }
    for p in &asm.parts {
        if !parts.insert(&p.part_id)
            || !units.contains(&p.unit_id)
            || p.is_purchased() && !p.metrics.is_tiny_hardware
        {
            return Err(format!("Invalid or unmapped assembly member {}", p.part_id));
        }
    }
    Ok(())
}

struct Group {
    members: Vec<usize>,
    allowed: Vec<ProcessKind>,
    locked: bool,
}
fn groups(asm: &AssemblyGraph, study: &Study) -> Vec<Group> {
    let mut membership = BTreeMap::new();
    for (i, p) in asm.parts.iter().enumerate() {
        let locked = asm
            .units
            .iter()
            .any(|u| u.locked_indivisible && u.unit_id == p.unit_id);
        let key = if locked {
            (true, &p.unit_id)
        } else {
            (false, &p.part_id)
        };
        membership.entry(key).or_insert_with(Vec::new).push(i);
    }
    membership
        .into_iter()
        .map(|((locked, _), members)| {
            let allowed = if members.iter().all(|&i| asm.parts[i].is_purchased()) {
                vec![ProcessKind::StandardHardware]
            } else {
                MANUFACTURED
                    .iter()
                    .copied()
                    .filter(|&k| {
                        members.iter().all(|&i| {
                            let p = &asm.parts[i];
                            study.process_limit(p, k).is_none()
                                && study.get(p, k).is_some_and(|r| r.verdict == "PASS")
                        })
                    })
                    .collect()
            };
            Group {
                members,
                allowed,
                locked,
            }
        })
        .collect()
}

// For fixed batch and tool family, cost is additive across indivisible
// groups. Taking each feasible group minimum gives the global cost minimum.
fn plan(asm: &AssemblyGraph, groups: &[Group], n: u32, route: Route) -> (f64, Vec<Option<ProcessKind>>) {
    let mut total = 0.;
    let mut result = vec![None; asm.parts.len()];
    for group in groups {
        let rows = group
            .members
            .iter()
            .map(|&i| quote_for_unit(&asm.parts[i].metrics, n, Some(route.steel()), group.locked && group.members.len() > 1).1)
            .collect::<Vec<_>>();
        let options = group
            .allowed
            .iter()
            .copied()
            .filter(|&k| route != Route::Print || k != ProcessKind::Mold);
        let choice = options
            .filter_map(|kind| {
                let unit = rows
                    .iter()
                    .map(|quotes| quotes.iter().find(|q| q.process == kind).map(|q| q.unit_cost_cny))
                    .sum::<Option<f64>>()?;
                Some((kind, unit))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((kind, cost)) = choice {
            total += cost;
            for &i in &group.members {
                result[i] = Some(kind);
            }
        }
    }
    (money(total), result)
}

fn curves(asm: &AssemblyGraph, groups: &[Group]) -> TcoRampCurves {
    let batch_points = vec![50, 100, 135, 200, 500, 1000, 2400, 5000];
    let price = |n, route| {
        let (total, choices) = plan(asm, groups, n, route);
        choices.iter().all(Option::is_some).then_some(total)
    };
    let points = batch_points
        .iter()
        .map(|&n| TcoCurvePoint {
            batch_qty: n,
            zero_mold_unit_cny: price(n, Route::Print),
            hybrid_al_mold_unit_cny: price(n, Route::Hybrid),
            steel_mass_unit_cny: price(n, Route::Steel),
        })
        .collect::<Vec<_>>();
    // Look for an actual change of winner. Equal prices throughout and
    // a permanent advantage both have no crossover. Include all tier jumps.
    let find = |a, b| {
        let wins = |q| Some(price(q, b)? < price(q, a)?);
        if wins(50)? {
            return None;
        }
        for (start, end) in [(51, 199), (200, 999), (1000, 3000), (3001, 4999), (5000, 5000)] {
            if wins(start)? {
                return Some(start);
            }
            if wins(end)? {
                let (mut lo, mut hi) = (start, end);
                while hi - lo > 1 {
                    let mid = (hi + lo) / 2;
                    if wins(mid)? {
                        hi = mid
                    } else {
                        lo = mid
                    }
                }
                return Some(hi);
            }
        }
        None
    };
    let al_beats_zero_qty = find(Route::Print, Route::Hybrid);
    let steel_beats_al_qty = find(Route::Hybrid, Route::Steel);
    let steel_5k_unit_cny = points.last().and_then(|p| p.steel_mass_unit_cny);
    TcoRampCurves {
        batch_points,
        points,
        al_beats_zero_qty,
        steel_beats_al_qty,
        steel_5k_unit_cny,
    }
}

fn assign(
    asm: &mut AssemblyGraph,
    groups: &[Group],
    kinds: &[Option<ProcessKind>],
    batch: u32,
    route: Route,
) {
    asm.batch_qty = batch;
    for group in groups {
        for &i in &group.members {
            let p = &mut asm.parts[i];
            let chosen = kinds[i].unwrap_or(p.assigned_process);
            (p.recommended_process, p.options) = quote_for_unit(&p.metrics, batch, Some(route.steel()), group.locked && group.members.len() > 1);
            if p.assigned_process != chosen {
                p.assigned_process = chosen;
                p.decision_state = DecisionState::Exploring;
            }
            if group.locked {
                if let Some(u) = asm.units.iter_mut().find(|u| u.unit_id == p.unit_id) {
                    u.process = chosen;
                }
            } else {
                let mut uid = default_unit_id(chosen);
                while asm
                    .units
                    .iter()
                    .any(|u| u.unit_id == uid && (u.locked_indivisible || u.process != chosen))
                {
                    uid.push_str("_mix");
                }
                if !asm.units.iter().any(|u| u.unit_id == uid) {
                    asm.units.push(ManufacturingUnit {
                        unit_id: uid.clone(),
                        display_name: default_unit_name(chosen).into(),
                        locked_indivisible: false,
                        process: chosen,
                        part_ids: vec![],
                        committed_count: 0,
                        total_count: 0,
                        unit_cost_cny: 0.,
                        tooling_cost_cny: 0.,
                        deliverable_label: chosen.deliverable_label().into(),
                        deliverable_ready: false,
                    });
                }
                p.unit_id = uid;
            }
        }
    }
    asm.recompute_rollup();
}

pub fn optimize_assembly_process_mix(
    asm: &mut AssemblyGraph,
    batch: u32,
    strategy: &str,
    budget: Option<f64>,
    target: f64,
) -> Result<ProcessMixOptimizationReport, String> {
    optimize(asm, batch, strategy, budget, target, 1., None)
}

pub fn optimize(
    asm: &mut AssemblyGraph,
    batch: u32,
    strategy: &str,
    budget: Option<f64>,
    target: f64,
    load_kg: f64,
    programs: Option<&Programs>,
) -> Result<ProcessMixOptimizationReport, String> {
    validate(asm, batch)?;
    if budget.is_some_and(|v| !v.is_finite() || v <= 0.) {
        return Err("Expected a positive per-unit budget".into());
    }
    let route = match strategy {
        "zero_mold" | "zero" => Route::Print,
        "balanced_optimal" | "balanced" => Route::Hybrid,
        "steel_mass" | "steel" | "mass" => Route::Steel,
        _ => return Err("Unknown allocation strategy".into()),
    };
    let study = Study::run(asm, programs, load_kg * 9.81, target, true)?;
    let group = groups(asm, &study);
    let (price, assignments) = plan(asm, &group, batch, route);
    let mut reasons = Vec::new();
    for (p, k) in asm.parts.iter().zip(&assignments) {
        if k.is_none() {
            let detail = study.errors.get(&p.part_id).map(String::as_str).unwrap_or(
                "no common process meets load, displacement, build envelope and strategy constraints",
            );
            reasons.push(format!("{}: {detail}", p.part_id));
        }
    }
    let mut candidate = asm.clone();
    assign(&mut candidate, &group, &assignments, batch, route);
    validate(&candidate, batch)?;
    let member_studies = candidate
        .parts
        .iter()
        .filter_map(|p| {
            study
                .get(p, p.assigned_process)
                .map(|r| (p.part_id.clone(), r.clone()))
        })
        .collect::<BTreeMap<_, _>>();
    let safety_guardrail_pass = reasons.is_empty()
        && candidate.parts.iter().all(|p| {
            p.is_purchased()
                || member_studies
                    .get(&p.part_id)
                    .is_some_and(|r| r.verdict == "PASS")
        });
    let total = candidate.rollup.total_unit_cost_cny;
    if reasons.is_empty() && (price - total).abs() > 0.005 {
        return Err("Member price does not match cost rollup".into());
    }
    let budget_pass = budget.is_none_or(|b| total <= b);
    if !budget_pass {
        reasons.push(format!("Proposed unit cost {total:.2} CNY exceeds budget"));
    }
    let mut units = candidate
        .units
        .iter()
        .map(|u| {
            let min_safety_factor = candidate
                .parts
                .iter()
                .filter(|p| p.unit_id == u.unit_id)
                .filter_map(|p| study.get(p, p.assigned_process).map(|r| r.min_fos))
                .reduce(f64::min);
            ParetoUnitAllocation {
                rank: 0,
                unit_id: u.unit_id.clone(),
                display_name: u.display_name.clone(),
                process: u.process,
                locked_indivisible: u.locked_indivisible,
                part_count: u.part_ids.len(),
                part_ids: u.part_ids.clone(),
                unit_cost_cny: u.unit_cost_cny,
                tooling_cny: u.tooling_cost_cny,
                cost_share_pct: 0.,
                cumulative_share_pct: 0.,
                pending_dfm_savings_cny: 0.,
                min_safety_factor,
            }
        })
        .collect::<Vec<_>>();
    units.sort_by(|a, b| {
        b.unit_cost_cny
            .total_cmp(&a.unit_cost_cny)
            .then(a.unit_id.cmp(&b.unit_id))
    });
    let mut sum = 0.;
    let mut share = 0.;
    for (i, u) in units.iter_mut().enumerate() {
        u.rank = i + 1;
        sum += u.unit_cost_cny;
        let next = if total > 0. { money(100. * sum / total) } else { 0. };
        u.cost_share_pct = money(next - share);
        u.cumulative_share_pct = next;
        share = next;
    }
    let minimum = units.iter().filter_map(|u| u.min_safety_factor).reduce(f64::min);
    let tco_curves = curves(asm, &group);
    let applied = safety_guardrail_pass && budget_pass;
    let report = ProcessMixOptimizationReport {
        assembly_name: candidate.assembly_name.clone(),
        batch_qty: batch,
        strategy: route.name().into(),
        target_unit_budget_cny: budget,
        min_safety_factor_req: target,
        achieved_min_safety_factor: minimum,
        applied,
        load_kg,
        infeasible_reasons: reasons,
        member_studies,
        safety_guardrail_pass,
        total_unit_tco_cny: total,
        total_tooling_cny: candidate.rollup.total_tooling_cny,
        total_pending_dfm_savings_cny: 0.,
        budget_pass,
        top2_share_pct: money(units.iter().take(2).map(|u| u.cost_share_pct).sum()),
        pareto_units: units,
        tco_curves,
        rollup: candidate.rollup.clone(),
    };
    if applied {
        *asm = candidate;
    }
    Ok(report)
}
