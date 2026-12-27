//! Family-level thermal coefficients and supplemental manufacturing records.
//! Grade-specific values live in resins and reference. These two projections
//! share one lookup, including when a caller supplies an older family ID.
use super::{Curve, MaterialEntry50};

pub(super) const FAMILIES: [&str; 50] = [
    "abs",
    "pc",
    "pc_abs",
    "pa6",
    "pa66",
    "pa66_gf30",
    "pa12",
    "pom_h",
    "pom_c",
    "pp",
    "pp_gf20",
    "pbt",
    "pbt_gf30",
    "petg",
    "pmma",
    "asa",
    "psu",
    "ppsu",
    "pei",
    "peek",
    "lcp",
    "tpu_95a",
    "tpe",
    "hdpe",
    "ldpe",
    "ps",
    "hips",
    "san",
    "pvc_u",
    "ppo",
    "pps_gf40",
    "pla",
    "pla_plus",
    "petg_cf",
    "pa12_cf",
    "sla_standard",
    "sla_tough_2000",
    "sla_abs_like",
    "sla_high_temp",
    "sla_rigid_4k",
    "sla_flexible_80a",
    "sla_elastic_50a",
    "sla_ceramic_filled",
    "sla_biocompatible",
    "sla_castable_wax",
    "sla_clear_optical",
    "sla_esd_safe",
    "silicone_40a",
    "al_6061_t6_ref",
    "al_7075_t6_ref",
];

pub(super) fn grade_id(family: &str) -> &str {
    match family {
        "abs" => "abs_pa757",
        "pc" => "pc_2407",
        "pa6" => "pa6_natural",
        "pa66" => "pa66_natural",
        "pom_h" => "pom_500p",
        "pom_c" => "pom_copo",
        "pp" => "pp_homo",
        "pbt" => "pbt_unfilled",
        "petg" => "petg_inj",
        "pmma" => "pmma_opt",
        "asa" => "asa_uv",
        "psu" => "psu_u1700",
        "pei" => "pei_1000",
        "peek" => "peek_450g",
        "lcp" => "lcp_gf30",
        "tpe" => "tpe_65a",
        "hdpe" => "hdpe_inj",
        "hips" => "hips_475",
        "san" => "san_as",
        "ppo" => "ppo_mppe",
        other => other,
    }
}

