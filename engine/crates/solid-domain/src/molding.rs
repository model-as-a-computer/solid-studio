use super::{fit_field, mold_inputs};
use serde::{Deserialize, Serialize};

// =============================================================================
// ADR-19 Mold Physics Depth: 50-Material DB, Packing/Cooling, Hex8 Warpage FEA & BVH Ejection (v2.2)
// =============================================================================

/// Tool 47: Single 3D cooling channel point with local coolant temperature.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoolingChannelPoint {
    pub pos_mm: [f32; 3],
    pub temp_c: f32,
}

/// Tool 47: Single 3D cooling circuit polyline loop.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoolingChannelLoop {
    pub loop_id: usize,
    pub region: String,
    pub diameter_mm: f32,
    pub points: Vec<CoolingChannelPoint>,
}

/// Diagnostics from the transient polymer and tool energy balance.
/// Coordinates are part coordinates in millimetres.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoolingBalance {
    pub start: mold_inputs::ThermalStart,
    pub dimensions: [usize; 3],
    pub active_cells: usize,
    pub boundary_faces: usize,
    pub steps: usize,
    pub dt_s: f64,
    pub peak_location_mm: [f64; 3],
    pub mean_temperature_c: f64,
    pub volume_mm3: f64,
    pub mesh_volume_mm3: f64,
    pub heat_from_polymer_j: f64,
    #[serde(alias = "heat_from_steel_j")]
    pub heat_from_tool_j: f64,
    pub heat_to_water_j: f64,
    pub relative_energy_error: f64,
    pub min_channel_clearance_mm: f64,
    pub max_channel_clearance_mm: f64,
}

/// Tool 47: Per-strategy (`conformal` or `straight`) thermal & hydraulic cooling summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoolingStrategySummary {
    #[serde(default)]
    pub hot_core_pct_at_gate_freeze: f64,
    #[serde(default)]
    pub sink_mark_spots: Vec<SinkMarkSpot>,
    #[serde(default)]
    pub thermal: Option<CoolingBalance>,
    /// Cooling overlaps packing. Only this remainder follows gate freeze.
    #[serde(default)]
    pub after_pack_s: f64,
    pub layout: String,
    #[serde(default)]
    pub center_temperature_c: f64,
    #[serde(default)]
    pub ejection_temperature_c: f64,
    #[serde(default)]
    pub section_mm: f64,
    pub cooling_time_s: f64,
    pub total_cycle_s: f64,
    pub mold_wall_max_c: f64,
    pub mold_wall_delta_c: f64,
    pub coolant_inlet_c: f64,
    pub coolant_outlet_c: f64,
    pub coolant_reynolds: f64,
    pub turbulent_flow: bool,
    pub channels: Vec<CoolingChannelLoop>,
}

/// Tool 47: Thick-section sink mark hotspot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SinkMarkSpot {
    pub pos_mm: [f32; 3],
    pub local_wall_mm: f64,
    pub sink_depth_mm: f64,
    pub severity: String,
}

/// Tool 47: `mold_simulate_packing_cooling` full report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackingCoolingReport {
    #[serde(default)]
    pub sink_layout: String,
    #[serde(default)]
    pub freeze_temperature_c: f64,
    #[serde(default)]
    pub batch_qty: u32,
    #[serde(default)]
    pub coolant_flow_lpm: f64,
    #[serde(default)]
    pub fill_time_s: f64,
    #[serde(default)]
    pub open_close_s: f64,
    pub part_id: String,
    pub mesh_path: String,
    pub material_id: String,
    pub material_name_zh: String,
    pub solver_backend: String,
    pub provenance: String,
    pub solve_time_ms: u64,
    pub wall_min_mm: f64,
    pub wall_mean_mm: f64,
    pub wall_max_mm: f64,
    pub gate_freeze_time_s: f64,
    pub packing_pressure_mpa: f64,
    pub packing_pressure_drop_mpa: f64,
    pub volumetric_shrinkage_pct: f64,
    pub max_sink_mark_mm: f64,
    pub sink_mark_pass: bool,
    pub sink_mark_spots: Vec<SinkMarkSpot>,
    pub conformal: CoolingStrategySummary,
    pub straight: CoolingStrategySummary,
    pub cycle_time_saved_s: f64,
    pub cycle_reduction_pct: f64,
    pub unit_cost_savings_cny: f64,
    pub batch_cost_savings_cny: f64,
    pub openfoam_cht_case_dir: Option<String>,
    pub openfoam_native_ran: bool,
}

