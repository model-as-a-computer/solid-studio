//! Shared evidence for the assembly gate. Desktop and issuer both check
//! the actual pairs, frame records, declared joint coverage and histogram.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FitEvidence {
    pub revision: Option<String>,
    pub source_sha256: String,
    pub members: BTreeMap<String, String>,
    pub not_applicable: bool,
    pub passed: bool,
    pub fit: AssemblyDeformedFitReport,
    pub sampling: AssemblyMonteCarloYieldReport,
    pub disassembly: AssemblyContactFitReport,
    pub joint_tests: Vec<AssemblyContactFitReport>,
    pub untested: Vec<String>,
}

impl SnapFitForceResult {
    pub fn trace_ok(&self) -> bool {
        let n = self.trace.len();
        let norm = |a: [f64; 3]| a.iter().map(|x| x * x).sum::<f64>();
        let ratio = |f: f64, s: f64| f / (self.stiffness_n_mm * self.lift_mm * s);
        if self.part_id == self.counterpart_id
            || self.part_id.is_empty()
            || self.counterpart_id.is_empty()
            || self.material.is_empty()
            || self.model != "rapier3d_quasistatic_frictionless_cantilever"
            || n < 40
            || n % 2 != 0
            || self.trace[0].stroke_mm != 0.
            || !(0.0..=0.008).contains(&self.max_flex_error_mm)
            || self.comfort_band_min_n != 12.
            || self.comfort_band_max_n != 25.
            || self.in_comfort_band != (12.0..=25.).contains(&self.insertion_force_n)
            || (norm(self.stroke_axis) - 1.).abs() > 1e-7
            || (norm(self.flex_axis) - 1.).abs() > 1e-7
            || (0..3)
                .map(|i| self.stroke_axis[i] * self.flex_axis[i])
                .sum::<f64>()
                .abs()
                > 1e-7
            || !(0.96..=1.04).contains(&ratio(self.insertion_force_n, self.lead_slope))
            || !(0.96..=1.04).contains(&ratio(self.retention_force_n, self.return_slope))
            || [
                self.stiffness_n_mm,
                self.length_mm,
                self.hook_start_mm,
                self.thickness_mm,
                self.lift_mm,
                self.elastic_limit_pct,
                self.width_mm,
            ]
            .iter()
            .any(|v| !v.is_finite() || *v <= 0.)
            || self.hook_start_mm > self.length_mm
            || self.lift_mm > self.length_mm * 0.1
            || (self.max_strain_pct - 150. * self.thickness_mm * self.lift_mm / self.length_mm.powi(2)).abs()
                > 1e-7
        {
            return false;
        }
        let mut peak = [0f64; 2];
        for (i, p) in self.trace.iter().enumerate() {
            let other = &self.trace[n - 1 - i];
            if p.withdrawing != (i < n / 2)
                || p.stroke_mm != other.stroke_mm
                || !p.stroke_mm.is_finite()
                || p.withdrawing && i > 0 && p.stroke_mm <= self.trace[i - 1].stroke_mm
                || !p.force_n.is_finite()
                || !(0.0..=self.lift_mm + 0.008).contains(&p.flex_mm)
                || p.flex_mm > 0.02 && !p.contact
                || p.force_n.abs() > 0.01 && !p.contact
            {
                return false;
            }
            let k = usize::from(p.withdrawing);
            peak[k] = peak[k].max(p.force_n);
        }
        peak == [self.insertion_force_n, self.retention_force_n]
    }
}

impl crate::SnapWindow {
    pub fn valid(&self) -> bool {
        let axis = |v: &[i8; 3]| v.iter().map(|x| x.unsigned_abs() as usize).sum::<usize>() == 1;
        !self.part_id.is_empty()
            && !self.receiver_id.is_empty()
            && self.part_id != self.receiver_id
            && axis(&self.stroke)
            && axis(&self.flex)
            && (0..3).all(|i| self.flex[i] * self.stroke[i] == 0 && self.root_mm[i].is_finite())
            && [
                self.length_mm,
                self.width_mm,
                self.thickness_mm,
                self.lip_height_mm,
                self.lip_length_mm,
                self.wall_mm,
                self.required_flex_mm,
            ]
            .iter()
            .all(|x| x.is_finite() && *x > 0.)
            && self.lip_length_mm < self.length_mm
            && self.gap_mm >= 0.
            && (self.gap_mm + self.required_flex_mm - self.lip_height_mm).abs() < 1e-5
            && self
                .side_gaps_mm
                .iter()
                .chain(&self.end_gaps_mm)
                .all(|x| x.is_finite() && *x >= 0.)
    }

