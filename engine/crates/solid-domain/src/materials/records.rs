//! Material exchange records for the reference study, FEA, pricing and Studio.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolymerMaterial {
    pub id: String,
    pub polymer_type: String,
    pub grade_name: String,
    pub producer: String,
    pub mfi_spec: String,
    // Cross-WLF viscosity parameters
    pub cross_n: f64,
    pub cross_tau_star_pa: f64,
    pub wlf_d1_pa_s: f64,
    pub wlf_d2_k: f64,
    pub wlf_d3_k_per_pa: f64,
    pub wlf_a1: f64,
    pub wlf_a2_tilde_k: f64,
    // 2-Domain Tait PVT parameters (melt & solid)
    pub tait_b5_k: f64,
    pub tait_b6_k_per_pa: f64,
    pub tait_b1m_m3_per_kg: f64,
    pub tait_b2m_m3_per_kg_k: f64,
    pub tait_b3m_pa: f64,
    pub tait_b4m_per_k: f64,
    pub tait_b1s_m3_per_kg: f64,
    pub tait_b2s_m3_per_kg_k: f64,
    pub tait_b3s_pa: f64,
    pub tait_b4s_per_k: f64,
    // Thermal & processing envelope
    pub cp_j_per_kg_k: f64,
    pub k_thermal_w_per_m_k: f64,
    pub melt_temp_min_c: f64,
    pub melt_temp_c: f64,
    pub melt_temp_max_c: f64,
    pub mold_temp_min_c: f64,
    pub mold_temp_c: f64,
    pub mold_temp_max_c: f64,
    pub eject_temp_c: f64,
    pub freeze_temp_c: f64,
    pub max_shear_rate_s: f64,
    pub shrinkage_pct: f64,
}

/// Tool 46: Single engineering plastic / photopolymer / reference entry in the 50-material catalog.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MaterialEntry50 {
    pub material_id: String,
    pub grade_code: String,
    pub display_name_zh: String,
    pub category: String,
    pub recommended_process: String,
    pub summary_zh: String,
    /// Thermal family used when a dedicated grade curve is unavailable.
    #[serde(default)]
    pub curve_family: String,
    #[serde(default)]
    pub pressure_model: TaitPressure,
    // Cross-WLF rheology
    pub n: f64,
    pub tau_star_pa: f64,
    pub d1_pa_s: f64,
    pub t_star_k: f64,
    #[serde(default)]
    pub d3_k_per_pa: f64,
    pub a1: f64,
    pub a2_k: f64,
    // 2-Domain Tait PVT
    pub b1m: f64,
    pub b2m: f64,
    pub b5_k: f64,
    pub b1s: f64,
    pub b2s: f64,
    // Thermal & mechanical properties
    pub k_w_mk: f64,
    pub cp_j_kgk: f64,
    pub melt_temp_c: f64,
    pub mold_temp_c: f64,
    pub eject_temp_c: f64,
    pub shrink_flow_pct: f64,
    pub shrink_trans_pct: f64,
    pub modulus_mpa: f64,
    pub yield_mpa: f64,
    pub cte_ppm_k: f64,
    pub density_g_cm3: f64,
    pub cost_cny_per_kg: f64,
}

/// Tool 46: `mold_material_library` response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MaterialLibraryResponse {
    pub action: String,
    pub total_catalog_count: usize,
    pub returned_count: usize,
    pub material: Option<MaterialEntry50>,
    pub materials: Vec<MaterialEntry50>,
}

/// Pressure dependence of melt and solid specific volumes.
/// The source distinguishes legacy screening estimates from grade curves.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub struct TaitPressure {
    pub b6_k_per_pa: f64,
    pub b3m_pa: f64,
    pub b4m_per_k: f64,
    pub b3s_pa: f64,
    pub b4s_per_k: f64,
    pub generic_estimate: bool,
}
