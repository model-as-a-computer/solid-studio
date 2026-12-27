//! Legacy four-grade projection used by M02. The complete curve sets
//! are also the inputs to the general manufacturing and FEA catalog.
use super::{Curve, PolymerMaterial};
use crate::resins::mold_grade;

/// Preserve the legacy wire IDs for saved reference studies.
pub fn builtin_materials() -> Vec<PolymerMaterial> {
    let pc = mold_grade("pc_abs").expect("PC-345K");
    let abs = mold_grade("abs_pa757").expect("PA-757");
    let nylon = mold_grade("pa66_gf30").expect("Zytel");
    let pet = mold_grade("pet_cf15").expect("PET-CF");
    vec![
        // CHI-MEI WONDERLOY PC-345K (Exact resin from Shenzhen PTC Creo factory report Slide 5)
        PolymerMaterial {
            id: "pc_abs_pc345k".into(),
            polymer_type: "PC+ABS".into(),
            grade_name: "WONDERLOY PC-345K".into(),
            producer: "CHI-MEI".into(),
            mfi_spec: "MFI(260,5)=24 g/10min".into(),
            // Cross-WLF calibrated to MFI(260,5)=24 PC+ABS
            cross_n: 0.285,
            cross_tau_star_pa: 54_000.0,
            wlf_d1_pa_s: 2.8e11,
            wlf_d2_k: 398.15,
            wlf_d3_k_per_pa: 0.0,
            wlf_a1: 26.8,
            wlf_a2_tilde_k: 51.6,
            // 2-Domain Tait PVT (melt & solid)
            tait_b5_k: 403.15,
            tait_b6_k_per_pa: 2.6e-7,
            tait_b1m_m3_per_kg: 9.38e-4,
            tait_b2m_m3_per_kg_k: 6.1e-7,
            tait_b3m_pa: 1.48e8,
            tait_b4m_per_k: 4.1e-3,
            tait_b1s_m3_per_kg: 9.05e-4,
            tait_b2s_m3_per_kg_k: 2.4e-7,
            tait_b3s_pa: 2.15e8,
            tait_b4s_per_k: 3.2e-3,
            // Thermal & processing window
            cp_j_per_kg_k: 1850.0,
            k_thermal_w_per_m_k: pc.k_w_mk as f64,
            melt_temp_min_c: 220.0,
            melt_temp_c: pc.melt_temp_c as f64,
            melt_temp_max_c: 250.0,
            mold_temp_min_c: 50.0,
            mold_temp_c: pc.mold_temp_c as f64,
            mold_temp_max_c: 100.0,
            eject_temp_c: pc.eject_temp_c as f64,
            freeze_temp_c: 125.0,
            max_shear_rate_s: 40_000.0,
            shrinkage_pct: pc.shrink_flow_pct as f64,
        },
        PolymerMaterial {
            id: "abs_pa757".into(),
            polymer_type: "ABS".into(),
            grade_name: "POLYLAC PA-757".into(),
            producer: "CHI-MEI".into(),
            mfi_spec: "MFI(200,5)=1.8 g/10min".into(),
            cross_n: 0.260,
            cross_tau_star_pa: 48_000.0,
            wlf_d1_pa_s: 4.2e11,
            wlf_d2_k: 373.15,
            wlf_d3_k_per_pa: 0.0,
            wlf_a1: 28.4,
            wlf_a2_tilde_k: 51.6,
            tait_b5_k: 378.15,
            tait_b6_k_per_pa: 2.5e-7,
            tait_b1m_m3_per_kg: 9.85e-4,
            tait_b2m_m3_per_kg_k: 6.4e-7,
            tait_b3m_pa: 1.32e8,
            tait_b4m_per_k: 4.3e-3,
            tait_b1s_m3_per_kg: 9.52e-4,
            tait_b2s_m3_per_kg_k: 2.3e-7,
            tait_b3s_pa: 2.02e8,
            tait_b4s_per_k: 3.0e-3,
            cp_j_per_kg_k: 1920.0,
            k_thermal_w_per_m_k: abs.k_w_mk as f64,
            melt_temp_min_c: 200.0,
            melt_temp_c: abs.melt_temp_c as f64,
            melt_temp_max_c: 245.0,
            mold_temp_min_c: 40.0,
            mold_temp_c: abs.mold_temp_c as f64,
            mold_temp_max_c: 80.0,
            eject_temp_c: abs.eject_temp_c as f64,
            freeze_temp_c: 105.0,
            max_shear_rate_s: 50_000.0,
            shrinkage_pct: abs.shrink_flow_pct as f64,
        },
        PolymerMaterial {
            id: "pa66_gf30".into(),
            polymer_type: "PA66+30%GF".into(),
            grade_name: "Zytel 70G30".into(),
            producer: "Celanese/DuPont".into(),
            mfi_spec: "MVR(275,5)=35 cm3/10min".into(),
            cross_n: 0.340,
            cross_tau_star_pa: 68_000.0,
            wlf_d1_pa_s: 1.9e10,
            wlf_d2_k: 353.15,
            wlf_d3_k_per_pa: 0.0,
            wlf_a1: 24.5,
            wlf_a2_tilde_k: 51.6,
            tait_b5_k: 518.15,
            tait_b6_k_per_pa: 1.8e-7,
            tait_b1m_m3_per_kg: 8.15e-4,
            tait_b2m_m3_per_kg_k: 5.0e-7,
            tait_b3m_pa: 1.95e8,
            tait_b4m_per_k: 3.8e-3,
            tait_b1s_m3_per_kg: 7.35e-4,
            tait_b2s_m3_per_kg_k: 1.8e-7,
            tait_b3s_pa: 2.95e8,
            tait_b4s_per_k: 2.6e-3,
            cp_j_per_kg_k: 2050.0,
            k_thermal_w_per_m_k: nylon.k_w_mk as f64,
            melt_temp_min_c: 280.0,
            melt_temp_c: nylon.melt_temp_c as f64,
            melt_temp_max_c: 310.0,
            mold_temp_min_c: 80.0,
            mold_temp_c: nylon.mold_temp_c as f64,
            mold_temp_max_c: 110.0,
            eject_temp_c: nylon.eject_temp_c as f64,
            freeze_temp_c: 225.0,
            max_shear_rate_s: 60_000.0,
            shrinkage_pct: nylon.shrink_flow_pct as f64,
        },
        PolymerMaterial {
            id: "pet_cf".into(),
            polymer_type: "PET+15%CF".into(),
            grade_name: "PET-CF Engineering".into(),
            producer: "Bambu/Generic".into(),
            mfi_spec: "MFI(280,2.16)=18 g/10min".into(),
            cross_n: 0.310,
            cross_tau_star_pa: 62_000.0,
            wlf_d1_pa_s: 8.5e10,
            wlf_d2_k: 358.15,
            wlf_d3_k_per_pa: 0.0,
            wlf_a1: 25.2,
            wlf_a2_tilde_k: 51.6,
            tait_b5_k: 495.15,
            tait_b6_k_per_pa: 2.1e-7,
            tait_b1m_m3_per_kg: 8.45e-4,
            tait_b2m_m3_per_kg_k: 5.2e-7,
            tait_b3m_pa: 1.75e8,
            tait_b4m_per_k: 3.9e-3,
            tait_b1s_m3_per_kg: 7.70e-4,
            tait_b2s_m3_per_kg_k: 2.0e-7,
            tait_b3s_pa: 2.55e8,
            tait_b4s_per_k: 2.8e-3,
            cp_j_per_kg_k: 1760.0,
            k_thermal_w_per_m_k: pet.k_w_mk as f64,
            melt_temp_min_c: 270.0,
            melt_temp_c: pet.melt_temp_c as f64,
            melt_temp_max_c: 300.0,
            mold_temp_min_c: 75.0,
            mold_temp_c: pet.mold_temp_c as f64,
            mold_temp_max_c: 100.0,
            eject_temp_c: pet.eject_temp_c as f64,
            freeze_temp_c: 190.0,
            max_shear_rate_s: 45_000.0,
            shrinkage_pct: pet.shrink_flow_pct as f64,
        },
    ]
}

