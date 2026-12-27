use super::{AssemblyRollup, FeaLoadReport, ProcessKind};
use serde::{Deserialize, Serialize};

// =============================================================================
// ADR-17 & ADR-18 Universal Multi-Process Physics Stages & Global Allocator (v2.1)
// =============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SliderCluster {
    pub cluster_id: usize,
    pub centroid_mm: [f32; 3],
    pub pull_dir: [f32; 3],
    pub area_cm2: f64,
    pub slider_cost_cny: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldDemoldOption {
    pub option_id: String,
    pub label: String,
    pub recommended: bool,
    pub slider_count: usize,
    pub lifter_count: usize,
    pub mold_cost_cny: f64,
    pub piece_cost_cny: f64,
    pub unit_tco_cny: f64,
    pub savings_vs_ma_mold_cny: f64,
    pub savings_vs_ma_unit_cny: f64,
    pub lead_time_days: u32,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldSteelOption {
    pub steel_id: String,
    pub label: String,
    pub shot_life: u32,
    pub mold_multiplier: f64,
    pub mold_cost_cny: f64,
    pub unit_tco_cny: f64,
    pub lead_time_days: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldCavityOption {
    pub cavities: u32,
    pub mold_cost_cny: f64,
    pub piece_cost_cny: f64,
    pub unit_tco_cny: f64,
    pub throughput_multiplier: f64,
}

/// Tool 40: `mold_analyze_demold` (`ADR-17` View A).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldDemoldReport {
    pub mesh_path: String,
    pub pull_axis: String,
    pub auto_selected_axis: bool,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub bbox_size_mm: [f32; 3],
    pub tri_count: usize,
    pub volume_cm3: f64,
    pub surface_area_cm2: f64,
    pub safe_draft_pct: f64,
    pub risk_draft_pct: f64,
    pub undercut_pct: f64,
    pub parting_z_mm: f32,
    pub slider_count: usize,
    pub slider_clusters: Vec<SliderCluster>,
    pub ejector_pins_xy_mm: Vec<[f32; 2]>,
    pub batch_qty: u32,
    pub mold_steel: String,
    pub cavities: u32,
    pub options: Vec<MoldDemoldOption>,
    pub steel_comparison: Vec<MoldSteelOption>,
    pub cavities_comparison: Vec<MoldCavityOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MorphStageDescriptor {
    #[serde(default)]
    pub geometry_verified: bool,
    #[serde(default)]
    pub mesh_sha256: Option<String>,
    #[serde(default)]
    pub volume_cm3: Option<f64>,
    pub step_index: usize,
    pub code: String,
    pub label: String,
    pub progress: f32,
    pub exterior_delta_mm: f64,
    pub active_sliders: usize,
    pub safe_draft_pct: f64,
    pub summary: String,
}

/// Tool 41: `mold_simulate_dfm_morph` (`ADR-17` View B).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoldDfmMorphReport {
    #[serde(default)]
    pub geometry_verified: bool,
    #[serde(default)]
    pub blocked_reason: Option<String>,
    #[serde(default)]
    pub source_mesh_sha256: String,
    #[serde(default)]
    pub finished_mesh_sha256: Option<String>,
    #[serde(default)]
    pub before_volume_cm3: f64,
    #[serde(default)]
    pub after_volume_cm3: Option<f64>,
    #[serde(default)]
    pub measured_floor_mm: Option<f32>,
    #[serde(default)]
    pub through_open: bool,
    #[serde(default)]
    pub strength_evaluated: bool,
    pub mesh_path: String,
    pub batch_qty: u32,
    pub apply_fillet_mm: f64,
    pub apply_draft_deg: f64,
    pub remove_undercuts: bool,
    pub uniform_wall_mm: f64,
    pub fillet_edge_count: usize,
    pub sliders_before: usize,
    pub sliders_after: usize,
    pub safe_draft_before_pct: f64,
    pub safe_draft_after_pct: f64,
    pub max_exterior_delta_mm: f64,
    pub visually_invisible: Option<bool>,
    pub before_mold_cny: f64,
    pub after_mold_cny: f64,
    pub mold_savings_cny: f64,
    pub before_unit_cny: f64,
    pub after_unit_cny: f64,
    pub unit_savings_cny: f64,
    pub cooling_speedup_pct: Option<f64>,
    pub material_savings_pct: f64,
    pub safety_factor_before: Option<f64>,
    pub safety_factor_after: Option<f64>,
    pub strength_pass: bool,
    pub committed_step_path: Option<String>,
    pub occt_verified: bool,
    pub morph_preview: Vec<MorphStageDescriptor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CncToolpathOption {
    #[serde(default)]
    pub clearance: Option<solid_geometry::mill_access::Survey>,
    #[serde(default)]
    pub geometry_screen_passed: bool,
    #[serde(default)]
    pub inaccessible_faces: Vec<u32>,
    #[serde(default)]
    pub radii_mm: Vec<f32>,
    pub option_id: String,
    pub label: String,
    pub recommended: bool,
    pub axes: u8,
    pub setups: u8,
    pub cycle_time_min: f64,
    pub unit_cost_cny: f64,
    pub savings_vs_5axis_cny: f64,
    pub savings_vs_keep_corner_cny: f64,
    pub batch_savings_cny: f64,
    pub rationale: String,
}

/// Tool 42: `cnc_analyze_toolpath` (`ADR-17` Standalone 5-Axis vs 3-Axis CNC).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CncToolpathReport {
    pub mesh_path: String,
    pub material: String,
    pub batch_qty: u32,
    pub bbox_size_mm: [f32; 3],
    pub billet_size_mm: [f32; 3],
    pub part_vol_cm3: f64,
    pub billet_vol_cm3: f64,
    pub removal_pct: f64,
    pub oblique_area_pct: f64,
    pub setups_3axis: u8,
    pub setups_5axis: u8,
    pub a_deg: f64,
    pub c_deg: f64,
    /// A tolerance can only be certified by metrology on a manufactured part.
    pub coaxiality_mm: Option<f64>,
    #[serde(default)]
    pub toolpath_preview_only: bool,
    #[serde(default)]
    pub radius_measurement_available: bool,
    pub cutter_diameter_mm: f64,
    pub enlarge_fillet_mm: f64,
    pub sharp_corner_count: usize,
    pub min_corner_radius_mm: f64,
    pub sharp_corner_xyz_mm: [f32; 3],
    pub spindle_spec: String,
    pub options: Vec<CncToolpathOption>,
    pub toolpath_pts_mm: Vec<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlaOrientationOption {
    pub option_id: String,
    pub label: String,
    pub tilt_deg: f64,
    pub hollowed: bool,
    pub recommended: bool,
    pub tilted_height_mm: f64,
    pub total_layers: u32,
    pub max_slice_area_cm2: f64,
    pub support_count: usize,
    pub support_tip_mm: f64,
    pub hollow_savings_pct: f64,
    #[serde(default)]
    pub drain_holes_mm: Vec<[f32; 3]>,
    #[serde(default)]
    pub trapped_sections: usize,
    #[serde(default)]
    pub flat_comparison_available: bool,
    pub resin_ml: f64,
    pub print_time_min: f64,
    pub unit_cost_cny: f64,
    pub savings_vs_flat_cny: f64,
    pub batch_savings_cny: f64,
    pub suction_risk: String,
    pub rationale: String,
}

/// Tool 43: `sla_analyze_orientation` (`ADR-17` Standalone SLA Vat Orientation & Hollowing).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlaOrientationReport {
    pub mesh_path: String,
    pub batch_qty: u32,
    pub resin_type: String,
    pub layer_thickness_mm: f64,
    pub wall_thickness_mm: f64,
    pub part_vol_cm3: f64,
    pub surface_area_cm2: f64,
    pub recommended_option_id: String,
    #[serde(default)]
    pub excluded_orientations: Vec<String>,
    pub drain_holes_mm: Vec<[f32; 3]>,
    pub drain_hole_diameter_mm: f64,
    pub options: Vec<SlaOrientationOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParetoUnitAllocation {
    pub rank: usize,
    pub unit_id: String,
    pub display_name: String,
    pub process: ProcessKind,
    pub locked_indivisible: bool,
    pub part_count: usize,
    pub part_ids: Vec<String>,
    pub unit_cost_cny: f64,
    pub tooling_cny: f64,
    pub cost_share_pct: f64,
    pub cumulative_share_pct: f64,
    pub pending_dfm_savings_cny: f64,
    pub min_safety_factor: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TcoCurvePoint {
    pub batch_qty: u32,
    pub zero_mold_unit_cny: Option<f64>,
    pub hybrid_al_mold_unit_cny: Option<f64>,
    pub steel_mass_unit_cny: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TcoRampCurves {
    pub batch_points: Vec<u32>,
    pub points: Vec<TcoCurvePoint>,
    pub al_beats_zero_qty: Option<u32>,
    pub steel_beats_al_qty: Option<u32>,
    pub steel_5k_unit_cny: Option<f64>,
}

/// Tool 44: `assembly_optimize_process_mix` (`ADR-18` Global Batch & Cost-Driven Allocator).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessMixOptimizationReport {
    pub assembly_name: String,
    pub batch_qty: u32,
    pub strategy: String,
    pub target_unit_budget_cny: Option<f64>,
    pub min_safety_factor_req: f64,
    pub achieved_min_safety_factor: Option<f64>,
    #[serde(default)]
    pub applied: bool,
    #[serde(default)]
    pub load_kg: f64,
    #[serde(default)]
    pub infeasible_reasons: Vec<String>,
    #[serde(default)]
    pub member_studies: std::collections::BTreeMap<String, FeaLoadReport>,
    pub safety_guardrail_pass: bool,
    pub total_unit_tco_cny: f64,
    pub total_tooling_cny: f64,
    pub total_pending_dfm_savings_cny: f64,
    pub budget_pass: bool,
    pub top2_share_pct: f64,
    pub pareto_units: Vec<ParetoUnitAllocation>,
    pub tco_curves: TcoRampCurves,
    pub rollup: AssemblyRollup,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartDfmDeltaItem {
    pub part_id: String,
    pub process: ProcessKind,
    pub change_label: String,
    pub status: String,
    pub unit_delta_cny: f64,
    pub tooling_delta_cny: f64,
    pub exterior_delta_mm: Option<f64>,
    pub safety_factor: Option<f64>,
    #[serde(default)]
    pub original_mesh_sha256: String,
    #[serde(default)]
    pub finished_mesh_sha256: String,
    #[serde(default)]
    pub baseline_safety_factor: Option<f64>,
    #[serde(default)]
    pub max_displacement_mm: Option<f64>,
    #[serde(default)]
    pub strength_pass: bool,
}

/// Tool 45: `assembly_evaluate_dfm_delta` (`ADR-18` Before-vs-After DFM Design-Change Ledger).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssemblyDfmDeltaReport {
    pub assembly_name: String,
    pub batch_qty: u32,
    pub baseline_unit_tco_cny: f64,
    pub current_unit_tco_cny: f64,
    pub potential_after_all_dfm_unit_cny: f64,
    pub baseline_tooling_cny: f64,
    pub current_tooling_cny: f64,
    pub tooling_saved_cny: f64,
    pub pending_unit_savings_cny: f64,
    pub pending_batch_savings_cny: f64,
    pub min_safety_factor: Option<f64>,
    #[serde(default)]
    pub load_kg: f64,
    #[serde(default)]
    pub required_safety_factor: f64,
    #[serde(default)]
    pub unverified_parts: Vec<String>,
    #[serde(default)]
    pub potential_strength_pass: bool,
    #[serde(default)]
    pub scope: String,
    pub strength_guardrail_pass: bool,
    pub applied_count: usize,
    pub pending_count: usize,
    pub dfm_items: Vec<PartDfmDeltaItem>,
}
