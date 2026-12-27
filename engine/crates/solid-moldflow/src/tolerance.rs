//! Linearized surface errors at the measured closest pair, in world axes.
//! A draw is a manufactured assembly. An outward error on a part is shared
//! by every pair containing that part. Three independent directional errors
//! project onto each interface using its absolute direction cosines.
use super::*;
use std::collections::BTreeMap;

const MODEL: &str = "shared_part_xyz_surface_errors_v1";
const LIMIT: f64 = 0.5;

#[derive(Default)]
struct Stats {
    mean: f64,
    m2: f64,
    failed: usize,
}

impl Stats {
    fn record(&mut self, x: f64, n: usize) {
        let delta = x - self.mean;
        self.mean += delta / (n as f64);
        self.m2 += delta * (x - self.mean);
        self.failed += usize::from(!(0.0..=LIMIT).contains(&x));
    }
}

struct Interface<'a> {
    pair: &'a DeformedPairAudit,
    indices: [usize; 2],
    sigma: f64,
    stats: Stats,
}

fn worst_trial(
    rng: &mut SplitMix64,
    draws: &mut [[f64; 3]],
    sigma: &[f64],
    pairs: &mut [Interface],
    n: usize,
) -> f64 {
    for (v, &sd) in draws.iter_mut().zip(sigma) {
        *v = std::array::from_fn(|_| rng.next_normal() * sd);
    }
    let mut worst = LIMIT * 0.5;
    for p in pairs {
        let [a, b] = p.indices;
        let d = (0..3)
            .map(|i| p.pair.axis_weights[i] * (draws[a][i] + draws[b][i]))
            .sum::<f64>();
        let x = p.pair.deformed_clearance_mm - d;
        p.stats.record(x, n);
        if (x - LIMIT * 0.5).abs() > (worst - LIMIT * 0.5).abs() {
            worst = x
        }
    }
    worst
}

