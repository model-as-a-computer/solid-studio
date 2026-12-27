//! Geometry-based process choices and unit grouping.
#[cfg(test)]
use super::{compute_part_metrics, make_box_triangles};
use solid_domain::{PartGeometryMetrics, ProcessKind, ProcessOptionQuote};

/// Prices here include batch discounts and tooling amortization. The
/// desktop works from the same rates before applying its quantity and
/// profile settings. Measured slices and gate studies supersede estimates.
pub fn quote_part_options(
    m: &PartGeometryMetrics,
    batch_qty: u32,
) -> (ProcessKind, Vec<ProcessOptionQuote>) {
    quote_tooling(m, batch_qty, None)
}

/// A fixed mold family overrides the default startup tool.
pub fn quote_tooling(
    m: &PartGeometryMetrics,
    batch_qty: u32,
    explicit_tool: Option<bool>,
) -> (ProcessKind, Vec<ProcessOptionQuote>) {
    quote_for_unit(m, batch_qty, explicit_tool, false)
}

/// A shared mold is priced on the base tooling rate before multiplying by
/// the number of sets and amortizing over this batch. Never discount a
/// previously calculated unit quote when a group is edited or re-opened.
pub fn quote_for_unit(
    m: &PartGeometryMetrics,
    batch_qty: u32,
    explicit_tool: Option<bool>,
    combined: bool,
) -> (ProcessKind, Vec<ProcessOptionQuote>) {
    let (rec, mut options) = rates(m, batch_qty, explicit_tool, combined);
    use solid_domain::mold_inputs::ToolMetal;
    let metal = if explicit_tool == Some(true) {
        ToolMetal::Steel718H
    } else {
        ToolMetal::Alu7075
    };
    for q in &mut options {
        (q.unit_cost_cny, q.tooling_cost_cny) = solid_domain::pricing::quote(
            q.process == ProcessKind::Mold,
            q.unit_cost_cny,
            q.tooling_cost_cny,
            metal.capacity(1),
            batch_qty as f64,
        );
    }
    (rec, options)
}

/// Return planning prices before quantity discount and amortization. The
/// recommendation itself compares estimates at the requested quantity.
/// There is no name, path or product type in this interface.
pub fn base_options(
    m: &PartGeometryMetrics,
    batch_qty: u32,
    explicit_tool: Option<bool>,
) -> (ProcessKind, Vec<ProcessOptionQuote>) {
    rates(m, batch_qty, explicit_tool, false)
}

