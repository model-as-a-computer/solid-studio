//! Two projections of the same discrete process allocation problem. A
//! manufacturing unit contributes one indivisible choice. Price and utility
//! sum across members, while peak member displacement takes their maximum.
use crate::structural::Study;
use solid_domain::{AssemblyGraph, MdoMemberOption, MdoPartAllocation, MdoTradeoff, ProcessKind};
use std::collections::BTreeMap;

#[derive(Clone, Default)]
struct State {
    cents: i64,
    quality: i64,
    displacement: f64,
    choices: Vec<u8>,
}

struct UnitOption {
    cents: i64,
    quality: i64,
    displacement: f64,
    members: Vec<(usize, usize)>,
}

pub(super) struct Solution {
    pub parts: Vec<MdoPartAllocation>,
    pub quality: Vec<MdoTradeoff>,
    pub stiffness: Vec<MdoTradeoff>,
    pub feasible_options: Vec<MdoMemberOption>,
    pub sampled: bool,
}

fn within(cost: i64, cap: Option<f64>) -> bool {
    cap.is_none_or(|b| cost as f64 / 100. <= b)
}

fn extend(
    states: &mut Vec<State>,
    options: &[UnitOption],
    cap: Option<f64>,
    stiffness: bool,
    limit: usize,
) -> bool {
    let mut next = Vec::with_capacity(states.len() * options.len());
    for state in states.iter() {
        for (k, o) in options.iter().enumerate() {
            let mut s = state.clone();
            s.cents += o.cents;
            s.quality += o.quality;
            s.displacement = s.displacement.max(o.displacement);
            s.choices.push(k as u8);
            next.push(s);
        }
    }
    next.sort_by(|a, b| {
        a.cents.cmp(&b.cents).then_with(|| {
            if stiffness {
                a.displacement
                    .total_cmp(&b.displacement)
                    .then(b.quality.cmp(&a.quality))
            } else {
                b.quality
                    .cmp(&a.quality)
                    .then(a.displacement.total_cmp(&b.displacement))
            }
        })
    });
    let mut best_score = i64::MIN;
    let mut least_disp = f64::INFINITY;
    // Keep the cheapest complete plan for the infeasibility explanation.
    // The public frontiers themselves contain only feasible plans.
    let cheapest = next[0].cents;
    next.retain(|s| {
        if s.cents != cheapest && !within(s.cents, cap) {
            return false;
        }
        let keep = if stiffness {
            s.displacement < least_disp
        } else {
            s.quality > best_score
        };
        if keep {
            best_score = s.quality;
            least_disp = s.displacement;
        }
        keep
    });
    let sampled = next.len() > limit;
    if sampled {
        let end = next.len() - 1;
        let stride = end.div_ceil(limit - 1);
        let mut i = 0;
        next.retain(|_| {
            let keep = i % stride == 0 || i == end;
            i += 1;
            keep
        });
    }
    *states = next;
    sampled
}

