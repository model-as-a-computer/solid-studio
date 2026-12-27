//! Tool 46 (`ADR-19`): Complete 50-Material Engineering Plastics, Photopolymer Resins & Reference
//! Alloys Library with Cross-WLF rheology, 2-Domain Tait PVT, thermal, anisotropic shrinkage,
//! mechanical, and China-market pricing data.
//!
//! 100% pure-Rust, zero external files or network access required.

use solid_domain::{MaterialEntry50, MaterialLibraryResponse};

#[allow(clippy::too_many_arguments)]
fn mk(
    material_id: &str,
    grade_code: &str,
    display_name_zh: &str,
    category: &str,
    recommended_process: &str,
    summary_zh: &str,
    n: f64,
    tau_star_pa: f64,
    d1_pa_s: f64,
    t_star_k: f64,
    a1: f64,
    a2_k: f64,
    b1m: f64,
    b2m: f64,
    b5_k: f64,
    b1s: f64,
    b2s: f64,
    k_w_mk: f64,
    cp_j_kgk: f64,
    melt_temp_c: f64,
    mold_temp_c: f64,
    eject_temp_c: f64,
    shrink_flow_pct: f64,
    shrink_trans_pct: f64,
    modulus_mpa: f64,
    yield_mpa: f64,
    cte_ppm_k: f64,
    density_g_cm3: f64,
    cost_cny_per_kg: f64,
) -> MaterialEntry50 {
    MaterialEntry50 {
        material_id: material_id.to_string(),
        grade_code: grade_code.to_string(),
        display_name_zh: display_name_zh.to_string(),
        category: category.to_string(),
        recommended_process: recommended_process.to_string(),
        summary_zh: summary_zh.to_string(),
        n,
        tau_star_pa,
        d1_pa_s,
        t_star_k,
        a1,
        a2_k,
        b1m,
        b2m,
        b5_k,
        b1s,
        b2s,
        k_w_mk,
        cp_j_kgk,
        melt_temp_c,
        mold_temp_c,
        eject_temp_c,
        shrink_flow_pct,
        shrink_trans_pct,
        modulus_mpa,
        yield_mpa,
        cte_ppm_k,
        density_g_cm3,
        cost_cny_per_kg,
    }
}