    pub fn review(windows: &[Self]) -> Option<String> {
        if windows.is_empty() {
            return None;
        }
        let max = windows.iter().map(|s| s.required_flex_mm).fold(0_f64, f64::max);
        Some(format!(
            "{} 处直角卡扣 · 最大需让位 {max:.2} mm\n无导入斜面，压入力待复核",
            windows.len()
        ))
    }
}

impl AssemblyContactFitReport {
    pub fn snap_matches(&self) -> bool {
        if let Some(issue) = crate::SnapWindow::review(&self.snap_windows) {
            if !self.snap_issues.contains(&issue)
                || !self.snap_windows.iter().all(|s| {
                    s.valid()
                        && (self.joint.is_some()
                            || (self.translations_mm.contains_key(&s.part_id)
                                && self.translations_mm.contains_key(&s.receiver_id)))
                })
            {
                return false;
            }
        }
        if self.snap_fits.is_empty() {
            return self.mean_insertion_force_n == 0. && !self.snap_comfort_pass;
        }
        let mut used=BTreeSet::new();
        let mut total=0.;
        let mut pass=self.snap_issues.is_empty();
        for snap in &self.snap_fits {
            if self.joint.is_some() || !self.translations_mm.contains_key(&snap.part_id)
                || !self.translations_mm.contains_key(&snap.counterpart_id)
                || !used.insert(&snap.part_id) || !used.insert(&snap.counterpart_id)
                || snap.feature_id!=format!("hook:{}:{}",snap.part_id,snap.counterpart_id)
                || !snap.trace_ok() {
                return false;
            }
            total+=snap.insertion_force_n;
            pass &= snap.in_comfort_band && snap.max_strain_pct<snap.elastic_limit_pct;
        }
        (self.mean_insertion_force_n-total/self.snap_fits.len() as f64).abs()<1e-8
            && self.snap_comfort_pass==pass
    }
    pub fn both_paths_pass(&self) -> bool {
        self.motion_pass()
            && self.unmodeled_members.is_empty()
            && self.manufactured.as_ref().is_some_and(|p| p.motion_pass())
    }

    pub fn frames_match(&self) -> bool {
        if let Some(p) = &self.manufactured {
            if p.manufactured.is_some()
                || !self.unmodeled_members.is_empty()
                || !p.unmodeled_members.is_empty()
                || p.frame_count != self.frame_count
                || self.motion_model != p.motion_model
                || p.assembly_name != self.assembly_name
                || p.source_path != self.source_path
                || p.load_kg != self.load_kg
                || p.joint != self.joint
                || p.joints != self.joints
                || p.translations_mm != self.translations_mm
                || !p.frames_match()
            {
                return false;
            }
        }
        if !self.snap_matches() || self.frame_count != self.frames.len() || self.frames.len() < 2 {
            return false;
        }
        let last = self.frame_count - 1;
        if self.intermediate_checks != self.intermediate_poses.len() {
            return false;
        }
        let mut prev = 0.;
        for f in &self.intermediate_poses {
            let (Some(j), Some(q)) = (&self.joint, f.joint_coordinate) else {
                return false;
            };
            let i = f.frame_index;
            if i >= last || f.progress_ratio <= prev || !f.min_clearance_mm.is_finite() {
                return false;
            }
            let t = f.progress_ratio * last as f64 - i as f64;
            let (a, b) = (j.coordinate(i, last), j.coordinate(i + 1, last));
            if !(0.0..1.).contains(&t) || t == 0. || !q.is_finite() || (q - (a + (b - a) * t)).abs() > 1e-7 {
                return false;
            }
            prev = f.progress_ratio;
        }
        self.frames.iter().enumerate().all(|(i, f)| {
            f.frame_index == i
                && (f.progress_ratio - i as f64 / last as f64).abs() <= 0.00051
                && f.min_clearance_mm.is_finite()
                && match (&self.joint, f.joint_coordinate) {
                    (Some(j), Some(q)) => (j.coordinate(i, last) - q).abs() < 1e-7,
                    (None, None) => true,
                    _ => false,
                }
        })
    }