pub fn find_material(id_or_grade: &str) -> Result<PolymerMaterial, String> {
    let q = id_or_grade.trim().to_ascii_lowercase();
    let id = match q.as_str() {
        "pc_abs" | "pc-345k" | "pc345k" | "pc/abs" | "pcabs" => "pc_abs_pc345k",
        "pa66-gf30" => "pa66_gf30",
        _ => &q,
    };
    builtin_materials()
        .into_iter()
        .find(|m| {
            m.id == id
                || m.grade_name.eq_ignore_ascii_case(id)
                || m.polymer_type.eq_ignore_ascii_case(id)
        })
        .ok_or_else(|| format!("Unsupported reference grade {id_or_grade}"))
}

pub fn cross_wlf_viscosity_pa_s(
    mat: &PolymerMaterial,
    temp_c: f64,
    shear_rate_s: f64,
    pressure_pa: f64,
) -> f64 {
    Curve::from_reference(mat).viscosity(temp_c, shear_rate_s, pressure_pa)
}

pub fn tait_specific_volume_m3_per_kg(mat: &PolymerMaterial, temp_c: f64, pressure_pa: f64) -> f64 {
    Curve::from_reference(mat).volume(temp_c, pressure_pa)
}

pub fn tait_density_kg_m3(mat: &PolymerMaterial, temp_c: f64, pressure_pa: f64) -> f64 {
    1. / tait_specific_volume_m3_per_kg(mat, temp_c, pressure_pa)
}
