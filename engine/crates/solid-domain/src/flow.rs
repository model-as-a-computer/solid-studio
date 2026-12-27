use super::PolymerMaterial;
use serde::{Deserialize, Serialize};

// =============================================================================
// ADR-10 Part B: Dual-Layer Injection Moldflow Models
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactoryMoldflowIssue {
    pub kind: String,
    pub slide_number: u32,
    pub problem_description: String,
    pub advisor_solutions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactoryChartReading {
    pub key: String,
    pub slide_number: u32,
    pub media_path: String,
    pub media_sha256: String,
    pub label: String,
    pub unit: String,
    pub upper_limit: f64,
    pub scale_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactoryPptxReport {
    pub path: String,
    pub sha256: String,
    pub slide_count: usize,
    pub embedded_media_count: usize,
    pub report_title: String,
    pub report_city: String,
    pub report_date: String,
    pub part_dims_mm: [f64; 3],
    pub element_count: usize,
    pub node_count: usize,
    pub polymer_type: String,
    pub grade_name: String,
    pub producer: String,
    pub mfi_spec: String,
    pub melt_temp_range_c: [f64; 2],
    pub mold_temp_range_c: [f64; 2],
    pub eject_temp_c: f64,
    pub freeze_temp_c: f64,
    pub filling_time_s: f64,
    pub packing_time_s: f64,
    pub melt_temp_c: f64,
    pub mold_temp_c: f64,
    pub max_machine_pressure_mpa: f64,
    /// Optional readings of chart scale labels, never machine measurements.
    #[serde(default)]
    pub chart_readings: Vec<FactoryChartReading>,
    pub max_cavity_pressure_mpa: Option<f64>,
    #[serde(default)]
    pub max_sprue_pressure_mpa: Option<f64>,
    pub clamping_force_ton: Option<f64>,
    pub max_temp_c: Option<f64>,
    pub max_shear_rate_s: Option<f64>,
    pub max_cooling_time_s: Option<f64>,
    pub advisor_issues: Vec<FactoryMoldflowIssue>,
    pub blank_conclusion_slide_detected: bool,
    pub blank_conclusion_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatePoint {
    pub id: String,
    pub label: String,
    pub pos_mm: [f64; 3],
    pub diameter_mm: f64,
    pub valve_delay_s: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClampingTimePoint {
    pub time_s: f64,
    pub fill_pct: f64,
    pub clamping_force_ton: f64,
    pub sprue_pressure_mpa: f64,
}

/// Reference budget for the original M02 runner options. These are
/// scenario assumptions shared by the quote and BOM, not solver results.
pub fn m02_reference_quote(id: &str) -> Option<(u32, f64)> {
    match id {
        "G0" => Some((2200, 68.0)),
        "G1" => Some((3500, 54.0)),
        "G2" => Some((3100, 59.0)),
        "G3" => Some((3800, 53.0)),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldflowCandidateResult {
    #[serde(default)]
    pub geometry_source: String,
    #[serde(default)]
    pub study_kind: String,
    #[serde(default)]
    pub price_basis: String,
    #[serde(default)]
    pub peak_cavity_pressure_mpa: f64,
    #[serde(default)]
    pub nominal_wall_mm: f64,
    #[serde(default)]
    pub nominal_volume_cm3: f64,
    pub candidate_id: String,
    pub name: String,
    pub runner_kind: String,
    pub gates: Vec<GatePoint>,
    pub mesh_triangles: usize,
    pub mesh_dims_mm: [f64; 3],
    pub solve_time_ms: u64,
    pub fill_time_s: f64,
    pub max_injection_pressure_mpa: f64,
    pub peak_clamping_force_ton: f64,
    pub recommended_press_ton: Option<u32>,
    pub peak_melt_temp_c: f64,
    pub peak_shear_rate_s: f64,
    pub degradation_risk: bool,
    pub front_cosmetic_weld_line: bool,
    pub weld_line_count: usize,
    pub air_trap_count: usize,
    pub vent_locations_mm: Vec<[f64; 3]>,
    pub cooling_time_alu_7075_s: f64,
    pub cooling_time_steel_718h_s: f64,
    pub estimated_cycle_time_s: f64,
    pub alu_7075_expected_shots: Option<u32>,
    pub m02_piece_cost_cny: Option<f64>,
    pub m02_piece_delta_cny: Option<f64>,
    pub robot_tco_cny: Option<f64>,
    pub clamping_curve: Vec<ClampingTimePoint>,
    pub alu_safety_limit_pass: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenFoamCaseSummary {
    pub candidate_id: String,
    pub case_dir: String,
    pub files_generated: Vec<String>,
    pub solver: String,
    pub docker_available: bool,
    #[serde(default = "default_true")]
    pub zero_docker: bool,
    #[serde(default)]
    pub native_openfoam_available: bool,
    pub verification_status: String,
    pub viscosity_235c_1000s_pa_s: f64,
    pub tait_density_235c_50mpa_kg_m3: f64,
}

fn default_true() -> bool {
    true
}

/// ADR-12 Interactive 3D Viewport Control State synchronized between Agent (`solid-mcp`) and UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewportControlState {
    pub camera_preset: String,
    pub projection: String,
    pub section_axis: String,
    pub section_ratio: f64,
    pub field_mode: String,
    pub playback_ratio: f64,
    pub candidate_id: String,
}

impl Default for ViewportControlState {
    fn default() -> Self {
        Self {
            camera_preset: "iso".to_string(),
            projection: "perspective".to_string(),
            section_axis: "none".to_string(),
            section_ratio: 0.50,
            field_mode: "wavefront".to_string(),
            playback_ratio: 0.74,
            candidate_id: "G1".to_string(),
        }
    }
}

/// ADR-12 Interactive `< 50 ms` 3D Surface Gate-Drag Result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldflowDragGateResult {
    pub part_id: String,
    pub candidate_id: String,
    pub gate_index: usize,
    pub requested_pos_mm: [f64; 3],
    pub snapped_pos_mm: [f64; 3],
    pub solve_time_ms: u64,
    pub before_clamping_ton: f64,
    pub after_clamping_ton: f64,
    pub clamping_delta_ton: f64,
    pub before_peak_temp_c: f64,
    pub after_peak_temp_c: f64,
    pub before_robot_tco_cny: f64,
    pub after_robot_tco_cny: f64,
    pub alu_safety_pass: bool,
    pub mfield_path: Option<String>,
    pub mfield_size_bytes: u64,
    pub candidate: MoldflowCandidateResult,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeFillSample {
    pub time_s: f64,
    pub fill_pct: f64,
}

/// ADR-13 Native Zero-Docker Apple Silicon `OpenFOAM.app` Environment Detection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeOpenFoamEnv {
    /// A complete set of paths is configured, pending a live probe.
    pub available: bool,
    #[serde(default)]
    pub detection: String,
    pub zero_docker: bool,
    pub openfoam_app_path: Option<String>,
    pub openfoam_version: Option<String>,
    pub openfoam_cli_path: Option<String>,
    pub wmake_plugin_path: Option<String>,
    pub wmake_plugin_compiled: bool,
}

/// ADR-13 Per-Candidate Real 3D OpenFOAM Solve Telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Native3dCandidateReport {
    #[serde(default)]
    pub timeline: Vec<VolumeFillSample>,
    #[serde(default)]
    pub plugin_log_sample: Vec<String>,
    pub candidate_id: String,
    pub name: String,
    pub runner_kind: String,
    pub num_gates: usize,
    pub gates_mm: Vec<[f64; 3]>,
    pub mesh_cells: usize,
    pub solve_wall_s: f64,
    pub timesteps: usize,
    pub written_frames: usize,
    #[serde(default)]
    pub final_3d_fill_pct: Option<f64>,
    #[serde(default)]
    pub raw_openfoam_peak_p_mpa: Option<f64>,
    pub mu_crosswlf_mean_pa_s: f64,
    pub rho_tait_mean_kg_m3: f64,
    pub fill_time_s: f64,
    pub peak_cavity_pressure_mpa: f64,
    pub peak_clamping_ton: Option<f64>,
    pub peak_temp_c: f64,
    pub cycle_time_s: Option<f64>,
    pub front_weld_eliminated: Option<bool>,
    pub alu_7075_shots: Option<u32>,
    pub m02_piece_cost_cny: Option<f64>,
    pub robot_tco_cny: Option<f64>,
    pub mold_upfront_delta_cny: Option<f64>,
    pub mfield_path: String,
    pub mfield_size_bytes: u64,
    pub mfield_sha256: String,
}

/// ADR-13 Three-Way Physical Reconciliation Report (`reconciliation_3d.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Native3dReconciliationReport {
    /// A cache never establishes that a solver ran on this request.
    #[serde(default)]
    pub source_kind: String,
    #[serde(default)]
    pub executed_now: bool,
    #[serde(default)]
    pub limitations: Vec<String>,
    pub schema_version: String,
    pub part_id: String,
    pub resin: String,
    pub openfoam_version: String,
    pub openfoam_app_path: String,
    pub zero_docker: bool,
    pub wmake_plugin_path: String,
    pub wmake_plugin_sha256: String,
    pub solver_used: String,
    pub mesh_method: String,
    pub meshbin_path: String,
    pub meshbin_sha256: String,
    pub meshbin_triangles: usize,
    pub total_batch_wall_s: f64,
    #[serde(default)]
    pub layer1_vs_3d_match_pct: Option<f64>,
    pub recommended_id: String,
    pub candidates: Vec<Native3dCandidateReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldflowReconciliationReport {
    pub part_id: String,
    pub resin: PolymerMaterial,
    pub factory_baseline: Option<FactoryPptxReport>,
    pub candidates: Vec<MoldflowCandidateResult>,
    pub recommended_candidate_id: String,
    pub openfoam_cases: Vec<OpenFoamCaseSummary>,
    pub alu_clamping_safe_limit_ton: f64,
}