    pub fn motion_pass(&self) -> bool {
        self.frames_match()
            && self.continuous_path_clear
            && !self.path_unresolved
            && self.every_frame_zero_penetration
            && self.first_contact_pair.is_none()
            && self.first_contact_ratio.is_none()
            && self
                .frames
                .iter()
                .chain(&self.intermediate_poses)
                .all(|f| f.penetration_count == 0 && f.unresolved_pairs == 0 && f.min_clearance_mm >= 0.)
            && self.min_clearance_mm
                == self
                    .frames
                    .iter()
                    .chain(&self.intermediate_poses)
                    .map(|f| f.min_clearance_mm)
                    .fold(f64::INFINITY, f64::min)
    }
}

impl AssemblyMonteCarloYieldReport {
    /// Check the trial counts, worst pair and both specification limits
    /// against the actual measured members. A histogram alone cannot
    /// establish performance of every interface.
    pub fn matches_fit(&self, fit: &AssemblyDeformedFitReport) -> bool {
        if self.assembly_name != fit.assembly_name
            || self.source_path != fit.source_path
            || self.sampling_model != "shared_part_xyz_surface_errors_v1"
            || self.worst_contributors.len() != fit.pairs.len()
            || fit.pair_count != fit.pairs.len()
            || self.target_yield_pct != 98.
            || self.pre_fix_yield_pct != self.post_fix_yield_pct
            || self.cpk_post != self.cpk_pre
        {
            return false;
        }
        let n = self.trials;
        if fit.pairs.is_empty() {
            return n == 0
                && !self.yield_gate_pass
                && self.passing_trials == 0
                && self.limiting_pair.is_none()
                && self.histogram_bins.is_empty()
                && self.pre_fix_yield_pct == 0.;
        }
        if !(100..=10_000).contains(&n)
            || self.passing_trials > n
            || self.histogram_bins.len() != 20
            || self.incomplete
                != (fit.pairs.iter().any(|p| p.unresolved || p.approximate)
                    || fit.fields.values().any(|f| !f.valid()))
            || self.yield_gate_pass != (!self.incomplete && 100 * self.passing_trials >= 98 * n)
        {
            return false;
        }
        let failed = n - self.passing_trials;
        let percent = |i| ((100. * i as f64 / n as f64) * 100.).round() / 100.;
        if self.pre_fix_yield_pct != percent(self.passing_trials) {
            return false;
        }
        let mut counts = (0, 0);
        let mut last = f64::NEG_INFINITY;
        for b in &self.histogram_bins {
            if !b.center_mm.is_finite()
                || b.center_mm <= last
                || b.pre_fix_count > n
                || b.pre_fix_count != b.post_fix_count
                || b.failed_trials > b.pre_fix_count
            {
                return false;
            }
            counts.0 += b.pre_fix_count;
            counts.1 += b.failed_trials;
            last = b.center_mm;
        }
        if counts != (n, failed) {
            return false;
        }
        let mut known = fit
            .pairs
            .iter()
            .map(|p| (p.pair_id.as_str(), p))
            .collect::<BTreeMap<_, _>>();
        let mut total = 0;
        let mut lowest = f64::INFINITY;
        for c in &self.worst_contributors {
            let Some(p) = known.remove(c.pair_id.as_str()) else {
                return false;
            };
            if c.failed_trials > failed
                || c.pre_fail_rate_pct != percent(c.failed_trials)
                || c.post_fail_rate_pct != c.pre_fail_rate_pct
                || c.expected_mm != p.deformed_clearance_mm
                || c.part_a != p.part_a
                || c.part_b != p.part_b
                || c.process_a != p.process_a
                || c.process_b != p.process_b
                || c.axis_weights != p.axis_weights
                || c.measured_sigma_mm <= 0.
                || c.sigma_mm <= 0.
            {
                return false;
            }
            let value = c.mean_mm.min(0.5 - c.mean_mm) / (3. * c.measured_sigma_mm);
            if !value.is_finite() || (value - c.cpk).abs() > 0.0050001 {
                return false;
            }
            lowest = lowest.min(c.cpk);
            total += c.failed_trials;
        }
        total >= failed
            && self.cpk_pre == lowest
            && self
                .worst_contributors
                .first()
                .is_some_and(|p| p.cpk == lowest && Some(&p.pair_id) == self.limiting_pair.as_ref())
    }
}

