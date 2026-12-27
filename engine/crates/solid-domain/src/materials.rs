//! The Studio grade menu and the engineering library are views of the same records.
//! Only grades with an identified thermal family may enter the injection solver.
use crate::resins::{mold_grade, thermal_family, ResinMaterialSpec};
mod aliases;
mod families;
mod records;
pub mod reference;
pub use aliases::lookup_material_50;
pub use records::*;

#[derive(Clone, Copy)]
struct Curve {
    wlf: [f64; 6],
    pvt: [f64; 5],
    pressure: TaitPressure,
    cp: f64,
    d3: f64,
}

impl Curve {
    fn from_reference(r: &PolymerMaterial) -> Self {
        Self {
            wlf: [
                r.cross_n,
                r.cross_tau_star_pa,
                r.wlf_d1_pa_s,
                r.wlf_d2_k,
                r.wlf_a1,
                r.wlf_a2_tilde_k,
            ],
            d3: r.wlf_d3_k_per_pa,
            pvt: [
                r.tait_b1m_m3_per_kg,
                r.tait_b2m_m3_per_kg_k,
                r.tait_b5_k,
                r.tait_b1s_m3_per_kg,
                r.tait_b2s_m3_per_kg_k,
            ],
            pressure: TaitPressure {
                b6_k_per_pa: r.tait_b6_k_per_pa,
                b3m_pa: r.tait_b3m_pa,
                b4m_per_k: r.tait_b4m_per_k,
                b3s_pa: r.tait_b3s_pa,
                b4s_per_k: r.tait_b4s_per_k,
                generic_estimate: false,
            },
            cp: r.cp_j_per_kg_k,
        }
    }
    fn screening(wlf: [f64; 6], pvt: [f64; 5], cp: f64) -> Self {
        // Only the original atmospheric volumes are available for these
        // families. Keep the legacy estimate explicit in every result.
        Self {
            wlf,
            pvt,
            cp,
            d3: 0.,
            pressure: TaitPressure {
                b6_k_per_pa: 0.,
                b3m_pa: 165e6,
                b4m_per_k: 0.0042,
                b3s_pa: 260e6,
                b4s_per_k: 0.0028,
                generic_estimate: true,
            },
        }
    }
    fn for_family(id: &str) -> Option<Self> {
        match id {
            "pc_abs" | "abs" | "pa66_gf30" | "pet_cf15" => {
                let name = match id {
                    "abs" => "abs_pa757",
                    "pet_cf15" => "pet_cf",
                    _ => id,
                };
                reference::find_material(name)
                    .ok()
                    .as_ref()
                    .map(Self::from_reference)
            }
            _ => families::curve(id),
        }
    }
    fn from_entry(m: &MaterialEntry50) -> Self {
        Self {
            wlf: [m.n, m.tau_star_pa, m.d1_pa_s, m.t_star_k, m.a1, m.a2_k],
            d3: m.d3_k_per_pa,
            pvt: [m.b1m, m.b2m, m.b5_k, m.b1s, m.b2s],
            pressure: m.pressure_model,
            cp: m.cp_j_kgk,
        }
    }
    fn viscosity(&self, temp_c: f64, shear_rate_s: f64, pressure_pa: f64) -> f64 {
        let [n, tau, d1, d2, a1, a2] = self.wlf;
        let shift = self.d3 * pressure_pa.max(0.);
        let dt = (temp_c + 273.15 - (d2 + shift)).max(5.);
        let eta0 = d1 * (-a1 * dt / (a2 + shift + dt)).exp();
        eta0 / (1. + (eta0 * shear_rate_s.max(1e-3) / tau).powf(1. - n))
    }
    fn volume(&self, temp_c: f64, pressure_pa: f64) -> f64 {
        let [b1m, b2m, b5, b1s, b2s] = self.pvt;
        let model = self.pressure;
        let p = pressure_pa.max(0.);
        let dt = temp_c + 273.15 - b5;
        let (v, b) = if dt >= model.b6_k_per_pa * p {
            (b1m + b2m * dt, model.b3m_pa * (-model.b4m_per_k * dt).exp())
        } else {
            (b1s + b2s * dt, model.b3s_pa * (-model.b4s_per_k * dt).exp())
        };
        v * (1. - 0.0894 * (1. + p / b.max(1.)).ln())
    }
    fn bind(self, mut entry: MaterialEntry50, family: &str) -> MaterialEntry50 {
        [
            entry.n,
            entry.tau_star_pa,
            entry.d1_pa_s,
            entry.t_star_k,
            entry.a1,
            entry.a2_k,
        ] = self.wlf;
        [entry.b1m, entry.b2m, entry.b5_k, entry.b1s, entry.b2s] = self.pvt;
        entry.cp_j_kgk = self.cp;
        entry.d3_k_per_pa = self.d3;
        entry.pressure_model = self.pressure;
        entry.curve_family = family.into();
        if entry.recommended_process == "mold" {
            entry
                .summary_zh
                .push_str(&format!(" · 流变与比热参考 {family}"));
            if self.pressure.generic_estimate {
                entry.summary_zh.push_str(" · PVT 压缩项为通用估算，待实测");
            }
        }
        entry
    }
}

