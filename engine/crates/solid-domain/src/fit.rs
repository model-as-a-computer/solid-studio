use super::{fit_field, ProcessKind};
use serde::{Deserialize, Serialize};

/// A rectangular hook carried by a panel and the measured opening on
/// the other part. Travel follows the tab from the root to its flat tip.
/// These dimensions do not constitute a force or elasticity result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapWindow {
    pub part_id: String,
    pub receiver_id: String,
    pub root_mm: [f64; 3],
    pub stroke: [i8; 3],
    pub flex: [i8; 3],
    pub length_mm: f64,
    pub width_mm: f64,
    pub thickness_mm: f64,
    pub lip_height_mm: f64,
    pub lip_length_mm: f64,
    pub wall_mm: f64,
    pub gap_mm: f64,
    pub required_flex_mm: f64,
    pub side_gaps_mm: [f64; 2],
    pub end_gaps_mm: [f64; 2],
}

/// Tool 61 (`ADR-22`): Pure-geometry detected locked assembly datum feature (zero URDF prerequisite).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockedDatumFeature {
    pub datum_id: String,
    pub part_id: String,
    pub feature_kind: String,
    pub axis_dir: [f64; 3],
    pub center_mm: [f64; 3],
    pub nominal_diameter_mm: Option<f64>,
    pub iso_fit_class: String,
    pub upper_tol_mm: f64,
    pub lower_tol_mm: f64,
    pub draft_forbidden: bool,
    pub shell_erosion_forbidden: bool,
    pub heat_set_insert_spec: Option<String>,
    pub pre_bore_diameter_mm: Option<f64>,
    pub source_detector: String,
    pub rationale_zh: String,
}

/// Tool 61 (`ADR-22`): Bilateral cross-process clearance & heat-set conversion rule between mating parts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrossProcessOffsetRule {
    pub pair_id: String,
    pub part_a: String,
    pub process_a: ProcessKind,
    pub part_b: String,
    pub process_b: ProcessKind,
    pub mating_kind: String,
    pub nominal_gap_mm: f64,
    pub unilateral_offset_mm: f64,
    pub target_part_to_relieve: String,
    pub heat_set_conversion: Option<String>,
    pub rationale_zh: String,
}

/// Tool 61 (`ADR-22`): 3D click-to-comment spatial pin bound to exact geometry coordinates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpatialPinRecord {
    pub pin_id: String,
    pub part_id: String,
    pub xyz: [f64; 3],
    pub comment: String,
    pub tolerance_override: Option<String>,
    pub applied_datum_id: Option<String>,
}

/// Tool 61 (`ADR-22`): `datum_lock_and_offset` full datum lock, tolerance offset, and spatial pin report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatumLockAndOffsetReport {
    pub assembly_name: String,
    pub source_path: String,
    pub urdf_hints_used: bool,
    pub datum_count: usize,
    pub offset_rule_count: usize,
    #[serde(default)]
    pub proposed_corrections:
        std::collections::BTreeMap<String, Vec<solid_geometry::allowance::Rule>>,
    pub heat_set_insert_count: usize,
    pub snap_fit_count: usize,
    #[serde(default)]
    pub snap_windows: Vec<SnapWindow>,
    pub locked_datums: Vec<LockedDatumFeature>,
    pub cross_process_offsets: Vec<CrossProcessOffsetRule>,
    pub spatial_pins: Vec<SpatialPinRecord>,
    pub feature_history_path: Option<String>,
    pub deleted_part_residue_count: usize,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}

/// A candidate is independent of the currently measured assembly. Each
/// plan records the input/output mesh identity and its reversible edits.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FitProposal {
    pub plans: std::collections::BTreeMap<String, solid_geometry::allowance::Plan>,
    pub after: Box<AssemblyDeformedFitReport>,
    pub sampling: AssemblyMonteCarloYieldReport,
}

/// Tool 62 (ADR-23 L1): Single mating pair as-manufactured deformed static interference & gap audit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeformedPairAudit {
    pub nominal_hotspot_mm: [f64; 3],
    /// Absolute direction cosines of the closest-point separation.
    pub axis_weights: [f64; 3],
    #[serde(default)]
    pub approximate: bool,
    #[serde(default)]
    pub unresolved: bool,
    pub pair_id: String,
    pub part_a: String,
    pub process_a: ProcessKind,
    pub part_b: String,
    pub process_b: ProcessKind,
    pub nominal_clearance_mm: f64,
    pub deformed_clearance_mm: f64,
    pub status: String,
    pub hotspot_mm: [f64; 3],
    pub deformation_a_mm: f64,
    pub deformation_b_mm: f64,
    pub compensated_clearance_mm: f64,
    pub rationale_zh: String,
}