#[derive(Serialize)]
pub struct FitGate<'a> {
    id: &'static str,
    name: &'static str,
    passed: bool,
    not_applicable: bool,
    yield_pct: Option<f64>,
    trials: usize,
    passing_trials: usize,
    clashes: usize,
    motion_clear: bool,
    nominal_path_clear: bool,
    predicted_path_clear: Option<bool>,
    incomplete_surfaces: &'a [String],
    joints_checked: usize,
    untested_joints: &'a [String],
    blocked_joints: Vec<&'a str>,
    first_contact: Option<f64>,
    contact_pair: &'a Option<[String; 2]>,
    path: &'a str,
    snap_features: usize,
    snap_windows: &'a [SnapWindow],
    force_curves: usize,
    snap_problems: &'a [String],
    snap_comfort_pass: bool,
    tip_drift_pass: bool,
    estimated_tip_drift_mm: Option<f64>,
    drift_model: &'a str,
    drift_members: &'a [String],
    missing_member_studies: &'a [String],
    tip_drift_limit_mm: f64,
}

impl FitEvidence {
    pub fn measured_yield(&self) -> Option<f64> {
        (self.sampling.trials > 0).then_some(self.sampling.pre_fix_yield_pct)
    }

    /// Bind every displayed decision and diagnostic in G4 to the stored
    /// measurements. The desktop also recomputes verified() on readback.
    pub fn release_gate(&self) -> FitGate<'_> {
        let contact = &self.disassembly;
        FitGate {
            id: "G4",
            name: "fit_motion_and_yield",
            passed: self.passed,
            not_applicable: self.not_applicable,
            yield_pct: self.measured_yield(),
            trials: self.sampling.trials,
            passing_trials: self.sampling.passing_trials,
            clashes: self.fit.clash_count_pre,
            motion_clear: contact.both_paths_pass(),
            nominal_path_clear: contact.continuous_path_clear,
            predicted_path_clear: contact.manufactured.as_ref().map(|p| p.motion_pass()),
            incomplete_surfaces: &contact.unmodeled_members,
            joints_checked: self.joint_tests.len(),
            untested_joints: &self.untested,
            blocked_joints: self
                .joint_tests
                .iter()
                .filter(|q| !q.both_paths_pass())
                .filter_map(|r| r.joint.as_ref().map(|j| j.name.as_str()))
                .collect(),
            first_contact: contact.first_contact_ratio,
            contact_pair: &contact.first_contact_pair,
            path: &contact.motion_model,
            snap_features: contact.snap_fits.len() + contact.snap_windows.len(),
            snap_windows: &contact.snap_windows,
            force_curves: contact.snap_fits.len(),
            snap_problems: &contact.snap_issues,
            snap_comfort_pass: contact.snap_comfort_pass,
            tip_drift_pass: contact.tip_drift_pass,
            estimated_tip_drift_mm: contact.coupled_tip_drift_mm,
            drift_model: &contact.drift_model,
            drift_members: &contact.drift_members,
            missing_member_studies: &contact.missing_member_studies,
            tip_drift_limit_mm: contact.tip_drift_limit_mm,
        }
    }

    pub fn verified(&self) -> bool {
        let c = &self.disassembly;
        let fit = &self.fit;
        let samples = &self.sampling;
        let counts = self.members.len();
        if counts == 0
            || !c.snap_matches()
            || !samples.matches_fit(fit)
            || self.not_applicable != (counts == 1)
            || fit.pair_count != fit.pairs.len()
            || !c.joints.unresolved.is_empty()
            || !self.untested.is_empty()
            || c.joints.available.len() != self.joint_tests.len()
        {
            return false;
        }
        if counts == 1 {
            return fit.pair_count == 0 && samples.trials == 0 && self.joint_tests.is_empty();
        }
        if fit.fields.len() != counts
            || fit.fields.iter().any(|(id, f)| {
                !f.valid() || self.members.get(id).map(String::as_str) != Some(f.process.as_str())
            })
        {
            return false;
        }
        if fit.pairs.is_empty()
            || fit.auto_compensated
            || fit.clash_count_pre > 0
            || fit.loose_gap_count_pre > 0
            || samples.trials < 1000
            || !samples.yield_gate_pass
            || !(98.0..=100.).contains(&samples.pre_fix_yield_pct)
            || samples.pre_fix_yield_pct < samples.target_yield_pct
            || samples
                .histogram_bins
                .iter()
                .try_fold(0usize, |n, b| n.checked_add(b.pre_fix_count))
                != Some(samples.trials)
            || !c.both_paths_pass()
            || c.frame_count != 26
            || c.joint.is_some()
            || !c.tip_drift_pass
            || c.tip_drift_limit_mm != 0.5
            || !c.coupled_tip_drift_mm.is_some_and(|v| (0.0..=0.5).contains(&v))
            || !c.missing_member_studies.is_empty()
            || !c.snap_issues.is_empty()
            || !c.snap_fits.is_empty() && !c.snap_comfort_pass
            || c.translations_mm.keys().ne(self.members.keys())
        {
            return false;
        }
        let mut pairs = BTreeSet::new();
        for p in &fit.pairs {
            let ids = (&p.part_a, &p.part_b);
            if ids.0 == ids.1
                || !pairs.insert((ids.0.min(ids.1), ids.0.max(ids.1)))
                || p.unresolved
                || p.approximate
                || p.status != "ok"
                || !(0.0..=0.50).contains(&p.deformed_clearance_mm)
                || self.members.get(ids.0).map(String::as_str) != Some(p.process_a.as_str())
                || self.members.get(ids.1).map(String::as_str) != Some(p.process_b.as_str())
            {
                return false;
            }
        }
        c.joints.available.iter().zip(&self.joint_tests).all(|(j, r)| {
            r.joint.as_ref() == Some(j)
                && j.members.iter().all(|id| self.members.contains_key(id))
                && r.frame_count == 26
                && r.both_paths_pass()
        })
    }
}