fn grade(g: &ResinMaterialSpec, process: &str) -> MaterialEntry50 {
    MaterialEntry50 {
        material_id: g.id.into(),
        grade_code: g.grade_code.into(),
        display_name_zh: g.display_name_zh.into(),
        category: g.category.into(),
        summary_zh: g.summary_zh.into(),
        recommended_process: process.into(),
        k_w_mk: g.k_w_mk as f64,
        melt_temp_c: g.melt_temp_c as f64,
        mold_temp_c: g.mold_temp_c as f64,
        eject_temp_c: g.eject_temp_c as f64,
        shrink_flow_pct: g.shrink_flow_pct as f64,
        shrink_trans_pct: g.shrink_trans_pct as f64,
        modulus_mpa: g.modulus_mpa as f64,
        yield_mpa: g.yield_mpa as f64,
        cte_ppm_k: g.cte_ppm_k as f64,
        density_g_cm3: g.density_g_cm3 as f64,
        cost_cny_per_kg: g.cost_cny_per_kg as f64,
        ..Default::default()
    }
}

fn entry_for(id: &str) -> Option<MaterialEntry50> {
    if id == "pa12_gf" {
        let mut p = entry_for("pa12")?;
        p.material_id = id.into();
        p.grade_code = "PA12-GF".into();
        p.recommended_process = "sls_mjf".into();
        p.display_name_zh = "PA12-GF 尼龙烧结".into();
        p.modulus_mpa = 3400.;
        p.yield_mpa = 62.;
        p.density_g_cm3 = 1.08;
        p.cost_cny_per_kg = 195.;
        p.summary_zh = "玻纤尼龙烧结估算".into();
        return Some(p);
    }
    if let Some(preset) = solid_geometry::printing::FILAMENTS
        .into_iter()
        .find(|p| p.material_id == id)
    {
        let mut entry = if id == "petg_filament" {
            let mut e = entry_for("petg_inj")?;
            e.material_id = id.into();
            e.grade_code = "PETG filament".into();
            e.display_name_zh = "PETG 打印耗材".into();
            e.summary_zh = "力学参数参考 PETG 注塑料 · 需实测校核".into();
            e.recommended_process = "fdm".into();
            e.category = "fdm".into();
            e
        } else {
            Curve::for_family(id)?.bind(families::supplemental(id)?, id)
        };
        entry.density_g_cm3 = preset.density_g_cm3;
        entry.cost_cny_per_kg = preset.price_per_kg;
        return Some(entry);
    }
    if let Some(g) = mold_grade(families::grade_id(id)) {
        let (process, family) = match g.id {
            "pa_cf15" => ("fdm", "pa12_cf"),
            "pet_cf15" => ("fdm", "pet_cf15"),
            "sla_tough_2000" | "sla_high_temp" => ("sla", g.id),
            _ => ("mold", thermal_family(g.id)?),
        };
        return Some(Curve::for_family(family)?.bind(grade(g, process), family));
    }
    Some(Curve::for_family(id)?.bind(families::supplemental(id)?, id))
}

pub fn catalog_50() -> Vec<MaterialEntry50> {
    families::FAMILIES
        .into_iter()
        .map(|id| entry_for(id).expect("catalog family"))
        .collect()
}

pub fn resolve_mold_grade(id: Option<&str>) -> Result<MaterialEntry50, String> {
    let id = id.unwrap_or("pc_abs");
    lookup_material_50(id)
        .filter(|m| m.recommended_process == "mold")
        .ok_or_else(|| {
            if mold_grade(id).is_some() {
                format!("{id} lacks suitable injection thermal data. Choose a supported molding grade.")
            } else {
                format!("Unknown or unsupported injection grade {id}")
            }
        })
}