pub fn yield_from_fit(
    asm: &AssemblyGraph,
    fit: &AssemblyDeformedFitReport,
    trials: usize,
    seed: u64,
) -> Result<AssemblyMonteCarloYieldReport, String> {
    let start = std::time::Instant::now();
    let n = trials.clamp(100, 10_000);
    let seed = if seed == 0 { 2026_0300 } else { seed };
    let mut report = AssemblyMonteCarloYieldReport {
        assembly_name: asm.assembly_name.clone(),
        source_path: fit.source_path.clone(),
        trials: 0,
        seed,
        sampling_model: MODEL.into(),
        passing_trials: 0,
        limiting_pair: None,
        incomplete: false,
        pre_fix_yield_pct: 0.,
        post_fix_yield_pct: 0.,
        cpk_pre: 0.,
        cpk_post: 0.,
        target_yield_pct: 98.,
        yield_gate_pass: false,
        histogram_bins: vec![],
        worst_contributors: vec![],
        summary_zh: "无相邻配合件，装配良率不适用".into(),
        solve_time_ms: 0,
    };
    if fit.pairs.is_empty() {
        return Ok(report);
    }
    if fit.auto_compensated || fit.assembly_name != asm.assembly_name || fit.pairs.len() != fit.pair_count {
        return Err("Sampling requires the current unmodified fit measurements".into());
    }
    // Stable ID order makes results independent of UI sort order.
    let members = asm
        .parts
        .iter()
        .map(|p| (p.part_id.as_str(), p))
        .collect::<BTreeMap<_, _>>();
    if members.len() != asm.parts.len() {
        return Err("Duplicate assembly member".into());
    }
    report.incomplete = fit.fields.len() != members.len() || fit.fields.values().any(|f| !f.valid());
    let mut sigma = Vec::new();
    let mut ids = BTreeMap::new();
    for (id, p) in members {
        let span = p.metrics.bbox_size_mm.into_iter().fold(0f32, f32::max);
        ids.insert(id, (sigma.len(), p.assigned_process));
        sigma.push(process_tolerance_3sigma_and_warp_mm(p.assigned_process, span as f64).0 / 3.);
    }
    let mut pairs = Vec::new();
    let mut total_var = 0.;
    for p in &fit.pairs {
        let Some(&(a, pa)) = ids.get(p.part_a.as_str()) else {
            return Err("Unknown member".into());
        };
        let Some(&(b, pb)) = ids.get(p.part_b.as_str()) else {
            return Err("Unknown member".into());
        };
        if pa != p.process_a
            || pb != p.process_b
            || a == b
            || !p.deformed_clearance_mm.is_finite()
            || p.axis_weights.iter().any(|x| !x.is_finite() || *x < 0.)
            || (p.axis_weights.iter().map(|x| x * x).sum::<f64>() - 1.).abs() > 1e-5
        {
            return Err("Invalid sampling surface or assignment".into());
        }
        report.incomplete |= p.unresolved || p.approximate;
        let sd = sigma[a].hypot(sigma[b]);
        total_var += sd * sd;
        pairs.push(Interface {
            pair: p,
            indices: [a, b],
            sigma: sd,
            stats: Stats::default(),
        });
    }
    pairs.sort_by(|a, b| a.pair.pair_id.cmp(&b.pair.pair_id));
    let mut rng = SplitMix64(seed);
    let mut draws = vec![[0.; 3]; sigma.len()];
    let samples = (1..=n)
        .map(|i| worst_trial(&mut rng, &mut draws, &sigma, &mut pairs, i))
        .collect::<Vec<_>>();
    let mut contributors = Vec::new();
    for trial in pairs {
        let p = trial.pair;
        let s = trial.stats;
        let sd = (s.m2 / (n - 1) as f64).sqrt();
        if !sd.is_finite() || sd <= 0. {
            return Err("Insufficient capability data".into());
        }
        let fail = round2(100. * s.failed as f64 / n as f64);
        contributors.push(ToleranceContributor {
            pair_id: p.pair_id.clone(),
            part_a: p.part_a.clone(),
            part_b: p.part_b.clone(),
            process_a: p.process_a,
            process_b: p.process_b,
            axis_weights: p.axis_weights,
            mean_mm: s.mean,
            expected_mm: p.deformed_clearance_mm,
            measured_sigma_mm: sd,
            cpk: round2(s.mean.min(LIMIT - s.mean) / (3. * sd)),
            failed_trials: s.failed,
            sigma_mm: trial.sigma,
            variance_share_pct: round2(100. * trial.sigma.powi(2) / total_var),
            pre_fail_rate_pct: fail,
            post_fail_rate_pct: fail,
        });
    }
    contributors.sort_by(|a, b| {
        a.cpk
            .total_cmp(&b.cpk)
            .then(b.failed_trials.cmp(&a.failed_trials))
    });
    let cpk = contributors[0].cpk;
    report.limiting_pair = Some(contributors[0].pair_id.clone());
    report.worst_contributors = contributors;
    let count = 20;
    let lo = samples.iter().copied().fold(-0.4_f64, f64::min);
    let hi = samples.iter().copied().fold(0.6_f64, f64::max);
    let width = (hi - lo) / count as f64;
    let mut bins = (0..count)
        .map(|i| YieldHistogramBin {
            center_mm: lo + (i as f64 + 0.5) * width,
            pre_fix_count: 0,
            post_fix_count: 0,
            failed_trials: 0,
        })
        .collect::<Vec<_>>();
    for x in samples {
        let bin = &mut bins[(((x - lo) / width).floor() as usize).min(count - 1)];
        bin.pre_fix_count += 1;
        bin.post_fix_count += 1;
        if (0.0..=LIMIT).contains(&x) {
            report.passing_trials += 1
        } else {
            bin.failed_trials += 1
        }
    }
    let pct = round2(100. * report.passing_trials as f64 / n as f64);
    report.pre_fix_yield_pct = pct;
    report.post_fix_yield_pct = pct;
    report.cpk_pre = cpk;
    report.cpk_post = cpk;
    report.histogram_bins = bins;
    report.trials = n;
    report.yield_gate_pass = !report.incomplete && 100 * report.passing_trials >= 98 * n;
    report.summary_zh = format!(
        "{n} 次 · 整机估算良率 {pct:.2}% · 最低 Cpk {cpk:.2} · {}",
        if report.incomplete {
            "几何待核"
        } else {
            "未应用补偿"
        }
    );
    report.solve_time_ms = start.elapsed().as_millis() as u64;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn controls() -> (AssemblyGraph, AssemblyDeformedFitReport) {
        let dir = std::env::temp_dir().join(format!("tolerance-controls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("stack.urdf");
        std::fs::write(&src,r#"<robot name="stack">
          <link name="left"><visual><geometry><box size=".02 .02 .02"/></geometry></visual></link>
          <link name="mid"><visual><geometry><box size=".02 .02 .02"/></geometry></visual></link>
          <link name="right"><visual><geometry><box size=".02 .02 .02"/></geometry></visual></link>
          <joint name="a" type="fixed"><parent link="left"/><child link="mid"/><origin xyz=".02025 0 0"/></joint>
          <joint name="b" type="fixed"><parent link="mid"/><child link="right"/><origin xyz=".02082 0 0"/></joint>
        </robot>"#).unwrap();
        let mut g = solid_ingest::assembly::load_universal_assembly(&src, 10, &dir, None)
            .unwrap()
            .assembly;
        for p in &mut g.parts {
            p.assigned_process = ProcessKind::Cnc;
        }
        let fit = assembly_verify_deformed_fit(&g, "stack", false).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        (g, fit)
    }

    #[test]
    fn worst_pair_includes_looseness_and_shares_realized_part_sizes() {
        let (mut g, mut fit) = controls();
        assert_eq!(fit.pairs.len(), 2);
        let loose = fit.pairs.iter().find(|p| p.deformed_clearance_mm > 0.5).unwrap();
        let mut sample = yield_from_fit(&g, &fit, 1000, 123).unwrap();
        assert_eq!(sample.limiting_pair.as_deref(), Some(loose.pair_id.as_str()));
        assert!(sample.cpk_pre < 0. && sample.matches_fit(&fit));
        assert_eq!(sample.passing_trials, 0);
        assert_eq!(
            sample
                .histogram_bins
                .iter()
                .map(|b| b.failed_trials)
                .sum::<usize>(),
            1000
        );
        assert!(sample
            .histogram_bins
            .iter()
            .filter(|b| b.pre_fix_count > 0)
            .all(|b| b.center_mm > 0.5));
        sample.limiting_pair = None;
        assert!(!sample.matches_fit(&fit));
        // At the lower limit, P(Xa+Xb <= 0, Xb+Xc <= 0) is 1/3,
        // because the two Gaussian sums have correlation 1/2.
        for p in &mut fit.pairs {
            p.deformed_clearance_mm = 0.;
        }
        let a = yield_from_fit(&g, &fit, 10_000, 314159).unwrap();
        assert!(
            a.matches_fit(&fit) && (31.5..35.).contains(&a.pre_fix_yield_pct),
            "{}",
            a.pre_fix_yield_pct
        );
        g.parts.reverse();
        fit.pairs.reverse();
        let b = yield_from_fit(&g, &fit, 10_000, 314159).unwrap();
        assert_eq!(a.passing_trials, b.passing_trials);
        assert_eq!(a.cpk_pre, b.cpk_pre);
        assert_eq!(
            serde_json::to_value(a.histogram_bins).unwrap(),
            serde_json::to_value(b.histogram_bins).unwrap()
        );
    }
}
