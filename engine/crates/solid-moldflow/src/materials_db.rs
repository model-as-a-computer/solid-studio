//! Tool 46 presentation and ranking. All callers share the domain catalog.
pub use solid_domain::materials::{
    catalog_50,lookup_material_50,resolve_mold_grade,cross_wlf_eta_50,tait_specific_vol_50,
};
use solid_domain::{MaterialEntry50,MaterialLibraryResponse};

/// Tool 46 entry point: `list` (with optional `category` and `query`), `get` (by `material_id`),
/// or `recommend` (filtered & ranked by `min_yield_mpa`, `max_cost_cny_kg`, `process`).
pub fn query_material_library(
    action: &str,
    material_id: Option<&str>,
    category: Option<&str>,
    query: Option<&str>,
    min_yield_mpa: Option<f64>,
    max_cost_cny_kg: Option<f64>,
    process: Option<&str>,
) -> Result<MaterialLibraryResponse, String> {
    let all = catalog_50();
    let total = all.len();
    let act = action.trim().to_ascii_lowercase();

    match act.as_str() {
        "get" => {
            let req_id = material_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "mold_material_library action='get' requires 'material_id'".to_string())?;
            let found = resolve_mold_grade(Some(req_id)).ok().or_else(||lookup_material_50(req_id))
                .ok_or_else(|| format!("Unknown material_id '{}' (catalog has {} materials)", req_id, total))?;
            Ok(MaterialLibraryResponse {
                action: "get".to_string(),
                total_catalog_count: total,
                returned_count: 1,
                material: Some(found.clone()),
                materials: vec![found],
            })
        }
        "recommend" => {
            let min_y = min_yield_mpa.unwrap_or(0.0);
            let max_c = max_cost_cny_kg.unwrap_or(f64::INFINITY);
            let proc_filter = process.map(|p| p.trim().to_ascii_lowercase());
            let mut filtered: Vec<MaterialEntry50> = all
                .into_iter()
                .filter(|m| m.yield_mpa >= min_y && m.cost_cny_per_kg <= max_c)
                .filter(|m| {
                    proc_filter
                        .as_deref()
                        .map(|pf| pf.is_empty() || m.recommended_process == pf)
                        .unwrap_or(true)
                })
                .collect();
            // Rank by strength-per-cost ratio (MPa / CNY/kg), tie-break by lower shrinkage anisotropy
            filtered.sort_by(|a, b| {
                let sa = a.yield_mpa / a.cost_cny_per_kg.max(1.0);
                let sb = b.yield_mpa / b.cost_cny_per_kg.max(1.0);
                sb.partial_cmp(&sa)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| {
                        let aniso_a = (a.shrink_trans_pct - a.shrink_flow_pct).abs();
                        let aniso_b = (b.shrink_trans_pct - b.shrink_flow_pct).abs();
                        aniso_a
                            .partial_cmp(&aniso_b)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
            });
            let top = filtered.first().cloned();
            let count = filtered.len();
            Ok(MaterialLibraryResponse {
                action: "recommend".to_string(),
                total_catalog_count: total,
                returned_count: count,
                material: top,
                materials: filtered,
            })
        }
        "" | "list" => {
            let cat_f = category.map(|c| c.trim().to_ascii_lowercase());
            let q_f = query.map(|q| q.trim().to_ascii_lowercase());
            let filtered: Vec<MaterialEntry50> = all
                .into_iter()
                .filter(|m| {
                    cat_f
                        .as_deref()
                        .map(|cf| cf.is_empty() || m.category == cf)
                        .unwrap_or(true)
                })
                .filter(|m| {
                    q_f.as_deref()
                        .map(|qf| {
                            qf.is_empty()
                                || m.material_id.to_ascii_lowercase().contains(qf)
                                || m.grade_code.to_ascii_lowercase().contains(qf)
                                || m.display_name_zh.to_ascii_lowercase().contains(qf)
                                || m.summary_zh.to_ascii_lowercase().contains(qf)
                        })
                        .unwrap_or(true)
                })
                .collect();
            let count = filtered.len();
            Ok(MaterialLibraryResponse {
                action: "list".to_string(),
                total_catalog_count: total,
                returned_count: count,
                material: None,
                materials: filtered,
            })
        }
        other => Err(format!(
            "Unsupported action '{}' for mold_material_library (use 'list', 'get', or 'recommend')",
            other
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_has_exact_50_unique_valid_materials() {
        let all = catalog_50();
        assert_eq!(all.len(), 50, "Catalog must contain exactly 50 real materials");

        let mut ids = HashSet::new();
        for m in &all {
            assert!(ids.insert(m.material_id.clone()), "Duplicate material_id: {}", m.material_id);
            assert!(m.n > 0.0 && m.n <= 1.0);
            assert!(m.tau_star_pa > 0.0);
            assert!(m.d1_pa_s > 0.0);
            assert!(m.b1m > 0.0 && m.b1s > 0.0);
            assert!(m.k_w_mk > 0.0 && m.cp_j_kgk > 0.0);
            assert!(m.modulus_mpa > 0.0 && m.yield_mpa > 0.0);
            assert!(m.density_g_cm3 > 0.5 && m.cost_cny_per_kg > 0.0);
            // Cross-WLF shear thinning sanity for polymers
            if m.category != "metal_ref" {
                let eta_low = cross_wlf_eta_50(m, m.melt_temp_c, 10.0);
                let eta_high = cross_wlf_eta_50(m, m.melt_temp_c, 5000.0);
                assert!(eta_low > eta_high, "Shear thinning failed for {}", m.material_id);
            }
            // Tait PVT compressibility sanity
            let v0 = tait_specific_vol_50(m, m.melt_temp_c, 0.0);
            let vp = tait_specific_vol_50(m, m.melt_temp_c, 60e6);
            assert!(vp < v0, "Tait compressibility failed for {}", m.material_id);
        }

        // Verify actions: list, get, recommend
        let listed = query_material_library("list", None, None, None, None, None, None).unwrap();
        assert_eq!(listed.total_catalog_count, 50);
        assert_eq!(listed.returned_count, 50);

        let gf = query_material_library("get", Some("PA66-GF30"), None, None, None, None, None).unwrap();
        assert_eq!(gf.material.as_ref().unwrap().material_id, "pa66_gf30");
        assert!(gf.material.as_ref().unwrap().shrink_trans_pct > gf.material.as_ref().unwrap().shrink_flow_pct);

        let rec = query_material_library("recommend", None, None, None, Some(60.0), Some(50.0), Some("mold")).unwrap();
        assert!(rec.returned_count >= 5);
        assert!(rec.materials.iter().all(|m| m.yield_mpa >= 60.0 && m.cost_cny_per_kg <= 50.0 && m.recommended_process == "mold"));
    }
}