/// Tool 48: Single 5× exaggerated warpage displacement sample point.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WarpageSamplePoint {
    pub orig_mm: [f32; 3],
    pub disp_mm: [f32; 3],
    pub warped_5x_mm: [f32; 3],
    pub mag_mm: f32,
}

/// Identical mesh, constraints, occupancy and nodal loads in both solvers.
/// The comparison is limited to numerical equilibrium and displacement.
pub const CALCULIX_SCOPE: &str = "same_discretization_nodal_displacements";
pub const WARP_BACKEND: &str = "thermoelastic_c3d8i_ssor_pcg";
pub const WARP_CCX_BACKEND: &str = "thermoelastic_c3d8i_ssor_pcg_and_calculix";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalculixComparison {
    #[serde(default)]
    pub scope: String,
    pub version: String,
    pub nodes_checked: usize,
    pub max_vector_error_mm: f64,
    pub comparison_limit_mm: f64,
    pub input_sha256: String,
}

/// Tool 48: `mold_simulate_warpage_fea` full 3D Hex8 thermo-elastic FEM report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WarpageFeaReport {
    #[serde(default)]
    pub thermal: Option<CoolingBalance>,
    #[serde(default)]
    pub calculix_comparison: Option<CalculixComparison>,
    #[serde(default)]
    pub displacement_field: Option<fit_field::ThermalGrid>,
    pub part_id: String,
    pub mesh_path: String,
    pub material_id: String,
    pub material_name_zh: String,
    pub cooling_layout: String,
    pub solver_backend: String,
    pub provenance: String,
    pub solve_time_ms: u64,
    pub hex_element_count: usize,
    pub node_count: usize,
    pub dof_count: usize,
    pub pcg_iterations: usize,
    pub pcg_residual: f64,
    pub shrink_flow_pct: f64,
    pub shrink_trans_pct: f64,
    pub cooling_delta_t_c: f64,
    pub max_warpage_mm: f64,
    pub flatness_error_mm: f64,
    pub tolerance_mm: f64,
    pub pass: bool,
    pub inverse_camber_compensation_mm: [f32; 3],
    pub warpage_5x_samples: Vec<WarpageSamplePoint>,
    pub calculix_inp_path: Option<String>,
    pub calculix_native_available: bool,
}

/// Tool 49: Clustered self-occluded undercut pocket detected by BVH dual-raycast.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndercutPocketCluster {
    pub pocket_id: usize,
    pub tri_count: usize,
    pub projected_area_mm2: f64,
    pub centroid_mm: [f32; 3],
    pub slider_dir: [f32; 3],
    pub required_slider_stroke_mm: f64,
}

/// Tool 49: Synthesized ejector pin with local wall thickness & whitening stress audit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EjectorPinSpec {
    #[serde(default)]
    pub face_index: usize,
    #[serde(default)]
    pub load_n: f64,
    #[serde(default)]
    pub radial_clearance_mm: f64,
    #[serde(default)]
    pub punching_shear_mpa: f64,
    #[serde(default)]
    pub punching_risk: bool,
    #[serde(default)]
    pub recommended_diameter_fits: bool,
    pub pin_id: usize,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub dia_mm: f64,
    pub recommended_dia_mm: f64,
    pub local_wall_mm: f64,
    pub stress_mpa: f64,
    pub whitening_risk: bool,
}

/// Tool 49: `mold_verify_undercut_ejector` full BVH dual-raycast & ejection mechanics report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndercutEjectorReport {
    #[serde(default)]
    pub cooling_layout: Option<String>,
    #[serde(default)]
    pub requested_pin_count: usize,
    #[serde(default)]
    pub load_center_mm: [f64; 3],
    #[serde(default)]
    pub reactions_balanced: bool,
    #[serde(default)]
    pub punching_risk_count: usize,
    #[serde(default)]
    pub allowable_shear_mpa: f64,
    #[serde(default)]
    pub direct_pull_clear: bool,
    #[serde(default)]
    pub pin_layout_pass: bool,
    pub part_id: String,
    pub mesh_path: String,
    pub pull_axis: String,
    pub material_id: String,
    pub solver_backend: String,
    pub solve_time_ms: u64,
    pub total_tri_count: usize,
    pub bvh_node_count: usize,
    pub undercut_tri_count: usize,
    pub undercut_pct: f64,
    pub projected_undercut_area_mm2: f64,
    pub pocket_count: usize,
    pub pockets: Vec<UndercutPocketCluster>,
    pub demold_force_kn: f64,
    pub eject_yield_mpa: f64,
    pub allowable_pin_stress_mpa: f64,
    pub whitening_risk_count: usize,
    pub ejection_pass: bool,
    pub ejector_pins: Vec<EjectorPinSpec>,
}
