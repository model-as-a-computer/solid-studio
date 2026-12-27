use super::{layer_strength, CalculixComparison, ProcessKind};
use serde::{Deserialize, Serialize};

/// The actual static load vector used in the HEX solve. For a couple the
/// resultant is zero and moment_nmm reports its axial moment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadDistribution {
    pub scenario: String,
    pub model: String,
    pub resultant_n: [f64; 3],
    pub peak_node_n: f64,
    pub grid_area_mm2: Option<f64>,
    pub traction_mpa: Option<f64>,
}

/// Tool 52: Single 3D structural FEA stress & displacement sample point for viewport heatmap.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaStressSample {
    pub pos_mm: [f32; 3],
    pub disp_mm: [f32; 3],
    pub von_mises_mpa: f32,
    pub stress_norm: f32,
}

/// Tool 52: `fea_analyze_load` full 3D Hex8 linear elastic structural FEA report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaLoadReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distribution: Option<LoadDistribution>,
    /// SHA-256 of the exact indexed triangle stream (mm, little-endian f32).
    #[serde(default)]
    pub geometry_sha256: String,
    /// Absent for isotropic materials. For deposited filament, the named
    /// modulus and yield strength are the reference in-plane properties.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_model: Option<layer_strength::LayerModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub displacement_check: Option<CalculixComparison>,
    pub part_id: String,
    pub mesh_path: String,
    pub material_id: String,
    pub material_name_zh: String,
    pub recommended_process: String,
    pub solver_backend: String,
    pub solve_time_ms: u64,
    pub hex_element_count: usize,
    pub node_count: usize,
    pub dof_count: usize,
    pub pcg_iterations: usize,
    pub pcg_residual: f64,
    pub load_n: f64,
    pub load_axis: String,
    pub fixed_end: String,
    #[serde(default)]
    pub load_face: String,
    #[serde(default)]
    pub fixed_node_count: usize,
    #[serde(default)]
    pub loaded_node_count: usize,
    #[serde(default)]
    pub moment_nmm: f64,
    #[serde(default)]
    pub target_fos: f64,
    #[serde(default)]
    pub deflection_limit_mm: Option<f64>,
    pub modulus_mpa: f64,
    pub yield_mpa: f64,
    pub mass_g: f64,
    pub max_disp_mm: f64,
    pub max_von_mises_mpa: f64,
    pub min_fos: f64,
    pub verdict: String,
    pub hotspot_mm: [f32; 3],
    pub stress_samples: Vec<FeaStressSample>,
    /// Displacements interpolated at the three vertices of each input
    /// triangle. Optional, in mesh order, with no visual exaggeration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vertex_displacements_mm: Vec<[[f32; 3]; 3]>,
    pub calculix_inp_path: Option<String>,
}

/// Tool 53: Single material/process row in `fea_compare_materials`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaMaterialComparisonRow {
    pub rank: usize,
    pub material_id: String,
    pub material_name_zh: String,
    pub process: String,
    pub max_von_mises_mpa: f64,
    pub max_disp_mm: f64,
    pub min_fos: f64,
    pub mass_g: f64,
    pub est_unit_cost_cny: f64,
    pub verdict: String,
    pub meets_fos_req: bool,
    #[serde(default)]
    pub meets_limits: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_model: Option<layer_strength::LayerModel>,
}

/// Tool 53: `fea_compare_materials` ranked comparison & lowest-cost passing recommendation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaCompareMaterialsReport {
    pub part_id: String,
    pub mesh_path: String,
    pub load_n: f64,
    pub load_axis: String,
    pub fixed_end: String,
    pub batch_qty: u32,
    pub min_fos_req: f64,
    #[serde(default)]
    pub load_face: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deflection_limit_mm: Option<f64>,
    pub solve_time_ms: u64,
    pub recommended_material_id: String,
    pub recommended_process: String,
    pub recommendation_reason_zh: String,
    pub rows: Vec<FeaMaterialComparisonRow>,
}

/// Tool 60 (`ADR-21`): Anti-sink structural stiffening rib specification (`rib_thickness <= 0.6 * wall`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaRibSpec {
    pub count: usize,
    pub thickness_mm: f64,
    pub height_mm: f64,
    pub spacing_mm: f64,
    pub anti_sink_ratio: f64,
}

/// Geometry replay and the static solve on the resulting solid.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallVerification {
    pub original_max_disp_mm: f64,
    pub geometry: solid_geometry::dfm::wall::Measurement,
    pub response: FeaLoadReport,
}

/// Tool 60 (`ADR-21`): Reverse-sized process+material wall/rib option under anisotropic/creep constitutive law.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaProcessSizingOption {
    #[serde(default)]
    pub verification: Option<WallVerification>,
    pub process: ProcessKind,
    pub process_label_zh: String,
    pub material_id: String,
    pub material_label_zh: String,
    pub print_orientation_deg: f64,
    pub orientation_label_zh: String,
    pub constitutive_factor: f64,
    pub min_wall_mm: f64,
    pub recommended_ribs: Option<FeaRibSpec>,
    pub mass_g: f64,
    pub safety_factor: f64,
    pub max_deflection_mm: f64,
    pub max_von_mises_mpa: f64,
    pub unit_cost_cny: f64,
    pub passed: bool,
    pub recommended: bool,
    pub elimination_reason: Option<String>,
    pub rationale_zh: String,
}

/// Tool 60 (`ADR-21`): `fea_size_wall_anisotropic` full reverse wall/rib sizing & single-source dial gauge report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeaSizeWallAnisotropicReport {
    pub part_id: String,
    pub mesh_path: String,
    pub scenario_template: String,
    pub load_n: f64,
    pub target_fos: f64,
    pub max_deflection_mm: f64,
    pub original_est_wall_mm: f64,
    pub original_span_mm: [f64; 3],
    pub fixed_face_used: String,
    pub load_face_used: String,
    #[serde(default)]
    pub force_axis: String,
    #[serde(default)]
    pub print_orientation_deg: u16,
    #[serde(default)]
    pub fixed_node_count: usize,
    #[serde(default)]
    pub loaded_node_count: usize,
    #[serde(default)]
    pub moment_nmm: f64,
    #[serde(default)]
    pub pcg_residual: f64,
    #[serde(default)]
    pub batch_qty: u32,
    #[serde(default)]
    pub has_feasible_option: bool,
    pub recommended_process: Option<ProcessKind>,
    pub recommended_material_id: String,
    pub dial_gauge_deflection_mm: f64,
    pub dial_gauge_limit_mm: f64,
    pub dial_gauge_pass: bool,
    /// Both use the input solid and identical boundary conditions.
    #[serde(default)]
    pub fdm_original_fos: [f64; 2],
    #[serde(default)]
    pub fdm_original_deflection_mm: [f64; 2],
    pub fdm_flat_vs_vertical_fos_ratio: f64,
    pub options: Vec<FeaProcessSizingOption>,
    pub summary_zh: String,
    pub solve_time_ms: u64,
}