// Arguments are Cross-WLF [n, tau*, D1, D2, A1, A2], Tait
// [b1m, b2m, b5, b1s, b2s], and heat capacity in J/(kg K).
#[rustfmt::skip]
pub(super) fn curve(family:&str)->Option<Curve>{
    Some(match family{
        "pc"=> Curve::screening([0.215, 195000.0, 1800000000000.0, 417.15, 26.8, 51.6], [0.00086, 5.5e-07, 423.15, 0.000832, 2.1e-07], 1680.0),
        "pa6"=> Curve::screening([0.26, 65000.0, 120000000000.0, 323.15, 23.5, 51.6], [0.00095, 6.4e-07, 488.15, 0.000878, 3.1e-07], 2250.0),
        "pa66"=> Curve::screening([0.245, 72000.0, 85000000000.0, 333.15, 23.0, 51.6], [0.000945, 6.2e-07, 528.15, 0.000875, 2.9e-07], 2300.0),
        "pa12"=> Curve::screening([0.28, 58000.0, 210000000000.0, 318.15, 23.8, 51.6], [0.00105, 6.6e-07, 450.15, 0.000985, 3e-07], 2150.0),
        "pom_h"=> Curve::screening([0.34, 115000.0, 360000000000.0, 328.15, 24.5, 51.6], [0.000775, 5.1e-07, 448.15, 0.000705, 2.5e-07], 2050.0),
        "pom_c"=> Curve::screening([0.33, 108000.0, 310000000000.0, 326.15, 24.0, 51.6], [0.000782, 5e-07, 439.15, 0.00071, 2.4e-07], 2020.0),
        "pp"=> Curve::screening([0.27, 28000.0, 92000000000.0, 263.15, 21.5, 51.6], [0.001265, 8.9e-07, 433.15, 0.001105, 4.1e-07], 2450.0),
        "pp_gf20"=> Curve::screening([0.295, 36000.0, 210000000000.0, 268.15, 22.8, 51.6], [0.001085, 6.8e-07, 436.15, 0.000965, 3.2e-07], 2050.0),
        "pbt"=> Curve::screening([0.255, 76000.0, 140000000000.0, 318.15, 23.6, 51.6], [0.000835, 5.4e-07, 496.15, 0.000768, 2.6e-07], 1750.0),
        "pbt_gf30"=> Curve::screening([0.305, 92000.0, 390000000000.0, 323.15, 24.5, 51.6], [0.000695, 4.3e-07, 498.15, 0.000654, 1.9e-07], 1520.0),
        "petg"=> Curve::screening([0.265, 52000.0, 620000000000.0, 353.15, 26.2, 51.6], [0.000815, 4.9e-07, 358.15, 0.000788, 2.2e-07], 1650.0),
        "pmma"=> Curve::screening([0.23, 85000.0, 2400000000000.0, 378.15, 28.4, 51.6], [0.000882, 5.1e-07, 383.15, 0.000842, 2.1e-07], 1720.0),
        "asa"=> Curve::screening([0.29, 45000.0, 540000000000.0, 375.15, 27.1, 51.6], [0.000958, 5.5e-07, 378.15, 0.000936, 2.3e-07], 1820.0),
        "psu"=> Curve::screening([0.235, 210000.0, 3200000000000.0, 460.15, 27.6, 51.6], [0.00084, 4.9e-07, 463.15, 0.000806, 2e-07], 1550.0),
        "ppsu"=> Curve::screening([0.24, 235000.0, 4100000000000.0, 493.15, 28.0, 51.6], [0.000805, 4.7e-07, 495.15, 0.000775, 1.9e-07], 1520.0),
        "pei"=> Curve::screening([0.225, 260000.0, 5800000000000.0, 490.15, 28.5, 51.6], [0.000812, 4.6e-07, 492.15, 0.000782, 1.8e-07], 1600.0),
        "peek"=> Curve::screening([0.285, 290000.0, 6500000000000.0, 416.15, 26.4, 51.6], [0.000828, 5.2e-07, 616.15, 0.000765, 2.1e-07], 1780.0),
        "lcp"=> Curve::screening([0.36, 45000.0, 180000000000.0, 395.15, 22.0, 51.6], [0.00067, 3.8e-07, 553.15, 0.000622, 1.5e-07], 1450.0),
        "tpu_95a"=> Curve::screening([0.32, 62000.0, 320000000000.0, 293.15, 24.0, 51.6], [0.00088, 6.1e-07, 458.15, 0.00083, 3.1e-07], 1950.0),
        "tpe"=> Curve::screening([0.285, 31000.0, 150000000000.0, 258.15, 22.0, 51.6], [0.00112, 7.2e-07, 393.15, 0.00105, 3.8e-07], 2100.0),
        "hdpe"=> Curve::screening([0.31, 24000.0, 110000000000.0, 248.15, 20.5, 51.6], [0.001255, 8.8e-07, 404.15, 0.001048, 4.3e-07], 2550.0),
        "ldpe"=> Curve::screening([0.29, 18500.0, 68000000000.0, 238.15, 19.8, 51.6], [0.001285, 9.1e-07, 383.15, 0.001085, 4.6e-07], 2600.0),
        "ps"=> Curve::screening([0.25, 35000.0, 750000000000.0, 373.15, 26.8, 51.6], [0.00099, 5.6e-07, 375.15, 0.000955, 2.2e-07], 1750.0),
        "hips"=> Curve::screening([0.265, 33000.0, 620000000000.0, 368.15, 26.5, 51.6], [0.000995, 5.7e-07, 372.15, 0.000962, 2.3e-07], 1780.0),
        "san"=> Curve::screening([0.255, 44000.0, 890000000000.0, 379.15, 27.2, 51.6], [0.00096, 5.4e-07, 381.15, 0.00093, 2.1e-07], 1760.0),
        "pvc_u"=> Curve::screening([0.29, 95000.0, 2800000000000.0, 355.15, 26.0, 51.6], [0.000745, 4.2e-07, 358.15, 0.00072, 1.9e-07], 1480.0),
        "ppo"=> Curve::screening([0.255, 82000.0, 1900000000000.0, 415.15, 27.5, 51.6], [0.000948, 5.2e-07, 420.15, 0.000918, 2e-07], 1680.0),
        "pps_gf40"=> Curve::screening([0.32, 125000.0, 520000000000.0, 363.15, 24.8, 51.6], [0.000642, 3.8e-07, 558.15, 0.000602, 1.6e-07], 1380.0),
        "pla"=> Curve::screening([0.28, 48000.0, 550000000000.0, 333.15, 25.0, 51.6], [0.00083, 5e-07, 335.15, 0.000805, 2.1e-07], 1800.0),
        "pla_plus"=> Curve::screening([0.285, 51000.0, 610000000000.0, 335.15, 25.2, 51.6], [0.000835, 5.1e-07, 338.15, 0.000808, 2.1e-07], 1820.0),
        "petg_cf"=> Curve::screening([0.3, 66000.0, 780000000000.0, 355.15, 26.0, 51.6], [0.00079, 4.4e-07, 358.15, 0.000768, 1.9e-07], 1620.0),
        "pa12_cf"=> Curve::screening([0.315, 84000.0, 490000000000.0, 323.15, 24.4, 51.6], [0.00091, 5.1e-07, 455.15, 0.000865, 2.3e-07], 1900.0),
        "sla_standard"=> Curve::screening([0.42, 12000.0, 850000000.0, 300.15, 16.0, 51.6], [0.000865, 3.8e-07, 338.15, 0.000845, 2e-07], 1600.0),
        "sla_tough_2000"=> Curve::screening([0.41, 14500.0, 1100000000.0, 302.15, 16.5, 51.6], [0.000872, 4e-07, 333.15, 0.000852, 2.1e-07], 1650.0),
        "sla_abs_like"=> Curve::screening([0.415, 13200.0, 960000000.0, 300.15, 16.2, 51.6], [0.000868, 3.9e-07, 335.15, 0.000848, 2e-07], 1620.0),
        "sla_high_temp"=> Curve::screening([0.43, 16000.0, 1300000000.0, 310.15, 17.0, 51.6], [0.000842, 3.5e-07, 395.15, 0.000824, 1.8e-07], 1520.0),
        "sla_rigid_4k"=> Curve::screening([0.44, 19000.0, 1800000000.0, 308.15, 17.4, 51.6], [0.000795, 3.2e-07, 365.15, 0.00078, 1.6e-07], 1460.0),
        "sla_flexible_80a"=> Curve::screening([0.39, 11000.0, 920000000.0, 293.15, 15.5, 51.6], [0.000905, 4.6e-07, 305.15, 0.000882, 2.5e-07], 1780.0),
        "sla_elastic_50a"=> Curve::screening([0.38, 9500.0, 780000000.0, 290.15, 15.0, 51.6], [0.000918, 4.9e-07, 298.15, 0.000895, 2.7e-07], 1820.0),
        "sla_ceramic_filled"=> Curve::screening([0.45, 22000.0, 2500000000.0, 315.15, 18.0, 51.6], [0.00064, 2.8e-07, 410.15, 0.000628, 1.4e-07], 1250.0),
        "sla_biocompatible"=> Curve::screening([0.415, 13800.0, 1000000000.0, 303.15, 16.4, 51.6], [0.00086, 3.8e-07, 345.15, 0.000842, 2e-07], 1600.0),
        "sla_castable_wax"=> Curve::screening([0.4, 10500.0, 720000000.0, 298.15, 15.8, 51.6], [0.00091, 4.4e-07, 328.15, 0.000886, 2.3e-07], 1750.0),
        "sla_clear_optical"=> Curve::screening([0.415, 13000.0, 920000000.0, 302.15, 16.2, 51.6], [0.000865, 3.9e-07, 340.15, 0.000845, 2e-07], 1610.0),
        "sla_esd_safe"=> Curve::screening([0.425, 15200.0, 1200000000.0, 304.15, 16.8, 51.6], [0.00085, 3.7e-07, 348.15, 0.000832, 1.9e-07], 1580.0),
        "silicone_40a"=> Curve::screening([0.35, 16000.0, 2800000000.0, 293.15, 14.5, 51.6], [0.0009, 6.8e-07, 453.15, 0.000875, 4.1e-07], 1450.0),
        "al_6061_t6_ref"=> Curve::screening([1.0, 1000000000.0, 100000000000000.0, 933.15, 10.0, 51.6], [0.00037, 2.4e-08, 933.15, 0.00037, 2.3e-08], 896.0),
        "al_7075_t6_ref"=> Curve::screening([1.0, 1000000000.0, 100000000000000.0, 908.15, 10.0, 51.6], [0.000356, 2.3e-08, 908.15, 0.000356, 2.3e-08], 960.0),
        _ => return None,
    })
}