pub fn cross_wlf_eta_50(m: &MaterialEntry50, temp_c: f64, shear_rate_s: f64) -> f64 {
    Curve::from_entry(m).viscosity(temp_c, shear_rate_s, 0.)
}
pub fn tait_specific_vol_50(m: &MaterialEntry50, temp_c: f64, pressure_pa: f64) -> f64 {
    Curve::from_entry(m).volume(temp_c, pressure_pa)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_record_across_engineering_views_and_legacy_aliases() {
        let catalog = catalog_50();
        assert_eq!(catalog.len(), 50);
        for listed in &catalog {
            let found = lookup_material_50(&listed.material_id).unwrap();
            assert_eq!(
                serde_json::to_value(&found).unwrap(),
                serde_json::to_value(listed).unwrap(),
                "{}",
                listed.material_id
            );
            if listed.recommended_process == "mold" {
                let active = resolve_mold_grade(Some(&listed.material_id)).unwrap();
                assert_eq!(active.grade_code, listed.grade_code);
                assert_eq!(active.modulus_mpa, listed.modulus_mpa);
            }
        }
        for (legacy, canonical) in [
            ("PA66-GF30", "pa66_gf30"),
            ("ABS", "abs_pa757"),
            ("pc_abs_pc345k", "pc_abs"),
            ("pom", "pom_500p"),
            ("pa66", "pa66_natural"),
        ] {
            let report = resolve_mold_grade(Some(legacy)).unwrap();
            let fea = lookup_material_50(canonical).unwrap();
            let studio = mold_grade(canonical).unwrap();
            assert_eq!(report.material_id, studio.id);
            assert_eq!(report.grade_code, studio.grade_code);
            assert_eq!(report.yield_mpa, studio.yield_mpa as f64);
            assert_eq!(report.modulus_mpa, fea.modulus_mpa);
            assert_eq!(report.cost_cny_per_kg, fea.cost_cny_per_kg);
        }
        assert!(resolve_mold_grade(Some("pet_gf30")).unwrap_err().contains("lacks suitable injection thermal"));
        assert!(resolve_mold_grade(Some("unknown")).unwrap_err().contains("Unknown"));
        for id in ["sla_tough_2000", "unknown", "al6061", "pa12_gf", "pet_cf15"] {
            assert!(resolve_mold_grade(Some(id)).is_err(), "{id}");
        }
    }

    #[test]
    fn filament_presets_match_structural_estimates() {
        for p in solid_geometry::printing::FILAMENTS {
            let grade = lookup_material_50(p.material_id).unwrap();
            assert_eq!(grade.density_g_cm3, p.density.parse::<f64>().unwrap());
            assert_eq!(grade.cost_cny_per_kg, p.price_per_kg);
            assert_eq!(grade.recommended_process, "fdm");
        }
        assert_eq!(
            lookup_material_50("PAHT-CF").unwrap().material_id,
            "pa_cf15"
        );
        assert_eq!(
            lookup_material_50("PA12-CF").unwrap().material_id,
            "pa12_cf"
        );
        assert_eq!(lookup_material_50("PLA+").unwrap().material_id, "pla_plus");
    }

    #[test]
    fn reference_flow_and_packing_share_the_pressure_and_shear_laws() {
        for (legacy, id) in [
            ("pc_abs_pc345k", "pc_abs"),
            ("abs_pa757", "abs_pa757"),
            ("pa66_gf30", "pa66_gf30"),
            ("pet_cf", "pet_cf15"),
        ] {
            let r = reference::find_material(legacy).unwrap();
            let m = lookup_material_50(id).unwrap();
            assert_eq!(m.d1_pa_s, r.wlf_d1_pa_s);
            assert!(!m.pressure_model.generic_estimate);
            assert_eq!(m.melt_temp_c, r.melt_temp_c);
            assert_eq!(m.k_w_mk, r.k_thermal_w_per_m_k);
            for t in [25., m.melt_temp_c] {
                for p in [0., 50e6, 100e6] {
                    assert_eq!(
                        tait_specific_vol_50(&m, t, p),
                        reference::tait_specific_volume_m3_per_kg(&r, t, p)
                    );
                }
                assert_eq!(
                    cross_wlf_eta_50(&m, t, 400.),
                    reference::cross_wlf_viscosity_pa_s(&r, t, 400., 0.)
                );
            }
        }
        let m = resolve_mold_grade(Some("pom")).unwrap();
        assert!(m.pressure_model.generic_estimate && m.summary_zh.contains("通用估算"));
        assert_ne!(
            m.pressure_model,
            resolve_mold_grade(None).unwrap().pressure_model
        );
    }
}
