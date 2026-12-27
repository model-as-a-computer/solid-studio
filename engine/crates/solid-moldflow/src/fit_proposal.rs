//! Trial the existing datum offsets, on separate meshes, before proposing
//! an edit. A scalar clearance delta is insufficient, because the nearest
//! features, material distortion and limiting pair can all change.
use super::*;
use crate::datum_lock::{datum_lock_and_offset, DatumLockRequest};
use solid_domain::{DeformedCompensationAction, FitProposal};
use solid_geometry::allowance::{self, Kind};
use std::collections::BTreeMap;

pub(super) fn trial(
    asm: &AssemblyGraph,
    before: &AssemblyDeformedFitReport,
    mut meshes: Vec<TriMeshMm>,
    programs: Option<&crate::mechanics::Programs>,
    cooling: &str,
    trials: usize,
    seed: u64,
) -> Result<FitProposal, String> {
    if before.pairs.iter().any(|p| p.unresolved) || before.fields.values().any(|f| !f.valid()) {
        return Err("存在未解配合或未验证的变形面".into());
    }
    let rules = datum_lock_and_offset(&DatumLockRequest {
        assembly: asm,
        source_path: &before.source_path,
        spatial_pins: &[],
        project_dir: None,
    })?;
    let mut plans = BTreeMap::new();
    let mut design = asm.clone();
    for (p, m) in design.parts.iter_mut().zip(&mut meshes) {
        let id = &p.part_id;
        let Some(rules) = rules.proposed_corrections.get(id) else {
            continue;
        };
        if p.assigned_process == ProcessKind::StandardHardware
            || p.metrics.is_tiny_hardware
            || rules.iter().any(|r| r.kind == Kind::Insert)
            || !before
                .pairs
                .iter()
                .any(|q| (&q.part_a == id || &q.part_b == id) && q.deformed_clearance_mm < 0.25)
        {
            continue;
        }
        let input = m
            .tris
            .iter()
            .map(|t| t.map(|v| v.map(|x| x as f32)))
            .collect::<Vec<_>>();
        let (output, plan) = allowance::prepare(&input, p.assigned_process.as_str(), rules, &[])?;
        let tris = output.into_iter().map(|t| t.map(|v| v.map(f64::from))).collect();
        *m = TriMeshMm::from_tris(tris)?;
        p.metrics = solid_ingest::assembly::compute_part_metrics(&m.tris, id, &p.meshbin_path);
        if !p.metrics.is_watertight || p.metrics.is_tiny_hardware {
            return Err("候选几何未通过实体校验".into());
        }
        plans.insert(id.clone(), plan);
    }
    if plans.is_empty() {
        return Err("未发现可安全让位的端面或直通孔".into());
    }
    let after = measure(&design, &before.source_path, &meshes, programs, cooling)?;
    let baseline = yield_from_fit(asm, before, trials, seed)?;
    let sampling = yield_from_fit(&design, &after, trials, seed)?;
    let proposal = FitProposal {
        plans,
        after: Box::new(after),
        sampling,
    };
    if !proposal.improves(before, &baseline) {
        return Err("候选让位未能改善整机公差或存在待核配合".into());
    }
    Ok(proposal)
}

pub(super) fn attach(fit: &mut AssemblyDeformedFitReport, trial: FitProposal) {
    for (p, q) in fit.pairs.iter_mut().zip(&trial.after.pairs) {
        p.compensated_clearance_mm = q.deformed_clearance_mm;
    }
    fit.clash_count_post = trial.after.clash_count_pre;
    fit.loose_gap_count_post = trial.after.loose_gap_count_pre;
    for (id, plan) in &trial.plans {
        for rule in &plan.rules {
            let bore = rule.kind == Kind::Bore;
            let relief = (rule.after_mm - rule.before_mm).abs() as f64 * if bore { 0.5 } else { 1. };
            fit.compensations.push(DeformedCompensationAction {
                target_part: id.clone(),
                non_datum_relief_mm: relief,
                pair_id: rule.key.clone(),
                rationale_zh: format!(
                    "试算 {id} · {} {:.3} → {:.3} mm",
                    if bore { "孔径" } else { "端面" },
                    rule.before_mm,
                    rule.after_mm
                ),
            });
        }
    }
    fit.proposal_note = format!(
        "试算 {} 处补偿 · 预计良率 {:.1}% · 尚未应用",
        fit.compensations.len(),
        trial.sampling.pre_fix_yield_pct
    );
    fit.proposal = Some(trial);
}