fn rates(
    m: &PartGeometryMetrics,
    batch_qty: u32,
    explicit_tool: Option<bool>,
    combined: bool,
) -> (ProcessKind, Vec<ProcessOptionQuote>) {
    use solid_domain::mold_inputs::{combined_tool, MoldVariant, ToolMetal};
    use solid_domain::pricing::{quote, Part};
    use solid_geometry::printing;
    let part = Part::from(m);
    let n = batch_qty.max(1) as f64;
    let steel = explicit_tool.unwrap_or(false);
    let vol = m.volume_cm3.max(0.05);
    let area = m.surface_area_cm2;
    let max_dim = m.bbox_size_mm.into_iter().fold(0., f32::max) as f64;
    let overhang = m.overhang_ratio as f64;
    let std_mass_g = round2(vol * 7.85);
    let std_unit = round2(if vol < 0.3 {
        0.05
    } else {
        (0.15 + vol * 0.45).min(12.)
    });
    let (fdm_unit, fdm_mass_g, minutes) = printing::preliminary(false, vol, area);
    let fdm_time_min = minutes.unwrap_or_default();
    let (sla_unit, sla_mass_g, _) = printing::preliminary(true, vol, area);
    let (sls_unit, sls_mass_g) =
        printing::powder_quote(printing::GF, vol, area).expect("default powder grade");
    let cnc = part
        .cnc(solid_geometry::dfm::Method::FiveAxis, 0, "al6061")
        .expect("default CNC alloy");
    let bbox_vol_cm3 = cnc.stock_cm3;
    let cnc_mass_g = round2(vol * 2.7);
    let cnc_unit = cnc.single_piece_cny;

    let resin = crate::resins::find_resin_by_id("pc_abs");
    let mold_mass_g = m.volume_cm3 * resin.density_g_cm3 as f64;
    let metal = if steel {
        ToolMetal::Steel718H
    } else {
        ToolMetal::Alu7075
    };
    let mut rates = part.mold(
        resin.density_g_cm3 as f64,
        resin.cost_cny_per_kg as f64,
        metal,
        1,
        true,
        MoldVariant::WithSliders,
    );
    rates.tool = combined_tool(rates.tool, 0., combined);
    let (mold_piece, mold_tooling) = (rates.piece, rates.tool);
    let (mold_unit, paid) = rates.quote(n);
    let price = |q| quote(false, q, 0., 0, n).0;
    let fdm = price(fdm_unit);
    let sla = price(sla_unit);
    let powder = price(sls_unit);
    let cnc = price(cnc_unit);
    // A provisional starting process is distinct from the constrained
    // advisor and from approval. Reserve non-desktop builds for review.
    let recommended = if m.is_tiny_hardware {
        ProcessKind::StandardHardware
    } else if (max_dim >= 195. && n >= 100.)
        || max_dim > printing::FDM_EDGE_MM
        || (m.is_thin_shell && mold_unit <= fdm * 1.20 && n >= 80.)
    {
        ProcessKind::Mold
    } else if !m.is_thin_shell
        && vol >= 8.
        && max_dim <= 200.
        && overhang < 0.22
        && cnc <= mold_unit
        && cnc <= fdm * 1.35
        && n >= 50.
    {
        ProcessKind::Cnc
    } else if (50..=600).contains(&batch_qty)
        && max_dim <= 340.
        && vol >= 6.
        && powder <= cnc * 0.8
        && powder <= mold_unit * 0.90
        && overhang >= 0.14
    {
        ProcessKind::SlsMjf
    } else if max_dim < 120. && overhang > 0.38 && vol < 25. && sla <= fdm * 1.35 {
        ProcessKind::Sla
    } else {
        [
            (ProcessKind::Fdm, fdm),
            (ProcessKind::SlsMjf, powder),
            (
                ProcessKind::Sla,
                if max_dim < 120. { sla } else { f64::INFINITY },
            ),
            (ProcessKind::Cnc, cnc),
            (ProcessKind::Mold, mold_unit),
        ]
        .into_iter()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
        .0
    };

    let options = vec![
        ProcessOptionQuote {
            steel_tool: explicit_tool,
            process: ProcessKind::Mold,
            label: if steel {
                "注塑开模 (718H 钢模)".to_string()
            } else {
                "注塑开模 (7075 铝模/镶件)".to_string()
            },
            recommended: recommended == ProcessKind::Mold,
            unit_cost_cny: mold_piece,
            tooling_cost_cny: mold_tooling,
            lead_time_label: if steel {
                "25–30 天".to_string()
            } else {
                "12–16 天".to_string()
            },
            print_time_min: None,
            mass_g: mold_mass_g,
            rationale: format!(
                "件费 ¥{:.1} + 模摊 ¥{:.1}（首批 {} 台），适合大壳/大批量",
                mold_piece,
                paid / n,
                batch_qty
            ),
        },
        ProcessOptionQuote {
            steel_tool: None,
            process: ProcessKind::Cnc,
            label: "CNC 金属机加 (6061-T6)".to_string(),
            recommended: recommended == ProcessKind::Cnc,
            unit_cost_cny: cnc_unit,
            tooling_cost_cny: 0.0,
            lead_time_label: "5–7 天".to_string(),
            print_time_min: None,
            mass_g: cnc_mass_g,
            rationale: format!(
                "零开模费，毛坯包络 {:.1} cm³，适合承力结构与高精度孔位",
                bbox_vol_cm3
            ),
        },
        ProcessOptionQuote {
            steel_tool: None,
            process: ProcessKind::SlsMjf,
            label: "SLS/MJF 尼龙烧结 (PA12-GF)".to_string(),
            recommended: recommended == ProcessKind::SlsMjf,
            unit_cost_cny: sls_unit,
            tooling_cost_cny: 0.0,
            lead_time_label: "3–5 天".to_string(),
            print_time_min: None,
            mass_g: sls_mass_g,
            rationale: format!(
                "零开模费免支撑，单重约 {:.1} g，需核对装箱与清粉",
                sls_mass_g
            ),
        },
        ProcessOptionQuote {
            steel_tool: None,
            process: ProcessKind::Fdm,
            label: "FDM 3D 打印 (PETG-CF / Gyroid)".to_string(),
            recommended: recommended == ProcessKind::Fdm,
            unit_cost_cny: fdm_unit,
            tooling_cost_cny: 0.0,
            lead_time_label: "当日直打".to_string(),
            print_time_min: Some(fdm_time_min),
            mass_g: fdm_mass_g,
            rationale: if max_dim > printing::FDM_EDGE_MM {
                format!(
                    "尺寸 {:.0} mm 超出 {:.0} mm 单盘热床，需拆件拼接",
                    max_dim,
                    printing::FDM_EDGE_MM
                )
            } else {
                format!(
                    "零模费，单件耗材 {:.1} g / {:.0} min，支持 Makepad Fab 直连切片",
                    fdm_mass_g, fdm_time_min
                )
            },
        },
        ProcessOptionQuote {
            steel_tool: None,
            process: ProcessKind::Sla,
            label: "SLA 光敏树脂打印".to_string(),
            recommended: recommended == ProcessKind::Sla,
            unit_cost_cny: sla_unit,
            tooling_cost_cny: 0.0,
            lead_time_label: "1–2 天".to_string(),
            print_time_min: None,
            mass_g: sla_mass_g,
            rationale: format!(
                "表面光洁度高，适合精细曲面与 {:.0}% 悬垂特征",
                overhang * 100.0
            ),
        },
        ProcessOptionQuote {
            steel_tool: None,
            process: ProcessKind::StandardHardware,
            label: "外购标准件 / 紧固件".to_string(),
            recommended: recommended == ProcessKind::StandardHardware,
            unit_cost_cny: std_unit,
            tooling_cost_cny: 0.0,
            lead_time_label: "交期待核".to_string(),
            print_time_min: None,
            mass_g: std_mass_g,
            rationale: if m.is_tiny_hardware {
                format!(
                    "小尺寸候选（体积 {:.2} cm³，最大边 {:.1} mm），需核实采购规格和单价",
                    m.volume_cm3, max_dim
                )
            } else {
                "非标定制件，仅作外购件/沿用成本参考".to_string()
            },
        },
    ];

    (recommended, options)
}