pub(super) fn supplemental(family: &str) -> Option<MaterialEntry50> {
    let mut e = MaterialEntry50 {
        material_id: family.into(),
        ..Default::default()
    };
    match family {
        "pa12" => {
            e.grade_code = "Evonik Vestamid L1940".into();
            e.display_name_zh = "PA12 长碳链低吸湿尼龙".into();
            e.category = "engineering".into();
            e.recommended_process = "mold".into();
            e.summary_zh = "极低吸湿率、耐化学腐蚀与低温冲击，尺寸精度高".into();
            e.k_w_mk = 0.23;
            e.melt_temp_c = 235.0;
            e.mold_temp_c = 65.0;
            e.eject_temp_c = 95.0;
            e.shrink_flow_pct = 1.1;
            e.shrink_trans_pct = 1.25;
            e.modulus_mpa = 1550.0;
            e.yield_mpa = 48.0;
            e.cte_ppm_k = 105.0;
            e.density_g_cm3 = 1.01;
            e.cost_cny_per_kg = 78.0;
        }
        "pp_gf20" => {
            e.grade_code = "SABIC Stamax 20YM240".into();
            e.display_name_zh = "PP+20%GF 玻纤增强聚丙烯".into();
            e.category = "engineering".into();
            e.recommended_process = "mold".into();
            e.summary_zh = "低成本结构支架/电池托盘材料，刚度较纯PP大幅提升，注意玻纤翘曲".into();
            e.k_w_mk = 0.24;
            e.melt_temp_c = 235.0;
            e.mold_temp_c = 55.0;
            e.eject_temp_c = 88.0;
            e.shrink_flow_pct = 0.45;
            e.shrink_trans_pct = 1.05;
            e.modulus_mpa = 4600.0;
            e.yield_mpa = 76.0;
            e.cte_ppm_k = 42.0;
            e.density_g_cm3 = 1.04;
            e.cost_cny_per_kg = 18.0;
        }
        "ppsu" => {
            e.grade_code = "Solvay Radel R-5000".into();
            e.display_name_zh = "PPSU 聚苯砜超高抗冲耐蒸汽级".into();
            e.category = "high_temp".into();
            e.recommended_process = "mold".into();
            e.summary_zh = "超高韧性耐反复高压灭菌，耐化学性优于 PSU，医疗与航空件核心材料".into();
            e.k_w_mk = 0.34;
            e.melt_temp_c = 375.0;
            e.mold_temp_c = 145.0;
            e.eject_temp_c = 180.0;
            e.shrink_flow_pct = 0.65;
            e.shrink_trans_pct = 0.72;
            e.modulus_mpa = 2350.0;
            e.yield_mpa = 72.0;
            e.cte_ppm_k = 55.0;
            e.density_g_cm3 = 1.29;
            e.cost_cny_per_kg = 210.0;
        }
        "ldpe" => {
            e.grade_code = "Dow LDPE 722".into();
            e.display_name_zh = "LDPE 低密度聚乙烯 (柔性盖帽级)".into();
            e.category = "commodity".into();
            e.recommended_process = "mold".into();
            e.summary_zh = "柔韧防漏易脱模，适合防尘塞、软管接头与低成本保护盖".into();
            e.k_w_mk = 0.33;
            e.melt_temp_c = 195.0;
            e.mold_temp_c = 28.0;
            e.eject_temp_c = 58.0;
            e.shrink_flow_pct = 1.75;
            e.shrink_trans_pct = 2.1;
            e.modulus_mpa = 260.0;
            e.yield_mpa = 13.0;
            e.cte_ppm_k = 175.0;
            e.density_g_cm3 = 0.922;
            e.cost_cny_per_kg = 11.2;
        }
        "ps" => {
            e.grade_code = "CHIMEI PG-33 GPPS".into();
            e.display_name_zh = "PS 通用透明聚苯乙烯".into();
            e.category = "commodity".into();
            e.recommended_process = "mold".into();
            e.summary_zh =
                "高刚度透明低收缩、成本极低，但脆性较高，适合光学检验盒与低载罩壳".into();
            e.k_w_mk = 0.14;
            e.melt_temp_c = 210.0;
            e.mold_temp_c = 45.0;
            e.eject_temp_c = 76.0;
            e.shrink_flow_pct = 0.42;
            e.shrink_trans_pct = 0.46;
            e.modulus_mpa = 3200.0;
            e.yield_mpa = 48.0;
            e.cte_ppm_k = 78.0;
            e.density_g_cm3 = 1.05;
            e.cost_cny_per_kg = 11.8;
        }
        "pvc_u" => {
            e.grade_code = "Shin-Etsu Rigid uPVC".into();
            e.display_name_zh = "PVC-U 硬质阻燃聚氯乙烯".into();
            e.category = "commodity".into();
            e.recommended_process = "mold".into();
            e.summary_zh = "低成本阻燃耐酸碱，模具需防腐蚀(S136)且控温防 HCl 分解".into();
            e.k_w_mk = 0.16;
            e.melt_temp_c = 190.0;
            e.mold_temp_c = 40.0;
            e.eject_temp_c = 68.0;
            e.shrink_flow_pct = 0.38;
            e.shrink_trans_pct = 0.45;
            e.modulus_mpa = 3000.0;
            e.yield_mpa = 52.0;
            e.cte_ppm_k = 68.0;
            e.density_g_cm3 = 1.4;
            e.cost_cny_per_kg = 9.8;
        }
        "pla" => {
            e.grade_code = "NatureWorks Ingeo 4043D".into();
            e.display_name_zh = "PLA 聚乳酸快速原型耗材 (FDM)".into();
            e.category = "fdm".into();
            e.recommended_process = "fdm".into();
            e.summary_zh =
                "极低翘曲、易打印、高刚度低耐温(HDT 55°C)，适合外观评审与快速手板".into();
            e.k_w_mk = 0.13;
            e.melt_temp_c = 210.0;
            e.mold_temp_c = 55.0;
            e.eject_temp_c = 52.0;
            e.shrink_flow_pct = 0.25;
            e.shrink_trans_pct = 0.3;
            e.modulus_mpa = 3400.0;
            e.yield_mpa = 58.0;
            e.cte_ppm_k = 68.0;
            e.density_g_cm3 = 1.24;
            e.cost_cny_per_kg = 85.0;
        }
        "pla_plus" => {
            e.grade_code = "eSUN PLA+ Toughened".into();
            e.display_name_zh = "PLA+ 增韧聚乳酸手板料 (FDM)".into();
            e.category = "fdm".into();
            e.recommended_process = "fdm".into();
            e.summary_zh = "比普通 PLA 抗冲翻倍、表面细腻，适合快速功能治具与小批组装验证".into();
            e.k_w_mk = 0.14;
            e.melt_temp_c = 215.0;
            e.mold_temp_c = 60.0;
            e.eject_temp_c = 55.0;
            e.shrink_flow_pct = 0.28;
            e.shrink_trans_pct = 0.33;
            e.modulus_mpa = 2950.0;
            e.yield_mpa = 54.0;
            e.cte_ppm_k = 72.0;
        }
        "petg_cf" => {
            e.grade_code = "Bambu PETG-CF 15%".into();
            e.display_name_zh = "PETG-CF 15%短碳纤工程耗材 (FDM)".into();
            e.category = "fdm".into();
            e.recommended_process = "fdm".into();
            e.summary_zh = "碳纤抑翘曲、哑光无层纹、耐温 75°C，小批量免模具机器人连杆主力料".into();
            e.k_w_mk = 0.28;
            e.melt_temp_c = 255.0;
            e.mold_temp_c = 70.0;
            e.eject_temp_c = 72.0;
            e.shrink_flow_pct = 0.18;
            e.shrink_trans_pct = 0.38;
            e.modulus_mpa = 4200.0;
            e.yield_mpa = 55.0;
            e.cte_ppm_k = 38.0;
        }
        "pa12_cf" => {
            e.grade_code = "PA12-CF15".into();
            e.display_name_zh = "PA12-CF 碳纤增强尼龙 (FDM)".into();
            e.category = "fdm".into();
            e.recommended_process = "fdm".into();
            e.summary_zh = "碳纤尼龙打印耗材 · 工程估算".into();
            e.k_w_mk = 0.35;
            e.melt_temp_c = 285.;
            e.mold_temp_c = 90.;
            e.eject_temp_c = 105.;
            e.shrink_flow_pct = 0.20;
            e.shrink_trans_pct = 0.55;
            e.modulus_mpa = 6800.;
            e.yield_mpa = 96.;
            e.cte_ppm_k = 32.;
        }
        "sla_standard" => {
            e.grade_code = "Formlabs Standard Grey".into();
            e.display_name_zh = "Standard SLA 标准高精度光敏树脂".into();
            e.category = "sla".into();
            e.recommended_process = "sla".into();
            e.summary_zh = "25–50µm 极细表面精度与细节表现，适合美学验证件与精密外壳手板".into();
            e.k_w_mk = 0.2;
            e.melt_temp_c = 32.0;
            e.mold_temp_c = 30.0;
            e.eject_temp_c = 45.0;
            e.shrink_flow_pct = 0.4;
            e.shrink_trans_pct = 0.42;
            e.modulus_mpa = 2700.0;
            e.yield_mpa = 61.0;
            e.cte_ppm_k = 78.0;
            e.density_g_cm3 = 1.18;
            e.cost_cny_per_kg = 280.0;
        }
        "sla_abs_like" => {
            e.grade_code = "Somos EvoLVe 128".into();
            e.display_name_zh = "ABS-Like 工业大尺寸仿ABS树脂".into();
            e.category = "sla".into();
            e.recommended_process = "sla".into();
            e.summary_zh = "工业大槽 SLA 主力料，性价比高、低翘曲，适合大件外壳小批交付".into();
            e.k_w_mk = 0.19;
            e.melt_temp_c = 30.0;
            e.mold_temp_c = 28.0;
            e.eject_temp_c = 44.0;
            e.shrink_flow_pct = 0.42;
            e.shrink_trans_pct = 0.45;
            e.modulus_mpa = 2600.0;
            e.yield_mpa = 54.0;
            e.cte_ppm_k = 82.0;
            e.density_g_cm3 = 1.17;
            e.cost_cny_per_kg = 220.0;
        }
        "sla_rigid_4k" => {
            e.grade_code = "Formlabs Rigid 4000".into();
            e.display_name_zh = "Rigid 4K 玻纤填充高刚度光敏树脂".into();
            e.category = "sla".into();
            e.recommended_process = "sla".into();
            e.summary_zh =
                "玻璃填充带来 4.1GPa 高模量与极低蠕变，适合精密流体歧管与光学支架".into();
            e.k_w_mk = 0.27;
            e.melt_temp_c = 35.0;
            e.mold_temp_c = 32.0;
            e.eject_temp_c = 50.0;
            e.shrink_flow_pct = 0.25;
            e.shrink_trans_pct = 0.28;
            e.modulus_mpa = 4100.0;
            e.yield_mpa = 69.0;
            e.cte_ppm_k = 48.0;
            e.density_g_cm3 = 1.26;
            e.cost_cny_per_kg = 620.0;
        }
        "sla_flexible_80a" => {
            e.grade_code = "Formlabs Flexible 80A".into();
            e.display_name_zh = "Flexible 80A 仿橡胶韧性光敏树脂".into();
            e.category = "sla".into();
            e.recommended_process = "sla".into();
            e.summary_zh = "80A 邵氏硬度弹性体，适合密封圈、缓冲垫与软触手柄验证".into();
            e.k_w_mk = 0.18;
            e.melt_temp_c = 30.0;
            e.mold_temp_c = 28.0;
            e.eject_temp_c = 38.0;
            e.shrink_flow_pct = 0.6;
            e.shrink_trans_pct = 0.65;
            e.modulus_mpa = 18.0;
            e.yield_mpa = 8.9;
            e.cte_ppm_k = 140.0;
            e.density_g_cm3 = 1.12;
            e.cost_cny_per_kg = 580.0;
        }
        "sla_elastic_50a" => {
            e.grade_code = "Formlabs Elastic 50A".into();
            e.display_name_zh = "Elastic 50A 高弹性仿硅胶树脂".into();
            e.category = "sla".into();
            e.recommended_process = "sla".into();
            e.summary_zh = "50A 极软高回弹，适合柔性穿戴件、软体机器人气囊与减震波纹管".into();
            e.k_w_mk = 0.17;
            e.melt_temp_c = 30.0;
            e.mold_temp_c = 28.0;
            e.eject_temp_c = 36.0;
            e.shrink_flow_pct = 0.7;
            e.shrink_trans_pct = 0.75;
            e.modulus_mpa = 5.2;
            e.yield_mpa = 3.4;
            e.cte_ppm_k = 160.0;
            e.density_g_cm3 = 1.1;
            e.cost_cny_per_kg = 610.0;
        }
        "sla_ceramic_filled" => {
            e.grade_code = "Formlabs Ceramic-Filled".into();
            e.display_name_zh = "Ceramic-Filled 陶瓷填充耐热绝缘树脂".into();
            e.category = "sla".into();
            e.recommended_process = "sla".into();
            e.summary_zh = "高刚度类石质表面、耐高温与优异介电性能，适合微流控与耐热绝缘件".into();
            e.k_w_mk = 0.65;
            e.melt_temp_c = 35.0;
            e.mold_temp_c = 32.0;
            e.eject_temp_c = 55.0;
            e.shrink_flow_pct = 0.22;
            e.shrink_trans_pct = 0.25;
            e.modulus_mpa = 5200.0;
            e.yield_mpa = 62.0;
            e.cte_ppm_k = 36.0;
            e.density_g_cm3 = 1.58;
            e.cost_cny_per_kg = 720.0;
        }
        "sla_biocompatible" => {
            e.grade_code = "Formlabs BioMed Clear".into();
            e.display_name_zh = "Bio-Compatible ISO10993 生物相容树脂".into();
            e.category = "sla".into();
            e.recommended_process = "sla".into();
            e.summary_zh = "通过皮肤/黏膜长期接触认证、透明可灭菌，适合穿戴设备与医疗夹具".into();
            e.k_w_mk = 0.2;
            e.melt_temp_c = 32.0;
            e.mold_temp_c = 30.0;
            e.eject_temp_c = 46.0;
            e.shrink_flow_pct = 0.38;
            e.shrink_trans_pct = 0.4;
            e.modulus_mpa = 2400.0;
            e.yield_mpa = 52.0;
            e.cte_ppm_k = 76.0;
            e.density_g_cm3 = 1.18;
            e.cost_cny_per_kg = 860.0;
        }
        "sla_castable_wax" => {
            e.grade_code = "Formlabs Castable Wax 40".into();
            e.display_name_zh = "Castable Wax 40%含蜡失蜡铸造树脂".into();
            e.category = "sla".into();
            e.recommended_process = "sla".into();
            e.summary_zh = "40% 蜡含量、零灰分干净烧失，直接用于精密熔模铸造复杂金属件".into();
            e.k_w_mk = 0.18;
            e.melt_temp_c = 30.0;
            e.mold_temp_c = 28.0;
            e.eject_temp_c = 40.0;
            e.shrink_flow_pct = 0.45;
            e.shrink_trans_pct = 0.48;
            e.modulus_mpa = 1350.0;
            e.yield_mpa = 28.0;
            e.cte_ppm_k = 95.0;
            e.density_g_cm3 = 1.11;
            e.cost_cny_per_kg = 790.0;
        }
        "sla_clear_optical" => {
            e.grade_code = "Somos WaterClear Ultra".into();
            e.display_name_zh = "Clear Optical 水清高透光学树脂".into();
            e.category = "sla".into();
            e.recommended_process = "sla".into();
            e.summary_zh = "抛光罩油后达到光学级通透，适合流体可视化壳体、导光件与透明罩".into();
            e.k_w_mk = 0.2;
            e.melt_temp_c = 32.0;
            e.mold_temp_c = 30.0;
            e.eject_temp_c = 45.0;
            e.shrink_flow_pct = 0.38;
            e.shrink_trans_pct = 0.4;
            e.modulus_mpa = 2850.0;
            e.yield_mpa = 56.0;
            e.cte_ppm_k = 75.0;
            e.density_g_cm3 = 1.18;
            e.cost_cny_per_kg = 360.0;
        }
        "sla_esd_safe" => {
            e.grade_code = "Formlabs ESD 10^6 Ohm".into();
            e.display_name_zh = "ESD-Safe 防静电耗散光敏树脂".into();
            e.category = "sla".into();
            e.recommended_process = "sla".into();
            e.summary_zh =
                "表面电阻 10^6–10^9 Ω 防静电击穿，适合主板治具、传感器托盘与电子外壳".into();
            e.k_w_mk = 0.24;
            e.melt_temp_c = 33.0;
            e.mold_temp_c = 30.0;
            e.eject_temp_c = 46.0;
            e.shrink_flow_pct = 0.36;
            e.shrink_trans_pct = 0.38;
            e.modulus_mpa = 2650.0;
            e.yield_mpa = 51.0;
            e.cte_ppm_k = 72.0;
            e.density_g_cm3 = 1.2;
            e.cost_cny_per_kg = 640.0;
        }
        "silicone_40a" => {
            e.grade_code = "Wacker Elastosil LR 3003/40".into();
            e.display_name_zh = "Silicone-40A 液态硅胶 (LSR 真空复模/注塑)".into();
            e.category = "elastomer".into();
            e.recommended_process = "mold".into();
            e.summary_zh =
                "耐 -50°C~200°C、食品医疗级、超高拉伸与密封防水性能，适合密封圈与软指尖".into();
            e.k_w_mk = 0.23;
            e.melt_temp_c = 25.0;
            e.mold_temp_c = 175.0;
            e.eject_temp_c = 165.0;
            e.shrink_flow_pct = 2.2;
            e.shrink_trans_pct = 2.4;
            e.modulus_mpa = 2.8;
            e.yield_mpa = 8.5;
            e.cte_ppm_k = 260.0;
            e.density_g_cm3 = 1.13;
            e.cost_cny_per_kg = 115.0;
        }
        "al_6061_t6_ref" => {
            e.grade_code = "AA 6061-T6 (Ref)".into();
            e.display_name_zh = "6061-T6 铝合金 (CNC/导热参考对照)".into();
            e.category = "metal_ref".into();
            e.recommended_process = "cnc".into();
            e.summary_zh =
                "通用 CNC 结构件与导热底座对照基准：高导热 167 W/mK、屈服 276 MPa、零注塑缩水"
                    .into();
            e.k_w_mk = 167.0;
            e.melt_temp_c = 660.0;
            e.mold_temp_c = 25.0;
            e.eject_temp_c = 25.0;
            e.shrink_flow_pct = 0.0;
            e.shrink_trans_pct = 0.0;
            e.modulus_mpa = 68900.0;
            e.yield_mpa = 276.0;
            e.cte_ppm_k = 23.6;
            e.density_g_cm3 = 2.7;
            e.cost_cny_per_kg = 32.0;
        }
        "al_7075_t6_ref" => {
            e.grade_code = "AA 7075-T6 (Ref)".into();
            e.display_name_zh = "7075-T6 超硬铝合金 (铝模芯/航空参考对照)".into();
            e.category = "metal_ref".into();
            e.recommended_process = "cnc".into();
            e.summary_zh =
                "快速桥接铝模模仁与高载 CNC 基准：导热 130 W/mK（钢模 4.5 倍）、屈服 503 MPa"
                    .into();
            e.k_w_mk = 130.0;
            e.melt_temp_c = 635.0;
            e.mold_temp_c = 25.0;
            e.eject_temp_c = 25.0;
            e.shrink_flow_pct = 0.0;
            e.shrink_trans_pct = 0.0;
            e.modulus_mpa = 71700.0;
            e.yield_mpa = 503.0;
            e.cte_ppm_k = 23.4;
            e.density_g_cm3 = 2.81;
            e.cost_cny_per_kg = 48.0;
        }
        _ => return None,
    }
    Some(e)
}
