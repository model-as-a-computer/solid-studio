use super::ProcessKind;
use serde::{Deserialize, Serialize};

/// Tool 56: Single unit assignment inside an autonomous candidate plan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptimizerUnitAssignment {
    pub unit_id: String,
    pub display_name: String,
    pub process: ProcessKind,
    pub material_id: String,
    pub part_count: usize,
    pub unit_cost_cny: f64,
    pub tooling_cny: f64,
    pub locked: bool,
}

/// Tool 56: Single quantitative candidate plan returned by `octos_optimize_design`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OctosCandidatePlan {
    #[serde(default)]
    pub part_assignments: std::collections::BTreeMap<String, ProcessKind>,
    /// Per-part FoS, von Mises stress, effective yield and displacement.
    #[serde(default)]
    pub stress: std::collections::BTreeMap<String, [f64; 4]>,
    pub plan_id: String,
    pub title_zh: String,
    pub recommended: bool,
    pub unit_tco_cny: f64,
    pub mold_capex_cny: f64,
    pub min_fos: f64,
    pub meets_cost_target: bool,
    pub meets_fos_target: bool,
    pub dfm_unit_savings_cny: f64,
    pub unit_assignments: Vec<OptimizerUnitAssignment>,
    pub dfm_actions: Vec<String>,
    pub explanation_zh: String,
}

/// Tool 56: `octos_optimize_design` full multi-step autonomous generative optimization report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OctosOptimizationReport {
    pub assembly_name: String,
    pub batch_qty: u32,
    pub target_unit_cost_cny: f64,
    pub min_load_kg: f64,
    pub min_fos_req: f64,
    pub locked_part_ids: Vec<String>,
    pub solve_time_ms: u64,
    pub fea_audited_parts: usize,
    pub fea_upgraded_parts: Vec<String>,
    pub recommended_plan_id: String,
    pub summary_zh: String,
    pub plans: Vec<OctosCandidatePlan>,
}

// =============================================================================
// v3.0 (`v3.0.0`): ADR-20 .. ADR-24 Universal Multi-Domain Tools (Tools 59..65)
// =============================================================================

/// Tool 59 (`ADR-20`): Auto-eliminated candidate process with plain-Chinese engineering reason.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoEliminatedOption {
    pub process: ProcessKind,
    pub material_id: String,
    pub reason_zh: String,
}

/// Tool 59 (`ADR-20`): Per-part 6-dimension MDO process + material allocation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoPartAllocation {
    pub part_id: String,
    pub display_name: String,
    pub locked: bool,
    pub chosen_process: ProcessKind,
    pub chosen_material_id: String,
    pub chosen_material_zh: String,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub mass_g: f64,
    pub volume_cm3: f64,
    pub est_wall_mm: f64,
    pub min_feature_mm: f64,
    pub score_strength: f64,
    pub score_detail: f64,
    pub score_tolerance: f64,
    pub score_tco: f64,
    pub score_lead_time: f64,
    pub score_defect_risk: f64,
    pub composite_score: f64,
    pub rationale_zh: String,
    pub eliminated: Vec<MdoEliminatedOption>,
}

/// Tool 59 (`ADR-20`): Closed-sum 6-color process bucket summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoProcessBucketSummary {
    pub process: ProcessKind,
    pub label_zh: String,
    pub color_hex: String,
    pub rgba: [f32; 4],
    pub part_count: usize,
    pub unit_cost_cny: f64,
    pub cost_share_pct: f64,
    pub tooling_cost_cny: f64,
}

/// Tool 59 (`ADR-20`): Volume ramp scale TCO sample point (`initial_batch -> scale_batch`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoScaleTcoPoint {
    pub batch_qty: u32,
    pub unit_cost_cny: f64,
    pub total_capex_cny: f64,
}

/// Each triple is a polyline on a real feature edge. Displacements are in
/// assembly coordinates and at physical scale. Scaling belongs to the viewer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberTrace {
    pub part_id: String,
    pub process: ProcessKind,
    pub input_edges_mm: Vec<solid_geometry::Triangle>,
    pub alternatives: Vec<TraceAlternative>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceAlternative {
    pub process: ProcessKind,
    pub max_disp_mm: f64,
    pub displacements_mm: Vec<solid_geometry::Triangle>,
}

/// Per-member evidence shared by the cost/score and cost/displacement frontiers.
/// Purchased hardware has no simulated load response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoMemberOption {
    pub part_id: String,
    pub process: ProcessKind,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub dimensions: [f64; 6],
    pub composite_score: f64,
    /// FoS, peak von Mises stress (MPa), yield strength (MPa), peak displacement (mm).
    pub stress: Option<[f64; 4]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoTradeoff {
    pub unit_cost_cny: f64,
    pub composite_score: f64,
    pub max_member_disp_mm: Option<f64>,
    /// Ordered as report.parts. Each member has an entry in feasible_options.
    pub processes: Vec<ProcessKind>,
}

/// Tool 59 (`ADR-20`): `mdo_recommend_process_mix` full 6-dimension MDO allocation report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdoRecommendProcessMixReport {
    /// Non-dominated [unit cost CNY, mean quality score] pairs, cheapest first.
    #[serde(default)]
    pub frontier: Vec<[f64; 2]>,
    /// Budget-feasible cost versus six-dimension utility and peak member
    /// displacement. Neither projection is a coupled assembly deflection.
    #[serde(default)]
    pub quality_frontier: Vec<MdoTradeoff>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critical_member_trace: Option<MemberTrace>,
    #[serde(default)]
    pub stiffness_frontier: Vec<MdoTradeoff>,
    #[serde(default)]
    pub feasible_options: Vec<MdoMemberOption>,
    #[serde(default)]
    pub sampled: bool,
    #[serde(default)]
    pub feasible: bool,
    #[serde(default)]
    pub infeasible_reason: Option<String>,
    pub assembly_name: String,
    pub source_path: String,
    pub initial_batch: u32,
    pub scale_batch: u32,
    pub scenario_template: String,
    pub load_kg: f64,
    pub min_fos: f64,
    pub surface_grade: String,
    pub budget_cap_cny: Option<f64>,
    pub total_parts: usize,
    pub locked_part_count: usize,
    pub unit_cost_cny: f64,
    pub tooling_capex_cny: f64,
    pub budget_pass: bool,
    pub overall_composite_score: f64,
    pub dim_averages_6: [f64; 6],
    pub dim_labels: Vec<String>,
    pub buckets: Vec<MdoProcessBucketSummary>,
    pub scale_tco_curve: Vec<MdoScaleTcoPoint>,
    pub parts: Vec<MdoPartAllocation>,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}