/// Complete 50-material catalog covering thermoplastics, glass-filled composites, high-temp
/// polymers, elastomers, FDM filaments, SLA photopolymers, silicone LSR, and aluminum reference alloys.
pub fn catalog_50() -> Vec<MaterialEntry50> {
    vec![
        // 1..15: Standard & Engineering Thermoplastics
        mk(
            "abs", "CHIMEI PA-757", "ABS 通用高光泽级 (奇美 PA-757)", "commodity", "mold",
            "易成型、表面光泽好、成本低，适合消费电子与机器人外观件",
            0.295, 42_000.0, 4.8e11, 373.15, 27.0, 51.6,
            0.000972, 5.6e-7, 378.15, 0.000950, 2.3e-7,
            0.19, 1850.0, 225.0, 55.0, 82.0, 0.50, 0.55, 2250.0, 45.0, 88.0, 1.05, 16.5,
        ),
        mk(
            "pc", "Covestro Makrolon 2405", "PC 聚碳酸酯高透高冲级", "engineering", "mold",
            "极高抗冲击与光学透明性，尺寸稳定，需高模温防内应力开裂",
            0.215, 195_000.0, 1.8e12, 417.15, 26.8, 51.6,
            0.000860, 5.5e-7, 423.15, 0.000832, 2.1e-7,
            0.22, 1680.0, 290.0, 90.0, 120.0, 0.55, 0.60, 2400.0, 63.0, 68.0, 1.20, 29.0,
        ),
        mk(
            "pc_abs", "CHI-MEI PC-345K", "PC/ABS 合金 (奇美 WONDERLOY PC-345K)", "engineering", "mold",
            "高抗冲外观壳体首选，流动与韧性平衡极佳，缩水均匀",
            0.275, 38_500.0, 1.15e12, 383.15, 27.4, 51.6,
            0.000862, 5.8e-7, 398.15, 0.000825, 2.4e-7,
            0.21, 1750.0, 245.0, 70.0, 95.0, 0.55, 0.62, 2350.0, 56.0, 72.0, 1.16, 28.5,
        ),
        mk(
            "pa6", "BASF Ultramid B3S", "PA6 尼龙6 (韧性耐磨级)", "engineering", "mold",
            "高韧性、耐磨、耐油，适合齿轮/滑块/卡扣，吸湿后尺寸微胀",
            0.260, 65_000.0, 1.2e11, 323.15, 23.5, 51.6,
            0.000950, 6.4e-7, 488.15, 0.000878, 3.1e-7,
            0.25, 2250.0, 255.0, 80.0, 110.0, 1.25, 1.45, 2800.0, 78.0, 82.0, 1.13, 27.0,
        ),
        mk(
            "pa66", "DuPont Zytel 101L", "PA66 尼龙66 (高强通用级)", "engineering", "mold",
            "机械强度与耐热性优于 PA6，熔融粘度低、易充模但需防飞边",
            0.245, 72_000.0, 8.5e10, 333.15, 23.0, 51.6,
            0.000945, 6.2e-7, 528.15, 0.000875, 2.9e-7,
            0.26, 2300.0, 280.0, 85.0, 120.0, 1.35, 1.55, 3100.0, 84.0, 80.0, 1.14, 34.0,
        ),
        mk(
            "pa66_gf30", "BASF Ultramid A3WG6", "PA66+30%GF 玻纤增强尼龙", "engineering", "mold",
            "结构件/机械臂骨架首选，刚度翻倍，注意纤维取向引起的各向异性翘曲",
            0.310, 88_000.0, 4.2e11, 338.15, 24.2, 51.6,
            0.000772, 4.8e-7, 530.15, 0.000734, 2.1e-7,
            0.33, 1850.0, 290.0, 95.0, 135.0, 0.35, 0.95, 9200.0, 175.0, 28.0, 1.36, 42.0,
        ),
        mk(
            "pa12", "Evonik Vestamid L1940", "PA12 长碳链低吸湿尼龙", "engineering", "mold",
            "极低吸湿率、耐化学腐蚀与低温冲击，尺寸精度高",
            0.280, 58_000.0, 2.1e11, 318.15, 23.8, 51.6,
            0.001050, 6.6e-7, 450.15, 0.000985, 3.0e-7,
            0.23, 2150.0, 235.0, 65.0, 95.0, 1.10, 1.25, 1550.0, 48.0, 105.0, 1.01, 78.0,
        ),
        mk(
            "pom_h", "DuPont Delrin 500P", "POM-H 均聚甲醛 (赛钢高刚耐磨)", "engineering", "mold",
            "极低摩擦系数、抗疲劳弹片/齿轮首选，结晶收缩率高且严禁过热分解",
            0.340, 115_000.0, 3.6e11, 328.15, 24.5, 51.6,
            0.000775, 5.1e-7, 448.15, 0.000705, 2.5e-7,
            0.31, 2050.0, 210.0, 85.0, 115.0, 1.95, 2.15, 3100.0, 69.0, 110.0, 1.42, 26.0,
        ),
        mk(
            "pom_c", "Celanese Hostaform C9021", "POM-C 共聚甲醛 (热稳定赛钢)", "engineering", "mold",
            "加工窗口比均聚更宽、耐碱与热稳定性更优，适合精密齿轮与轴套",
            0.330, 108_000.0, 3.1e11, 326.15, 24.0, 51.6,
            0.000782, 5.0e-7, 439.15, 0.000710, 2.4e-7,
            0.30, 2020.0, 200.0, 80.0, 110.0, 1.85, 2.05, 2850.0, 64.0, 112.0, 1.41, 23.0,
        ),
        mk(
            "pp", "SABIC PP 575P", "PP 均聚聚丙烯 (轻质低成本)", "commodity", "mold",
            "密度最低(0.905)、耐化学、可做一体活页，但收缩率高易翘曲",
            0.270, 28_000.0, 9.2e10, 263.15, 21.5, 51.6,
            0.001265, 8.9e-7, 433.15, 0.001105, 4.1e-7,
            0.18, 2450.0, 215.0, 40.0, 75.0, 1.50, 1.70, 1550.0, 34.0, 130.0, 0.905, 10.5,
        ),
        mk(
            "pp_gf20", "SABIC Stamax 20YM240", "PP+20%GF 玻纤增强聚丙烯", "engineering", "mold",
            "低成本结构支架/电池托盘材料，刚度较纯PP大幅提升，注意玻纤翘曲",
            0.295, 36_000.0, 2.1e11, 268.15, 22.8, 51.6,
            0.001085, 6.8e-7, 436.15, 0.000965, 3.2e-7,
            0.24, 2050.0, 235.0, 55.0, 88.0, 0.45, 1.05, 4600.0, 76.0, 42.0, 1.04, 18.0,
        ),
        mk(
            "pbt", "BASF Ultradur B4520", "PBT 聚对苯二甲酸丁二醇酯", "engineering", "mold",
            "电绝缘极佳、低吸湿、成型周期短，适合电子接插件与传感器壳体",
            0.255, 76_000.0, 1.4e11, 318.15, 23.6, 51.6,
            0.000835, 5.4e-7, 496.15, 0.000768, 2.6e-7,
            0.25, 1750.0, 255.0, 70.0, 105.0, 1.55, 1.75, 2600.0, 58.0, 95.0, 1.31, 24.0,
        ),
        mk(
            "pbt_gf30", "BASF Ultradur B4300 G6", "PBT+30%GF 玻纤增强接插件级", "engineering", "mold",
            "高尺寸稳定、高耐电弧与耐热变形(HDT>205°C)，工业连接器标准料",
            0.305, 92_000.0, 3.9e11, 323.15, 24.5, 51.6,
            0.000695, 4.3e-7, 498.15, 0.000654, 1.9e-7,
            0.31, 1520.0, 265.0, 85.0, 125.0, 0.35, 0.92, 9500.0, 135.0, 30.0, 1.53, 31.0,
        ),
        mk(
            "petg", "Eastman Eastar GN071", "PETG 高透明抗化共聚酯", "commodity", "mold",
            "无定形低收缩、高透光、韧性好，兼顾注塑透明罩与工业级成型",
            0.265, 52_000.0, 6.2e11, 353.15, 26.2, 51.6,
            0.000815, 4.9e-7, 358.15, 0.000788, 2.2e-7,
            0.20, 1650.0, 245.0, 35.0, 65.0, 0.35, 0.42, 2100.0, 50.0, 68.0, 1.27, 21.0,
        ),
        mk(
            "pmma", "CHIMEI CM-205", "PMMA 亚克力光学透镜级", "commodity", "mold",
            "92% 透光率、耐候极佳、表面高硬，用于导光柱与光学窗口（易产生厚壁缩痕）",
            0.230, 85_000.0, 2.4e12, 378.15, 28.4, 51.6,
            0.000882, 5.1e-7, 383.15, 0.000842, 2.1e-7,
            0.19, 1720.0, 240.0, 70.0, 92.0, 0.42, 0.46, 3200.0, 72.0, 70.0, 1.19, 22.0,
        ),
        // 16..31: Weatherable, High-Temp, Elastomer & Industrial Thermoplastics
        mk(
            "asa", "INEOS Luran S 777K", "ASA 耐候抗紫外外观工程塑料", "engineering", "mold",
            "类 ABS 加工性但具备户外抗 UV 不黄变能力，适合户外无人机与巡检机身",
            0.290, 45_000.0, 5.4e11, 375.15, 27.1, 51.6,
            0.000958, 5.5e-7, 378.15, 0.000936, 2.3e-7,
            0.18, 1820.0, 240.0, 60.0, 85.0, 0.50, 0.56, 2150.0, 46.0, 92.0, 1.07, 25.0,
        ),
        mk(
            "psu", "Solvay Udel P-1700", "PSU 聚砜高温耐水解级", "high_temp", "mold",
            "连续使用温度 160°C、可高温蒸汽灭菌、透明琥珀色，适合医疗与流体阀体",
            0.235, 210_000.0, 3.2e12, 460.15, 27.6, 51.6,
            0.000840, 4.9e-7, 463.15, 0.000806, 2.0e-7,
            0.26, 1550.0, 355.0, 135.0, 165.0, 0.65, 0.70, 2550.0, 70.0, 56.0, 1.24, 145.0,
        ),
        mk(
            "ppsu", "Solvay Radel R-5000", "PPSU 聚苯砜超高抗冲耐蒸汽级", "high_temp", "mold",
            "超高韧性耐反复高压灭菌，耐化学性优于 PSU，医疗与航空件核心材料",
            0.240, 235_000.0, 4.1e12, 493.15, 28.0, 51.6,
            0.000805, 4.7e-7, 495.15, 0.000775, 1.9e-7,
            0.34, 1520.0, 375.0, 145.0, 180.0, 0.65, 0.72, 2350.0, 72.0, 55.0, 1.29, 210.0,
        ),
        mk(
            "pei", "SABIC Ultem 1000", "PEI 聚醚酰亚胺 (航空阻燃高强级)", "high_temp", "mold",
            "UL94 V-0 本征阻燃、高刚度低发烟、HDT 200°C，适合航空电子与精密夹具",
            0.225, 260_000.0, 5.8e12, 490.15, 28.5, 51.6,
            0.000812, 4.6e-7, 492.15, 0.000782, 1.8e-7,
            0.22, 1600.0, 370.0, 145.0, 185.0, 0.55, 0.60, 3300.0, 105.0, 52.0, 1.27, 240.0,
        ),
        mk(
            "peek", "Victrex 450G", "PEEK 聚醚醚酮 (特种尖端工程塑料)", "high_temp", "mold",
            "260°C 长期耐温、超高比强度耐磨自润滑，航空/半导体/医疗顶配塑料",
            0.285, 290_000.0, 6.5e12, 416.15, 26.4, 51.6,
            0.000828, 5.2e-7, 616.15, 0.000765, 2.1e-7,
            0.28, 1780.0, 390.0, 180.0, 215.0, 1.15, 1.35, 3850.0, 100.0, 47.0, 1.30, 680.0,
        ),
        mk(
            "lcp", "Celanese Vectra A130", "LCP 液晶聚合物 (超薄壁微成型级)", "high_temp", "mold",
            "极低粘度可充 0.2mm 超薄壁、近零流动向收缩、耐回流焊(280°C)，高速连接器必选",
            0.360, 45_000.0, 1.8e11, 395.15, 22.0, 51.6,
            0.000670, 3.8e-7, 553.15, 0.000622, 1.5e-7,
            0.40, 1450.0, 315.0, 100.0, 155.0, 0.08, 0.52, 15_500.0, 165.0, 12.0, 1.61, 185.0,
        ),
        mk(
            "tpu_95a", "Covestro Desmopan 9395A", "TPU-95A 热塑性聚氨酯弹性体", "elastomer", "mold",
            "高耐磨防滑抗撕裂弹性体，适合防撞包胶、电缆护套与履带/脚垫",
            0.320, 62_000.0, 3.2e11, 293.15, 24.0, 51.6,
            0.000880, 6.1e-7, 458.15, 0.000830, 3.1e-7,
            0.20, 1950.0, 205.0, 35.0, 55.0, 0.85, 0.95, 65.0, 18.0, 150.0, 1.21, 38.0,
        ),
        mk(
            "tpe", "Kraton G1650 SEBS 70A", "TPE 热塑性弹性体 (软触包胶级)", "elastomer", "mold",
            "柔软亲肤触感、可与 PP/ABS 二次注塑包胶，适合握柄与减震缓冲垫",
            0.285, 31_000.0, 1.5e11, 258.15, 22.0, 51.6,
            0.001120, 7.2e-7, 393.15, 0.001050, 3.8e-7,
            0.17, 2100.0, 195.0, 30.0, 48.0, 1.15, 1.30, 18.0, 9.5, 165.0, 0.96, 32.0,
        ),
        mk(
            "hdpe", "ExxonMobil HD 6706", "HDPE 高密度聚乙烯 (高耐化高韧)", "commodity", "mold",
            "耐酸碱防潮抗低温脆裂，但结晶收缩大(2.0%+)需强化均匀冷却",
            0.310, 24_000.0, 1.1e11, 248.15, 20.5, 51.6,
            0.001255, 8.8e-7, 404.15, 0.001048, 4.3e-7,
            0.44, 2550.0, 215.0, 35.0, 68.0, 1.85, 2.25, 1100.0, 26.0, 145.0, 0.955, 10.0,
        ),
        mk(
            "ldpe", "Dow LDPE 722", "LDPE 低密度聚乙烯 (柔性盖帽级)", "commodity", "mold",
            "柔韧防漏易脱模，适合防尘塞、软管接头与低成本保护盖",
            0.290, 18_500.0, 6.8e10, 238.15, 19.8, 51.6,
            0.001285, 9.1e-7, 383.15, 0.001085, 4.6e-7,
            0.33, 2600.0, 195.0, 28.0, 58.0, 1.75, 2.10, 260.0, 13.0, 175.0, 0.922, 11.2,
        ),
        mk(
            "ps", "CHIMEI PG-33 GPPS", "PS 通用透明聚苯乙烯", "commodity", "mold",
            "高刚度透明低收缩、成本极低，但脆性较高，适合光学检验盒与低载罩壳",
            0.250, 35_000.0, 7.5e11, 373.15, 26.8, 51.6,
            0.000990, 5.6e-7, 375.15, 0.000955, 2.2e-7,
            0.14, 1750.0, 210.0, 45.0, 76.0, 0.42, 0.46, 3200.0, 48.0, 78.0, 1.05, 11.8,
        ),
        mk(
            "hips", "CHIMEI PH-88", "HIPS 高抗冲聚苯乙烯", "commodity", "mold",
            "比 GPPS 韧性大幅增强、极低翘曲且易喷涂丝印，适合低成本内部支架",
            0.265, 33_000.0, 6.2e11, 368.15, 26.5, 51.6,
            0.000995, 5.7e-7, 372.15, 0.000962, 2.3e-7,
            0.15, 1780.0, 215.0, 48.0, 78.0, 0.45, 0.50, 2100.0, 32.0, 88.0, 1.04, 13.0,
        ),
        mk(
            "san", "CHIMEI PN-117C", "SAN (AS) 苯乙烯-丙烯腈透明级", "commodity", "mold",
            "耐化学与表面硬度优于 PS，低收缩高尺寸稳定，用于水箱视窗与仪表罩",
            0.255, 44_000.0, 8.9e11, 379.15, 27.2, 51.6,
            0.000960, 5.4e-7, 381.15, 0.000930, 2.1e-7,
            0.16, 1760.0, 230.0, 55.0, 84.0, 0.42, 0.48, 3500.0, 65.0, 70.0, 1.08, 15.8,
        ),
        mk(
            "pvc_u", "Shin-Etsu Rigid uPVC", "PVC-U 硬质阻燃聚氯乙烯", "commodity", "mold",
            "低成本阻燃耐酸碱，模具需防腐蚀(S136)且控温防 HCl 分解",
            0.290, 95_000.0, 2.8e12, 355.15, 26.0, 51.6,
            0.000745, 4.2e-7, 358.15, 0.000720, 1.9e-7,
            0.16, 1480.0, 190.0, 40.0, 68.0, 0.38, 0.45, 3000.0, 52.0, 68.0, 1.40, 9.8,
        ),
        mk(
            "ppo", "SABIC Noryl N190X", "PPO (mPPE) 改性聚苯醚阻燃级", "engineering", "mold",
            "极低吸湿与介电损耗、尺寸稳定性冠绝无定形塑料，适合光伏与精密底座",
            0.255, 82_000.0, 1.9e12, 415.15, 27.5, 51.6,
            0.000948, 5.2e-7, 420.15, 0.000918, 2.0e-7,
            0.22, 1680.0, 275.0, 85.0, 112.0, 0.55, 0.62, 2500.0, 60.0, 62.0, 1.09, 38.0,
        ),
        mk(
            "pps_gf40", "Solvay Ryton R-4-200", "PPS+40%GF 聚苯硫醚超高刚耐热级", "high_temp", "mold",
            "220°C 长期耐温、抗几乎所有溶剂、零阻燃剂 V-0，替代金属泵壳与精密齿轮箱",
            0.320, 125_000.0, 5.2e11, 363.15, 24.8, 51.6,
            0.000642, 3.8e-7, 558.15, 0.000602, 1.6e-7,
            0.38, 1380.0, 315.0, 135.0, 165.0, 0.22, 0.68, 14_200.0, 178.0, 22.0, 1.66, 88.0,
        ),
        // 32..35: FDM Engineering Filaments
        mk(
            "pla", "NatureWorks Ingeo 4043D", "PLA 聚乳酸快速原型耗材 (FDM)", "fdm", "fdm",
            "极低翘曲、易打印、高刚度低耐温(HDT 55°C)，适合外观评审与快速手板",
            0.280, 48_000.0, 5.5e11, 333.15, 25.0, 51.6,
            0.000830, 5.0e-7, 335.15, 0.000805, 2.1e-7,
            0.13, 1800.0, 210.0, 55.0, 52.0, 0.25, 0.30, 3400.0, 58.0, 68.0, 1.24, 85.0,
        ),
        mk(
            "pla_plus", "eSUN PLA+ Toughened", "PLA+ 增韧聚乳酸手板料 (FDM)", "fdm", "fdm",
            "比普通 PLA 抗冲翻倍、表面细腻，适合快速功能治具与小批组装验证",
            0.285, 51_000.0, 6.1e11, 335.15, 25.2, 51.6,
            0.000835, 5.1e-7, 338.15, 0.000808, 2.1e-7,
            0.14, 1820.0, 215.0, 60.0, 55.0, 0.28, 0.33, 2950.0, 54.0, 72.0, 1.23, 110.0,
        ),
        mk(
            "petg_cf", "Bambu PETG-CF 15%", "PETG-CF 15%短碳纤工程耗材 (FDM)", "fdm", "fdm",
            "碳纤抑翘曲、哑光无层纹、耐温 75°C，小批量免模具机器人连杆主力料",
            0.300, 66_000.0, 7.8e11, 355.15, 26.0, 51.6,
            0.000790, 4.4e-7, 358.15, 0.000768, 1.9e-7,
            0.28, 1620.0, 255.0, 70.0, 72.0, 0.18, 0.38, 4200.0, 55.0, 38.0, 1.28, 195.0,
        ),
        mk(
            "pa12_cf", "Bambu PAHT-CF / PA12-CF15", "PA12-CF 碳纤增强尼龙 (FDM)", "fdm", "fdm",
            "极高比刚度与耐温(>150°C)、低吸湿，适合免模具小批承力关节与无人机机臂",
            0.315, 84_000.0, 4.9e11, 323.15, 24.4, 51.6,
            0.000910, 5.1e-7, 455.15, 0.000865, 2.3e-7,
            0.35, 1900.0, 285.0, 90.0, 105.0, 0.20, 0.55, 6800.0, 96.0, 32.0, 1.15, 420.0,
        ),
        // 36..47: SLA / Photopolymer Resins
        mk(
            "sla_standard", "Formlabs Standard Grey", "Standard SLA 标准高精度光敏树脂", "sla", "sla",
            "25–50µm 极细表面精度与细节表现，适合美学验证件与精密外壳手板",
            0.420, 12_000.0, 8.5e8, 300.15, 16.0, 51.6,
            0.000865, 3.8e-7, 338.15, 0.000845, 2.0e-7,
            0.20, 1600.0, 32.0, 30.0, 45.0, 0.40, 0.42, 2700.0, 61.0, 78.0, 1.18, 280.0,
        ),
        mk(
            "sla_tough_2000", "Formlabs Tough 2000", "Tough 2000 仿ABS高韧光敏树脂", "sla", "sla",
            "力学接近注塑 ABS，抗弯不易碎，适合卡扣/外壳小批免模试产",
            0.410, 14_500.0, 1.1e9, 302.15, 16.5, 51.6,
            0.000872, 4.0e-7, 333.15, 0.000852, 2.1e-7,
            0.20, 1650.0, 32.0, 30.0, 45.0, 0.45, 0.48, 2200.0, 46.0, 85.0, 1.16, 480.0,
        ),
        mk(
            "sla_abs_like", "Somos EvoLVe 128", "ABS-Like 工业大尺寸仿ABS树脂", "sla", "sla",
            "工业大槽 SLA 主力料，性价比高、低翘曲，适合大件外壳小批交付",
            0.415, 13_200.0, 9.6e8, 300.15, 16.2, 51.6,
            0.000868, 3.9e-7, 335.15, 0.000848, 2.0e-7,
            0.19, 1620.0, 30.0, 28.0, 44.0, 0.42, 0.45, 2600.0, 54.0, 82.0, 1.17, 220.0,
        ),
        mk(
            "sla_high_temp", "Formlabs High Temp HDT238", "High-Temp 高耐温光敏树脂 (HDT 238°C)", "sla", "sla",
            "耐热变形达 238°C，可直接用于热风道、简易注塑镶件测试与焊锡治具",
            0.430, 16_000.0, 1.3e9, 310.15, 17.0, 51.6,
            0.000842, 3.5e-7, 395.15, 0.000824, 1.8e-7,
            0.22, 1520.0, 35.0, 32.0, 55.0, 0.35, 0.38, 2800.0, 58.0, 62.0, 1.21, 560.0,
        ),
        mk(
            "sla_rigid_4k", "Formlabs Rigid 4000", "Rigid 4K 玻纤填充高刚度光敏树脂", "sla", "sla",
            "玻璃填充带来 4.1GPa 高模量与极低蠕变，适合精密流体歧管与光学支架",
            0.440, 19_000.0, 1.8e9, 308.15, 17.4, 51.6,
            0.000795, 3.2e-7, 365.15, 0.000780, 1.6e-7,
            0.27, 1460.0, 35.0, 32.0, 50.0, 0.25, 0.28, 4100.0, 69.0, 48.0, 1.26, 620.0,
        ),
        mk(
            "sla_flexible_80a", "Formlabs Flexible 80A", "Flexible 80A 仿橡胶韧性光敏树脂", "sla", "sla",
            "80A 邵氏硬度弹性体，适合密封圈、缓冲垫与软触手柄验证",
            0.390, 11_000.0, 9.2e8, 293.15, 15.5, 51.6,
            0.000905, 4.6e-7, 305.15, 0.000882, 2.5e-7,
            0.18, 1780.0, 30.0, 28.0, 38.0, 0.60, 0.65, 18.0, 8.9, 140.0, 1.12, 580.0,
        ),
        mk(
            "sla_elastic_50a", "Formlabs Elastic 50A", "Elastic 50A 高弹性仿硅胶树脂", "sla", "sla",
            "50A 极软高回弹，适合柔性穿戴件、软体机器人气囊与减震波纹管",
            0.380, 9_500.0, 7.8e8, 290.15, 15.0, 51.6,
            0.000918, 4.9e-7, 298.15, 0.000895, 2.7e-7,
            0.17, 1820.0, 30.0, 28.0, 36.0, 0.70, 0.75, 5.2, 3.4, 160.0, 1.10, 610.0,
        ),
        mk(
            "sla_ceramic_filled", "Formlabs Ceramic-Filled", "Ceramic-Filled 陶瓷填充耐热绝缘树脂", "sla", "sla",
            "高刚度类石质表面、耐高温与优异介电性能，适合微流控与耐热绝缘件",
            0.450, 22_000.0, 2.5e9, 315.15, 18.0, 51.6,
            0.000640, 2.8e-7, 410.15, 0.000628, 1.4e-7,
            0.65, 1250.0, 35.0, 32.0, 55.0, 0.22, 0.25, 5200.0, 62.0, 36.0, 1.58, 720.0,
        ),
        mk(
            "sla_biocompatible", "Formlabs BioMed Clear", "Bio-Compatible ISO10993 生物相容树脂", "sla", "sla",
            "通过皮肤/黏膜长期接触认证、透明可灭菌，适合穿戴设备与医疗夹具",
            0.415, 13_800.0, 1.0e9, 303.15, 16.4, 51.6,
            0.000860, 3.8e-7, 345.15, 0.000842, 2.0e-7,
            0.20, 1600.0, 32.0, 30.0, 46.0, 0.38, 0.40, 2400.0, 52.0, 76.0, 1.18, 860.0,
        ),
        mk(
            "sla_castable_wax", "Formlabs Castable Wax 40", "Castable Wax 40%含蜡失蜡铸造树脂", "sla", "sla",
            "40% 蜡含量、零灰分干净烧失，直接用于精密熔模铸造复杂金属件",
            0.400, 10_500.0, 7.2e8, 298.15, 15.8, 51.6,
            0.000910, 4.4e-7, 328.15, 0.000886, 2.3e-7,
            0.18, 1750.0, 30.0, 28.0, 40.0, 0.45, 0.48, 1350.0, 28.0, 95.0, 1.11, 790.0,
        ),
        mk(
            "sla_clear_optical", "Somos WaterClear Ultra", "Clear Optical 水清高透光学树脂", "sla", "sla",
            "抛光罩油后达到光学级通透，适合流体可视化壳体、导光件与透明罩",
            0.415, 13_000.0, 9.2e8, 302.15, 16.2, 51.6,
            0.000865, 3.9e-7, 340.15, 0.000845, 2.0e-7,
            0.20, 1610.0, 32.0, 30.0, 45.0, 0.38, 0.40, 2850.0, 56.0, 75.0, 1.18, 360.0,
        ),
        mk(
            "sla_esd_safe", "Formlabs ESD 10^6 Ohm", "ESD-Safe 防静电耗散光敏树脂", "sla", "sla",
            "表面电阻 10^6–10^9 Ω 防静电击穿，适合主板治具、传感器托盘与电子外壳",
            0.425, 15_200.0, 1.2e9, 304.15, 16.8, 51.6,
            0.000850, 3.7e-7, 348.15, 0.000832, 1.9e-7,
            0.24, 1580.0, 33.0, 30.0, 46.0, 0.36, 0.38, 2650.0, 51.0, 72.0, 1.20, 640.0,
        ),
        // 48: Liquid Silicone Rubber (LSR)
        mk(
            "silicone_40a", "Wacker Elastosil LR 3003/40", "Silicone-40A 液态硅胶 (LSR 真空复模/注塑)", "elastomer", "mold",
            "耐 -50°C~200°C、食品医疗级、超高拉伸与密封防水性能，适合密封圈与软指尖",
            0.350, 16_000.0, 2.8e9, 293.15, 14.5, 51.6,
            0.000900, 6.8e-7, 453.15, 0.000875, 4.1e-7,
            0.23, 1450.0, 25.0, 175.0, 165.0, 2.20, 2.40, 2.8, 8.5, 260.0, 1.13, 115.0,
        ),
        // 49..50: Reference Aluminum Alloys (CNC / Mold Base Reference)
        mk(
            "al_6061_t6_ref", "AA 6061-T6 (Ref)", "6061-T6 铝合金 (CNC/导热参考对照)", "metal_ref", "cnc",
            "通用 CNC 结构件与导热底座对照基准：高导热 167 W/mK、屈服 276 MPa、零注塑缩水",
            1.0, 1e9, 1e14, 933.15, 10.0, 51.6,
            0.000370, 2.4e-8, 933.15, 0.000370, 2.3e-8,
            167.0, 896.0, 660.0, 25.0, 25.0, 0.0, 0.0, 68_900.0, 276.0, 23.6, 2.70, 32.0,
        ),
        mk(
            "al_7075_t6_ref", "AA 7075-T6 (Ref)", "7075-T6 超硬铝合金 (铝模芯/航空参考对照)", "metal_ref", "cnc",
            "快速桥接铝模模仁与高载 CNC 基准：导热 130 W/mK（钢模 4.5 倍）、屈服 503 MPa",
            1.0, 1e9, 1e14, 908.15, 10.0, 51.6,
            0.000356, 2.3e-8, 908.15, 0.000356, 2.3e-8,
            130.0, 960.0, 635.0, 25.0, 25.0, 0.0, 0.0, 71_700.0, 503.0, 23.4, 2.81, 48.0,
        ),
    ]
}