pub(super) fn solve(
    asm: &AssemblyGraph,
    study: &Study,
    candidates: Vec<Vec<MdoPartAllocation>>,
    cap: Option<f64>,
) -> Result<Solution, String> {
    let mut groups = BTreeMap::new();
    for (idx, p) in asm.parts.iter().enumerate() {
        let group = if asm
            .units
            .iter()
            .any(|u| u.unit_id == p.unit_id && u.locked_indivisible)
        {
            (true, p.unit_id.as_str())
        } else {
            (false, p.part_id.as_str())
        };
        groups.entry(group).or_insert_with(Vec::new).push(idx);
    }
    if groups.is_empty() || candidates.len() != asm.parts.len() {
        return Err("Incomplete part list".into());
    }
    let has_members = asm.parts.iter().any(|p| !p.metrics.is_tiny_hardware);
    let mut scores = vec![State::default()];
    let mut deflections = scores.clone();
    let mut catalog = Vec::new();
    let mut feasible_options = Vec::new();
    let mut sampled = false;
    // Bound both the search and the serialized process lists on large imports.
    let limit = (80_000 / asm.parts.len()).clamp(16, 2048);
    for ((_, id), members) in groups {
        let mut options = Vec::new();
        for process in [
            ProcessKind::Mold,
            ProcessKind::Cnc,
            ProcessKind::SlsMjf,
            ProcessKind::Fdm,
            ProcessKind::Sla,
            ProcessKind::StandardHardware,
        ] {
            let Some(indices) = members
                .iter()
                .map(|idx| {
                    candidates[*idx]
                        .iter()
                        .position(|a| {
                            a.chosen_process == process && !a.eliminated.iter().any(|e| e.process == process)
                        })
                        .map(|k| (*idx, k))
                })
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let mut option = UnitOption {
                cents: 0,
                quality: 0,
                displacement: 0.,
                members: indices,
            };
            for &(p, k) in &option.members {
                let a = &candidates[p][k];
                option.cents += (a.unit_cost_cny * 100.).round() as i64;
                option.quality += (a.composite_score * 100.).round() as i64;
                let stress = if process == ProcessKind::StandardHardware {
                    None
                } else {
                    let r = study
                        .get(&asm.parts[p], process)
                        .filter(|r| r.verdict == "PASS")
                        .ok_or("Missing member study")?;
                    option.displacement = option.displacement.max(r.max_disp_mm);
                    Some(r.summary_values())
                };
                feasible_options.push(MdoMemberOption {
                    part_id: a.part_id.clone(),
                    process,
                    unit_cost_cny: a.unit_cost_cny,
                    tooling_cost_cny: a.tooling_cost_cny,
                    stress,
                    dimensions: [
                        a.score_strength,
                        a.score_detail,
                        a.score_tolerance,
                        a.score_tco,
                        a.score_lead_time,
                        a.score_defect_risk,
                    ],
                    composite_score: a.composite_score,
                });
            }
            options.push(option);
        }
        if options.is_empty() {
            let reasons = members
                .iter()
                .flat_map(|i| &candidates[*i])
                .filter_map(|r| {
                    r.eliminated
                        .iter()
                        .find(|e| e.process == r.chosen_process)
                        .map(|e| format!("{} {} {}", r.part_id, e.process.display_zh(), e.reason_zh))
                })
                .take(6)
                .collect::<Vec<_>>();
            return Err(format!(
                "{id} 没有满足负载、表面和单元锁定约束的共同工艺 · {}",
                reasons.join(" / ")
            ));
        }
        sampled |= extend(&mut scores, &options, cap, false, limit);
        if has_members {
            sampled |= extend(&mut deflections, &options, cap, true, limit);
        }
        catalog.push(options);
    }
    let resolve = |s: &State| {
        let mut indices = vec![0; asm.parts.len()];
        for (options, &choice) in catalog.iter().zip(&s.choices) {
            for &(idx, k) in &options[choice as usize].members {
                indices[idx] = k;
            }
        }
        indices.into_iter().enumerate().map(|(i, k)| &candidates[i][k])
    };
    let parts = resolve(scores.last().ok_or("No feasible plan")?)
        .cloned()
        .collect();
    let points = |states: &[State]| {
        states
            .iter()
            .filter(|s| within(s.cents, cap))
            .map(|s| MdoTradeoff {
                unit_cost_cny: s.cents as f64 / 100.,
                composite_score: s.quality as f64 / (100. * asm.parts.len() as f64),
                max_member_disp_mm: has_members.then_some(s.displacement),
                processes: resolve(s).map(|a| a.chosen_process).collect(),
            })
            .collect::<Vec<_>>()
    };
    let quality = points(&scores);
    let stiffness = if has_members { points(&deflections) } else { vec![] };
    Ok(Solution {
        parts,
        quality,
        stiffness,
        feasible_options,
        sampled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn option(cents: i64, quality: i64, displacement: f64) -> UnitOption {
        UnitOption {
            cents,
            quality,
            displacement,
            members: vec![],
        }
    }
    #[test]
    fn cost_stiffness_and_quality_rank_different_plans_and_honor_the_exact_cap() {
        let first = [
            option(150, 50, 0.9),
            option(225, 70, 0.7),
            option(350, 60, 0.35),
            option(500, 99, 0.01),
        ];
        let second = [option(50, 30, 0.55), option(175, 42, 0.82)];
        let mut score = vec![State::default()];
        let mut disp = score.clone();
        for options in [&first[..], &second[..]] {
            assert!(!extend(&mut score, options, Some(4.009), false, 2048));
            assert!(!extend(&mut disp, options, Some(4.009), true, 2048));
        }
        assert_eq!(
            score.iter().map(|s| (s.cents, s.quality)).collect::<Vec<_>>(),
            [(200, 80), (275, 100), (400, 112)]
        );
        assert_eq!(
            disp.iter().map(|s| (s.cents, s.displacement)).collect::<Vec<_>>(),
            [(200, 0.9), (275, 0.7), (400, 0.55)]
        );
        assert_eq!(score.last().unwrap().choices, [1, 1]);
        assert_eq!(disp.last().unwrap().choices, [2, 0]);
        assert!(!within(400, Some(3.999)));
    }
}