/// Tool 62 (`ADR-23` L1): Minimal single-side non-datum relief offset to eliminate clash.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeformedCompensationAction {
    pub target_part: String,
    pub non_datum_relief_mm: f64,
    pub pair_id: String,
    pub rationale_zh: String,
}

/// Tool 62 (`ADR-23` L1): `assembly_verify_deformed_fit` full deformed interference & compensation report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyDeformedFitReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<FitProposal>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub proposal_note: String,
    pub fields: std::collections::BTreeMap<String, fit_field::ManufacturingField>,
    pub assembly_name: String,
    pub source_path: String,
    pub pair_count: usize,
    pub clash_count_pre: usize,
    pub loose_gap_count_pre: usize,
    pub clash_count_post: usize,
    pub loose_gap_count_post: usize,
    pub worst_interference_mm: f64,
    pub worst_loose_gap_mm: f64,
    pub auto_compensated: bool,
    pub pairs: Vec<DeformedPairAudit>,
    pub compensations: Vec<DeformedCompensationAction>,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}

/// Tool 63 (`ADR-23` L2): Histogram bin for pre-fix vs post-fix clearance distribution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct YieldHistogramBin {
    pub failed_trials: usize,
    pub center_mm: f64,
    pub pre_fix_count: usize,
    pub post_fix_count: usize,
}

/// Tool 63 (`ADR-23` L2): Dominant mating pair contributor to batch tolerance stackup variance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToleranceContributor {
    pub mean_mm: f64,
    pub expected_mm: f64,
    pub measured_sigma_mm: f64,
    pub cpk: f64,
    pub failed_trials: usize,
    pub axis_weights: [f64; 3],
    pub pair_id: String,
    pub part_a: String,
    pub process_a: ProcessKind,
    pub part_b: String,
    pub process_b: ProcessKind,
    pub sigma_mm: f64,
    pub variance_share_pct: f64,
    pub pre_fail_rate_pct: f64,
    pub post_fail_rate_pct: f64,
}

/// Tool 63 (`ADR-23` L2): `assembly_monte_carlo_yield` 1,000-trial 3D tolerance stackup batch yield report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyMonteCarloYieldReport {
    pub sampling_model: String,
    pub passing_trials: usize,
    pub limiting_pair: Option<String>,
    pub incomplete: bool,
    pub assembly_name: String,
    pub source_path: String,
    pub trials: usize,
    pub seed: u64,
    pub pre_fix_yield_pct: f64,
    pub post_fix_yield_pct: f64,
    pub cpk_pre: f64,
    pub cpk_post: f64,
    pub target_yield_pct: f64,
    pub yield_gate_pass: bool,
    pub histogram_bins: Vec<YieldHistogramBin>,
    pub worst_contributors: Vec<ToleranceContributor>,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}

/// Reaction of the driven part in the direction opposing travel. Negative
/// force indicates the spring assists motion on the far side of the crest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapPose {
    pub withdrawing: bool,
    pub stroke_mm: f64,
    pub flex_mm: f64,
    pub force_n: f64,
    pub contact: bool,
}

/// Tool 64 (`ADR-23` L3): Compliant cantilever snap-fit insertion & retention force audit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapFitForceResult {
    pub counterpart_id: String,
    pub model: String,
    pub material: String,
    pub root_mm: [f64; 3],
    pub stroke_axis: [f64; 3],
    pub flex_axis: [f64; 3],
    pub length_mm: f64,
    pub hook_start_mm: f64,
    pub width_mm: f64,
    pub thickness_mm: f64,
    pub lift_mm: f64,
    pub lead_slope: f64,
    pub return_slope: f64,
    pub elastic_limit_pct: f64,
    pub stiffness_n_mm: f64,
    pub max_flex_error_mm: f64,
    pub trace: Vec<SnapPose>,
    pub feature_id: String,
    pub part_id: String,
    pub insertion_force_n: f64,
    pub retention_force_n: f64,
    pub comfort_band_min_n: f64,
    pub comfort_band_max_n: f64,
    pub in_comfort_band: bool,
    pub max_strain_pct: f64,
}

/// Axis, pivot and visual IDs are in the same world frame as the meshes.
/// Coordinates are millimetres for a prismatic joint and radians otherwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionJoint {
    pub name: String,
    pub kind: String,
    pub parent: String,
    pub child: String,
    pub pivot_mm: [f64; 3],
    pub axis: [f64; 3],
    pub lower: f64,
    pub upper: f64,
    pub members: Vec<String>,
}

