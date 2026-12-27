use super::{DesignBrief, ManufacturingProcess, SpatialZone, Stage, ViewportMode, ZoomScopeState};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepAssetReport {
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub schema: String,
    pub originator: String,
    pub manifold_solid_brep: usize,
    pub advanced_face: usize,
    pub b_spline_surface_with_knots: usize,
    pub cylindrical_surface: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UrdfReport {
    pub path: String,
    pub sha256: String,
    pub robot_name: String,
    pub link_count: usize,
    pub joint_count: usize,
    pub left_shoulder_xyz_m: [f64; 3],
    pub right_shoulder_xyz_m: [f64; 3],
    pub dual_arm_spacing_mm: f64,
    pub arm_chain_segments_mm: Vec<(String, f64)>,
    pub arm_reach_mm: f64,
    pub finger_tip_offset_mm: f64,
    pub head_pan_lower_deg: f64,
    pub head_pan_upper_deg: f64,
    pub head_pan_span_deg: f64,
    pub baseline_arm_effort_nm: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogPart {
    pub seq: u32,
    pub part_code: String,
    pub name: String,
    pub dimensions_mm: String,
    pub qty_per_unit: u32,
    pub net_weight_g: f64,
    pub mold_code: Option<String>,
    pub tonnage: Option<String>,
    pub material: String,
    pub is_internal_bracket: bool,
    pub m3x8_inserts: u32,
    pub m2x6_inserts: u32,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XlsAssetChecksum {
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub ole2_magic_valid: bool,
    pub verified_tokens: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct So102AssetReport {
    pub root_dir: String,
    pub follower_step_count: usize,
    pub follower_stl_count: usize,
    pub has_clamp_d60: bool,
    pub has_clamp_d61: bool,
    pub has_clamp_d62: bool,
    pub has_urdf: bool,
    pub has_mass_properties: bool,
    pub verified_key_files: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestReport {
    pub urdf: UrdfReport,
    pub step_files: Vec<StepAssetReport>,
    pub so102: So102AssetReport,
    pub xls_files: Vec<XlsAssetChecksum>,
    pub base_catalog: Vec<CatalogPart>,
    pub internal_bracket_count: usize,
    pub baseline_steel_mold_count: usize,
    pub total_m3x8_inserts: u32,
    pub total_m2x6_inserts: u32,
    pub total_heat_set_inserts: u32,
    pub weak_zones: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsResult {
    pub plan_id: String,
    pub payload_g: f64,
    pub arm_reach_mm: f64,
    pub tip_deflection_mm: f64,
    pub deflection_delta_pct_vs_baseline: f64,
    pub deflection_pass: bool,
    pub max_von_mises_mpa: f64,
    pub material_yield_mpa: f64,
    pub safety_factor: f64,
    pub j2_required_torque_nm: f64,
    pub sts3250_torque_nm: f64,
    pub torque_margin_ratio: f64,
    pub gimbal_clearance_deg: f64,
    pub gimbal_clearance_mm: f64,
    pub gimbal_clear: bool,
    pub segment_deflections_mm: Vec<(String, f64)>,
    pub fracture_risk: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidatePlan {
    pub id: String,
    pub code: String,
    pub name: String,
    pub summary: String,
    pub batch_volume: u32,
    pub unit_tco_cny: f64,
    pub upfront_mold_cny: f64,
    pub mold_count: u32,
    pub physics: PhysicsResult,
    pub recommended: bool,
    pub pareto_optimal: bool,
    pub badge: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    Pending,
    GhostPreview,
    Accepted,
    Declined,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricDelta {
    pub label: String,
    pub before: String,
    pub after: String,
    pub improved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposalSnapshot {
    pub proposal_id: String,
    pub version: u32,
    pub title: String,
    pub status: ProposalStatus,
    pub ghost_enabled: bool,
    pub temp_tab_active: bool,
    pub camera_follow_anchor: String,
    pub deltas: Vec<MetricDelta>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DfmSeverity {
    Error,
    Warning,
    Pass,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DfmOption {
    pub id: String,
    pub label: String,
    pub summary: String,
    pub recommended_for_batch: String,
    pub upfront_delta_cny: f64,
    pub mold_life_shots: u32,
    pub exterior_unchanged: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DfmFinding {
    pub id: String,
    pub part_code: String,
    pub title: String,
    pub process: ManufacturingProcess,
    pub severity: DfmSeverity,
    pub action_required: bool,
    pub resolved: bool,
    pub selected_option: Option<String>,
    pub plain_explanation: String,
    pub business_impact: String,
    pub world_pos_mm: [f64; 3],
    pub options: Vec<DfmOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DfmInspectionReport {
    pub plan_id: String,
    pub batch_volume: u32,
    pub action_required: Vec<DfmFinding>,
    pub passed: Vec<DfmFinding>,
    pub all_resolved: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomLineItem {
    pub id: String,
    pub group_id: String,
    pub name: String,
    pub part_summary: String,
    pub qty_per_unit: u32,
    pub process: ManufacturingProcess,
    pub allowed_processes: Vec<ManufacturingProcess>,
    pub mold_count: u32,
    pub upfront_mold_cny: f64,
    pub mold_amort_per_unit_cny: f64,
    pub piece_cost_per_unit_cny: f64,
    pub unit_total_cny: f64,
    pub mold_life_shots: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomGroup {
    pub id: String,
    pub title: String,
    pub subtotal_unit_cny: f64,
    pub items: Vec<BomLineItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostRampPoint {
    pub batch_volume: u32,
    pub hybrid_alu_unit_cny: f64,
    pub hybrid_auto_switch_unit_cny: f64,
    pub steel_17_baseline_unit_cny: f64,
    pub alu_retooling_penalty_applied: bool,
    pub recommended_tooling: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomLedger {
    pub batch_volume: u32,
    pub groups: Vec<BomGroup>,
    pub unit_tco_cny: f64,
    pub baseline_steel_unit_tco_cny: f64,
    pub unit_savings_pct: f64,
    pub mold_count: u32,
    pub upfront_mold_cny: f64,
    pub baseline_steel_mold_count: u32,
    pub baseline_steel_upfront_cny: f64,
    pub upfront_savings_cny: f64,
    pub upfront_savings_pct: f64,
    pub m3x8_inserts: u32,
    pub m2x6_inserts: u32,
    pub total_inserts: u32,
    pub inflection_volume: u32,
    pub ramp_curve: Vec<CostRampPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateCheck {
    pub id: String,
    pub code: String,
    pub title: String,
    pub passed: bool,
    pub detail: String,
    pub remediation_stage: Stage,
}

/// Release requires one successful verdict for each distinct control.
pub fn passed_all_gates(gates: &[GateCheck]) -> bool {
    const EXPECTED: [&str; 8] = ["G1", "G2", "G3", "G4", "G5", "G6", "G7", "G8"];
    // Old example manifests reported these two checks from BOM quantity
    // and beam safety factor. Never promote their historical flags.
    gates.len() == EXPECTED.len()
        && !gates.iter().any(|g| {
            matches!(
                g.code.as_str(),
                "FDM_WATERTIGHT_PLATE" | "CNC_3AXIS_REACHABLE"
            )
        })
        && EXPECTED
            .iter()
            .all(|id| gates.iter().any(|g| g.id == *id && g.passed))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeliveryFileRecord {
    pub bucket: String,
    pub relative_path: String,
    pub format: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub summary: String,
}

fn reference_archive() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeliveryManifest {
    /// Older manifests of this type also come from the fixed example.
    #[serde(default = "reference_archive")]
    pub reference_only: bool,
    pub project_name: String,
    pub generated_at_utc: String,
    pub output_dir: String,
    pub zip_path: String,
    pub zip_sha256: String,
    pub batch_volume: u32,
    pub unit_tco_cny: f64,
    pub all_gates_passed: bool,
    pub gates: Vec<GateCheck>,
    pub files: Vec<DeliveryFileRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioState {
    pub active_stage: Stage,
    pub viewport_mode: ViewportMode,
    pub batch_volume: u32,
    pub selected_plan_id: String,
    pub brief: DesignBrief,
    pub zones: Vec<SpatialZone>,
    pub zoom: ZoomScopeState,
    pub baseline_physics: PhysicsResult,
    pub candidates: Vec<CandidatePlan>,
    pub active_proposal: ProposalSnapshot,
    pub dfm: DfmInspectionReport,
    pub bom: BomLedger,
    pub gates: Vec<GateCheck>,
    pub last_delivery: Option<DeliveryManifest>,
}

impl StudioState {
    /// Only a recorded choice in the current batch and plan is an approval.
    /// Empty, duplicate, superseded and contradictory reports are inconclusive.
    pub fn approved_option(&self, id: &str) -> Option<&str> {
        if self.dfm.batch_volume != self.batch_volume
            || self.dfm.plan_id != self.selected_plan_id
            || self.dfm.action_required.iter().any(|f| f.id == id)
        {
            return None;
        }
        let mut rows = self.dfm.passed.iter().filter(|f| f.id == id);
        let row = rows.next()?;
        let option = row.selected_option.as_deref()?;
        (row.resolved
            && !row.action_required
            && !option.trim().is_empty()
            && rows.next().is_none()
            && row.options.iter().any(|o| o.id == option))
        .then_some(option)
    }

    pub fn has_current_delivery(&self) -> bool {
        passed_all_gates(&self.gates)
            && self.last_delivery.as_ref().is_some_and(|d| {
                !d.reference_only
                    && d.all_gates_passed
                    && d.batch_volume == self.batch_volume
                    && passed_all_gates(&d.gates)
                    && !d.files.is_empty()
            })
    }
}