fn normalize_key(s: &str) -> String {
    s.trim()
        .to_ascii_lowercase()
        .replace(['-', '/', ' ', '+'], "_")
        .replace("__", "_")
}

/// Lookup any of the 50 catalog materials by canonical ID or common engineering alias.
pub fn lookup_material_50(id: &str) -> Option<MaterialEntry50> {
    let key = normalize_key(id);
    if key.is_empty(){return None;}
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
        "pet_cf" | "petgcf" => "petg_cf",
        "pa12cf" | "paht_cf" => "pa12_cf",
        "pa12_gf" | "pa12gf" | "sls_pa12" | "sls_pa12_gf" => "pa12",
        "pla_p" => "pla_plus",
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
    let all = catalog_50();
    all.iter()
        .find(|m| m.material_id == canonical)
        .or_else(|| {
            all.iter().find(|m| {
                normalize_key(&m.grade_code)==key
                    || m.display_name_zh.to_ascii_lowercase()==key
            })
        })
        .cloned()
}

/// Bind the selected Studio grade to its own mechanical, thermal, process
/// and price inputs. Explicitly identify the family used for viscosity,
/// pressure-volume-temperature and specific heat estimates.
pub fn resolve_mold_grade(id:Option<&str>)->Result<MaterialEntry50,String>{
    use solid_domain::resins::{mold_grade,thermal_family};
    let id=id.unwrap_or("pc_abs");
    if let Some(g)=mold_grade(id){
        let family=thermal_family(g.id).ok_or_else(||format!("{} lacks suitable injection thermal and rheology data",g.id))?;
        let mut m=lookup_material_50(family).ok_or_else(||format!("Missing material family {family}"))?;
        m.summary_zh=format!("{} · 黏度、比热和 PVT 按 {} 族估算",g.summary_zh,m.grade_code);
        m.material_id=g.id.into();
        m.grade_code=g.grade_code.into();
        m.display_name_zh=g.display_name_zh.into();
        m.k_w_mk=g.k_w_mk as f64;
        m.melt_temp_c=g.melt_temp_c as f64;
        m.mold_temp_c=g.mold_temp_c as f64;
        m.eject_temp_c=g.eject_temp_c as f64;
        m.shrink_flow_pct=g.shrink_flow_pct as f64;
        m.shrink_trans_pct=g.shrink_trans_pct as f64;
        m.modulus_mpa=g.modulus_mpa as f64;
        m.yield_mpa=g.yield_mpa as f64;
        m.cte_ppm_k=g.cte_ppm_k as f64;
        m.density_g_cm3=g.density_g_cm3 as f64;
        m.cost_cny_per_kg=g.cost_cny_per_kg as f64;
        return Ok(m)
    }
    lookup_material_50(id).filter(|m|m.recommended_process=="mold")
        .ok_or_else(||format!("Unknown or unsupported mold material {id}"))
}