impl FitProposal {
    /// Replace a plan only after comparing two full, matched samples.
    /// The half-millimetre window is two-sided. Increasing every gap
    /// blindly can turn a neighbouring interface into a loose fit.
    pub fn improves(
        &self,
        before: &AssemblyDeformedFitReport,
        baseline: &AssemblyMonteCarloYieldReport,
    ) -> bool {
        let after = &self.after;
        let trial = &self.sampling;
        if self.plans.is_empty()
            || before.pairs.is_empty()
            || after.proposal.is_some()
            || before.auto_compensated
            || after.auto_compensated
            || before.pairs.len() != after.pairs.len()
            || before.assembly_name != after.assembly_name
            || before.source_path != after.source_path
            || before.fields.keys().ne(after.fields.keys())
            || baseline.trials != trial.trials
            || baseline.seed != trial.seed
            || !baseline.matches_fit(before)
            || !trial.matches_fit(after)
            || trial.incomplete
            || trial.passing_trials < baseline.passing_trials
            || trial.cpk_pre < baseline.cpk_pre
            || (trial.passing_trials == baseline.passing_trials && trial.cpk_pre == baseline.cpk_pre)
        {
            return false;
        }
        let mut benefited = BTreeSet::new();
        for (p, q) in before.pairs.iter().zip(&after.pairs) {
            if p.pair_id != q.pair_id
                || p.part_a != q.part_a
                || p.part_b != q.part_b
                || p.process_a != q.process_a
                || p.process_b != q.process_b
                || p.unresolved
                || q.unresolved
                || q.approximate
                || q.nominal_clearance_mm < 0.
                || !(0.0..=0.5).contains(&q.deformed_clearance_mm)
            {
                return false;
            }
            let gain = (p.deformed_clearance_mm - 0.25).abs() - (q.deformed_clearance_mm - 0.25).abs();
            if gain < -0.0005 {
                return false;
            }
            if gain > 0.0005 {
                benefited.insert(&p.part_a);
                benefited.insert(&p.part_b);
            }
        }
        self.plans.iter().all(|(id, plan)| {
            benefited.contains(id)
                && plan.input_sha256 != plan.output_sha256
                && plan.input_sha256.len() == 64
                && plan.output_sha256.len() == 64
                && !plan.rules.is_empty()
                && before.fields.get(id).is_some_and(|field| {
                    field.valid()
                        && field.process.as_str() == plan.process
                        && after.fields[id].material == field.material
                        && after.fields[id].process == field.process
                })
        })
    }
}