impl MotionJoint {
    /// Absolute pose relative to the imported zero configuration. A
    /// revolute joint rotates about a line in world coordinates.
    pub fn transform(&self, point: [f64; 3], coordinate: f64) -> [f64; 3] {
        let a = self.axis;
        if self.kind == "prismatic" {
            return std::array::from_fn(|k| point[k] + a[k] * coordinate);
        }
        let p: [f64; 3] = std::array::from_fn(|k| point[k] - self.pivot_mm[k]);
        let dp = a[0] * p[0] + a[1] * p[1] + a[2] * p[2];
        let (s, c) = coordinate.sin_cos();
        std::array::from_fn(|k| {
            let u = (k + 1) % 3;
            let v = (k + 2) % 3;
            self.pivot_mm[k] + p[k] * c + (a[u] * p[v] - a[v] * p[u]) * s + a[k] * dp * (1. - c)
        })
    }
    pub fn coordinate(&self, index: usize, last: usize) -> f64 {
        if index == 0 || last < 2 {
            return 0.;
        }
        if self.lower == 0. {
            return self.upper * index as f64 / last as f64;
        }
        if self.upper == 0. {
            return self.lower * index as f64 / last as f64;
        }
        // Pose zero, the lower stop and the upper stop are all explicit
        // frames. No interval crosses a change of direction.
        let steps = ((last as f64 * (-self.lower) / (self.upper - 2. * self.lower)).round()
            as usize)
            .clamp(1, last - 1);
        if index <= steps {
            self.lower * index as f64 / steps as f64
        } else {
            self.lower + (self.upper - self.lower) * (index - steps) as f64 / (last - steps) as f64
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionCatalog {
    pub available: Vec<MotionJoint>,
    pub unresolved: Vec<String>,
}

/// Tool 64 (`ADR-23` L3): Single frame in assembled / exploded / N=24 insertion-sweep collision audit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContactFrameAudit {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotspot_mm: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair: Option<[String; 2]>,
    #[serde(default)]
    pub approximate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joint_coordinate: Option<f64>,
    #[serde(default)]
    pub unresolved_pairs: usize,
    pub frame_index: usize,
    pub phase: String,
    pub progress_ratio: f64,
    pub min_clearance_mm: f64,
    pub penetration_count: usize,
    pub worst_pair: String,
}

/// Tool 64 (`ADR-23` L3): `assembly_simulate_contact_fit` contact, snap force, every-frame path & tip drift report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyContactFitReport {
    /// The outer record always retains the original CAD controls. A
    /// second record tests the identical path on predicted surfaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufactured: Option<Box<AssemblyContactFitReport>>,
    #[serde(default)]
    pub unmodeled_members: Vec<String>,
    #[serde(default)]
    pub joints: MotionCatalog,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joint: Option<MotionJoint>,
    #[serde(default)]
    pub intermediate_checks: usize,
    /// Adaptive samples belong to the interval following frame_index.
    /// Their ratio and joint coordinate are exact, never rounded to frames.
    #[serde(default)]
    pub intermediate_poses: Vec<ContactFrameAudit>,
    #[serde(default)]
    pub path_unresolved: bool,
    /// True only when the sampled poses and the continuous paths are clear.
    #[serde(default)]
    pub continuous_path_clear: bool,
    #[serde(default)]
    pub first_contact_ratio: Option<f64>,
    #[serde(default)]
    pub first_contact_pair: Option<[String; 2]>,
    #[serde(default)]
    pub motion_model: String,
    /// Translation from the assembled pose to the end of the audited linear path.
    #[serde(default)]
    pub translations_mm: std::collections::BTreeMap<String, [f64; 3]>,
    pub assembly_name: String,
    pub source_path: String,
    pub frame_count: usize,
    pub min_clearance_mm: f64,
    pub every_frame_zero_penetration: bool,
    #[serde(default)]
    pub snap_issues: Vec<String>,
    #[serde(default)]
    pub snap_windows: Vec<SnapWindow>,
    pub snap_fits: Vec<SnapFitForceResult>,
    pub mean_insertion_force_n: f64,
    pub snap_comfort_pass: bool,
    pub load_kg: f64,
    pub coupled_tip_drift_mm: Option<f64>,
    #[serde(default)]
    pub drift_model: String,
    #[serde(default)]
    pub drift_members: Vec<String>,
    #[serde(default)]
    pub missing_member_studies: Vec<String>,
    #[serde(default)]
    pub member_displacements_mm: std::collections::BTreeMap<String, f64>,
    pub tip_drift_limit_mm: f64,
    pub tip_drift_pass: bool,
    pub frames: Vec<ContactFrameAudit>,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}