/// Resolve an optional material ID, falling back to `pc_abs` when omitted.
pub fn resolve_material_or_default(id: Option<&str>) -> MaterialEntry50 {
    id.and_then(lookup_material_50)
        .unwrap_or_else(|| lookup_material_50("pc_abs").expect("pc_abs in catalog"))
}

/// Evaluate Cross-WLF shear viscosity (Pa·s) for any entry in the 50-material catalog.
pub fn cross_wlf_eta_50(m: &MaterialEntry50, temp_c: f64, shear_rate_s: f64) -> f64 {
    let t_k = (temp_c + 273.15).max(m.t_star_k + 2.0);
    let dt = t_k - m.t_star_k;
    let exponent = (-m.a1 * dt / (m.a2_k + dt)).clamp(-35.0, 20.0);
    let eta0 = (m.d1_pa_s * exponent.exp()).clamp(5.0, 1e9);
    let gamma = shear_rate_s.max(1e-2);
    let denom = 1.0 + (eta0 * gamma / m.tau_star_pa.max(100.0)).powf((1.0 - m.n).max(0.05));
    (eta0 / denom).clamp(1.0, 1e8)
}

/// Evaluate 2-Domain Tait specific volume (m³/kg) at `(temp_c, pressure_pa)`.
pub fn tait_specific_vol_50(m: &MaterialEntry50, temp_c: f64, pressure_pa: f64) -> f64 {
    let t_k = temp_c + 273.15;
    let p_mpa = (pressure_pa / 1e6).max(0.0);
    let dt = t_k - m.b5_k;
    let v0 = if t_k >= m.b5_k {
        m.b1m + m.b2m * dt
    } else {
        m.b1s + m.b2s * dt
    };
    let b_mpa = if t_k >= m.b5_k {
        (165.0 * (-0.0042 * dt.max(-80.0)).exp()).max(40.0)
    } else {
        (260.0 * (-0.0028 * dt.min(80.0)).exp()).max(80.0)
    };
    let c_const = 0.0894;
    let v = v0 * (1.0 - c_const * (1.0 + p_mpa / b_mpa).ln());
    v.max(0.00030)
}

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
