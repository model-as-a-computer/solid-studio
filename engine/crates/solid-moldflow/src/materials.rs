use solid_domain::PolymerMaterial;

/// Built-in engineering polymer library with real Cross-WLF viscosity & 2-domain Tait PVT equations.
pub fn builtin_materials() -> Vec<PolymerMaterial> {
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
            k_thermal_w_per_m_k: 0.22,
            melt_temp_min_c: 220.0,
            melt_temp_c: 235.0,
            melt_temp_max_c: 250.0,
            mold_temp_min_c: 50.0,
            mold_temp_c: 75.0,
            mold_temp_max_c: 100.0,
            eject_temp_c: 105.0,
            freeze_temp_c: 125.0,
            max_shear_rate_s: 40_000.0,
            shrinkage_pct: 0.55,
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
            k_thermal_w_per_m_k: 0.19,
            melt_temp_min_c: 200.0,
            melt_temp_c: 225.0,
            melt_temp_max_c: 245.0,
            mold_temp_min_c: 40.0,
            mold_temp_c: 65.0,
            mold_temp_max_c: 80.0,
            eject_temp_c: 90.0,
            freeze_temp_c: 105.0,
            max_shear_rate_s: 50_000.0,
            shrinkage_pct: 0.50,
        },
        PolymerMaterial {
            id: "pa66_gf30".into(),
            polymer_type: "PA66+30%GF".into(),
            grade_name: "Zytel 70G30HSLR".into(),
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
            k_thermal_w_per_m_k: 0.31,
            melt_temp_min_c: 280.0,
            melt_temp_c: 295.0,
            melt_temp_max_c: 310.0,
            mold_temp_min_c: 80.0,
            mold_temp_c: 95.0,
            mold_temp_max_c: 110.0,
            eject_temp_c: 155.0,
            freeze_temp_c: 225.0,
            max_shear_rate_s: 60_000.0,
            shrinkage_pct: 0.35,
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
            k_thermal_w_per_m_k: 0.28,
            melt_temp_min_c: 270.0,
            melt_temp_c: 285.0,
            melt_temp_max_c: 300.0,
            mold_temp_min_c: 75.0,
            mold_temp_c: 85.0,
            mold_temp_max_c: 100.0,
            eject_temp_c: 120.0,
            freeze_temp_c: 190.0,
            max_shear_rate_s: 45_000.0,
            shrinkage_pct: 0.30,
        },
    ]
}

pub fn find_material(id_or_grade:&str)->Result<PolymerMaterial,String>{
    let q=id_or_grade.trim().to_ascii_lowercase();
    let id=match q.as_str(){
        "pc_abs"|"pc-345k"|"pc345k"|"pc/abs"|"pcabs"=>"pc_abs_pc345k",
        "pa66-gf30"=>"pa66_gf30",
        _=>&q,
    };
    builtin_materials().into_iter().find(|m|m.id==id || m.grade_name.eq_ignore_ascii_case(id)
        || m.polymer_type.eq_ignore_ascii_case(id)).ok_or_else(||format!("Unsupported reference grade {id_or_grade}"))
}

/// Real Cross-WLF shear viscosity model:
///   eta_0(T, P) = D1 * exp(-A1 * (T - T*) / (A2 + (T - T*))),  T* = D2 + D3 * P
///   eta(T, P, gamma_dot) = eta_0 / (1 + (eta_0 * gamma_dot / tau*)^(1 - n))
pub fn cross_wlf_viscosity_pa_s(
    mat: &PolymerMaterial,
    temp_c: f64,
    shear_rate_s: f64,
    pressure_pa: f64,
) -> f64 {
    let t_k = temp_c + 273.15;
    let t_star = mat.wlf_d2_k + mat.wlf_d3_k_per_pa * pressure_pa.max(0.0);
    let dt = (t_k - t_star).max(5.0);
    let a2 = mat.wlf_a2_tilde_k + mat.wlf_d3_k_per_pa * pressure_pa.max(0.0);
    let eta0 = mat.wlf_d1_pa_s * (-mat.wlf_a1 * dt / (a2 + dt)).exp();
    let gdot = shear_rate_s.max(1e-3);
    eta0 / (1.0 + (eta0 * gdot / mat.cross_tau_star_pa).powf(1.0 - mat.cross_n))
}

/// Real 2-Domain Modified Tait PVT equation of state:
///   v(T, P) = v_0(T) * (1 - C * ln(1 + P / B(T))),  C = 0.0894
pub fn tait_specific_volume_m3_per_kg(
    mat: &PolymerMaterial,
    temp_c: f64,
    pressure_pa: f64,
) -> f64 {
    const C_TAIT: f64 = 0.0894;
    let t_k = temp_c + 273.15;
    let p = pressure_pa.max(0.0);
    let t_trans = mat.tait_b5_k + mat.tait_b6_k_per_pa * p;
    let t_bar = t_k - mat.tait_b5_k;

    let (v0, b_t) = if t_k >= t_trans {
        // Melt domain
        let v0 = mat.tait_b1m_m3_per_kg + mat.tait_b2m_m3_per_kg_k * t_bar;
        let b_t = mat.tait_b3m_pa * (-mat.tait_b4m_per_k * t_bar).exp();
        (v0, b_t)
    } else {
        // Solid amorphous domain
        let v0 = mat.tait_b1s_m3_per_kg + mat.tait_b2s_m3_per_kg_k * t_bar;
        let b_t = mat.tait_b3s_pa * (-mat.tait_b4s_per_k * t_bar).exp();
        (v0, b_t)
    };
    v0 * (1.0 - C_TAIT * (1.0 + p / b_t.max(1.0)).ln())
}

pub fn tait_density_kg_m3(mat: &PolymerMaterial, temp_c: f64, pressure_pa: f64) -> f64 {
    1.0 / tait_specific_volume_m3_per_kg(mat, temp_c, pressure_pa)
}