pub fn default_unit_id(p: ProcessKind) -> String {
    format!("unit_{}", p.as_str())
}

pub fn default_unit_name(p: ProcessKind) -> &'static str {
    match p {
        ProcessKind::Mold => "注塑开模单元 (Mold)",
        ProcessKind::Cnc => "CNC 机加单元 (CNC)",
        ProcessKind::SlsMjf => "SLS/MJF 尼龙烧结单元 (SLS/MJF)",
        ProcessKind::Fdm => "FDM 3D 打印单元 (FDM)",
        ProcessKind::Sla => "SLA 光敏单元 (SLA)",
        ProcessKind::StandardHardware => "外购标准件单元 (COTS)",
    }
}

/// Procurement candidates are small, closed parts. An identifier is
/// never evidence of a supplier, a load requirement or a manufacturing role.
pub fn is_hardware(_id: &str, volume_cm3: f64, max_mm: f32, min_mm: f32) -> bool {
    volume_cm3 > 0. && ((volume_cm3 < 0.8 && max_mm < 25.) || (max_mm < 18. && min_mm <= 4.))
}

pub fn outer_cover(m: &PartGeometryMetrics, assembly: Option<([f32; 3], [f32; 3])>) -> bool {
    if m.is_tiny_hardware {
        return false;
    }
    let Some((lo, hi)) = assembly else {
        return m.is_thin_shell;
    };
    let dims = [0, 1, 2].map(|i| (hi[i] - lo[i]).max(1.));
    let span = m.bbox_size_mm.into_iter().fold(0., f32::max);
    let broad = span > dims[0].max(dims[1]) * 0.42;
    let at_surface =
        (0..3).any(|i| (hi[i] - m.bbox_max_mm[i]).min(m.bbox_min_mm[i] - lo[i]) < dims[i] * 0.14);
    broad && at_surface && (m.is_thin_shell || span > 90.)
}

#[test]
fn allocation_and_sizing_use_the_same_default_grade_and_quantity_schedule() {
    use solid_domain::{materials::lookup_material_50, mold_inputs::ToolMetal, pricing::Part};
    for size in [[1., 1., 1.], [95., 37., 4.], [280., 100., 90.]] {
        let m = compute_part_metrics(&make_box_triangles(size), "test", "");
        for qty in [
            1,
            199,
            200,
            999,
            1000,
            4999,
            5000,
            ToolMetal::Alu7075.capacity(1) + 1,
        ] {
            let (_, options) = quote_part_options(&m, qty);
            for (process, id) in [
                (ProcessKind::Mold, "pc_abs"),
                (ProcessKind::Fdm, "petg_cf"),
                (ProcessKind::SlsMjf, "pa12_gf"),
                (ProcessKind::Cnc, "al6061"),
                (ProcessKind::Sla, "sla_tough_2000"),
            ] {
                let grade = lookup_material_50(id).unwrap();
                let report = Part::from(&m).estimate(process, &grade, qty).unwrap();
                let selected = options
                    .iter()
                    .find(|option| option.process == process)
                    .unwrap();
                assert_eq!(report, selected.unit_cost_cny, "{size:?}, qty={qty}, {id}");
            }
        }
    }
}

#[test]
fn part_names_do_not_change_the_make_or_buy_screen() {
    for name in [
        "bearing-mount-insert",
        "pin_casing",
        "m6-bolt",
        "gear",
        "cam",
        "垫片",
        "",
    ] {
        assert!(!is_hardware(name, 37., 60., 12.));
        assert!(!is_hardware(name, 1.5, 36., 6.));
        assert!(is_hardware(name, 0.12, 10., 1.5));
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
