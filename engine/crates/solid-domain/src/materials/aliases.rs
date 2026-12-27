use super::*;
fn normalize_key(s: &str) -> String {
    s.trim()
        .to_ascii_lowercase()
        .replace(['-', '/', ' ', '+'], "_")
        .replace("__", "_")
}

/// Lookup any of the 50 catalog materials by canonical ID or common engineering alias.
pub fn lookup_material_50(id: &str) -> Option<MaterialEntry50> {
    let key = normalize_key(id);
    if key.is_empty() {
        return None;
    }
    let canonical = match key.as_str() {
        "abs_gp" | "abs_general" => "abs",
        "pc_abs_pc345k" | "pc345k" | "pc_345k" | "wonderloy" | "pcabs" => "pc_abs",
        "pa66_30gf" | "pa66gf30" | "nylon66_gf30" => "pa66_gf30",
        "pp_20gf" | "ppgf20" => "pp_gf20",
        "pbt_30gf" | "pbtgf30" => "pbt_gf30",
        "pps_40gf" | "ppsgf40" => "pps_gf40",
        "pom" | "delrin" | "acetal" => "pom_h",
        "tpu" | "tpu95a" => "tpu_95a",
        "pvc" | "upvc" => "pvc_u",
        "pet_cf" => "pet_cf15",
        "petgcf" => "petg_cf",
        "pa12cf" => "pa12_cf",
        "paht_cf" => "pa_cf15",
        "pa12gf" | "sls_pa12_gf" => "pa12_gf",
        "sls_pa12" => "pa12",
        "pla_p" | "pla_" => "pla_plus",
        "silicone" | "lsr" | "silicone40a" => "silicone_40a",
        "6061" | "6061_t6" | "al6061" | "al_6061" | "al_6061_t6" | "al6061_t6" => "al_6061_t6_ref",
        "7075" | "7075_t6" | "al7075" | "al_7075" | "al_7075_t6" | "al7075_t6" => "al_7075_t6_ref",
        "standard_sla" | "sla" => "sla_standard",
        "tough_2000" | "tough2000" => "sla_tough_2000",
        "abs_like" => "sla_abs_like",
        "high_temp" => "sla_high_temp",
        "rigid_4k" | "rigid4k" => "sla_rigid_4k",
        "flexible_80a" => "sla_flexible_80a",
        "elastic_50a" => "sla_elastic_50a",
        "ceramic_filled" | "ceramic" => "sla_ceramic_filled",
        "bio_compatible" | "biocompatible" => "sla_biocompatible",
        "castable_wax" => "sla_castable_wax",
        "clear_optical" => "sla_clear_optical",
        "esd_safe" | "esd" => "sla_esd_safe",
        other => other,
    };
    let grade = crate::resins::try_resin_index(id).map(|i| crate::resins::RESIN_CATALOG_50[i].id);
    entry_for(grade.unwrap_or(canonical)).or_else(|| {
        catalog_50().into_iter().find(|m| {
            normalize_key(&m.grade_code) == key || m.display_name_zh.to_ascii_lowercase() == key
        })
    })
}
