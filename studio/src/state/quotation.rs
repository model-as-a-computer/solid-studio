//! Read-only member estimates for the Adapt sidebar and the quotation dialog.
//! A trial quantity never changes a part, project setting, pool or approval.
use super::process_study::{compact_member, short_reason};
use super::*;
use crate::model::eligibility::{Unavailable, ROUTES};

pub(super) struct Estimate<'a> {
    part: &'a PartNode,
    qty: u32,
    pub(super) proxy: bool,
    pub(super) stock: Option<PartNode>,
    pub(super) combined: bool,
}

impl Estimate<'_> {
    pub(super) fn price(&self, process: ProcessKind) -> Option<(f64, f64)> {
        let part = if self.proxy {
            self.stock.as_ref()?
        } else {
            self.part
        };
        part.quote_for(process)?;
        let (price, tool) = part.planning_price(process, self.qty as f64, self.combined);
        (price.is_finite()
            && price > 0.
            && tool.is_finite()
            && tool >= 0.
            && (price * self.qty as f64).is_finite())
        .then_some((price, tool))
    }
}

impl StudioState {
    pub(super) fn has_measured_volume(p: &PartNode) -> bool {
        p.metrics.printable_solid()
            && p.metrics
                .bbox_size_mm
                .iter()
                .all(|v| v.is_finite() && *v > 0.)
    }

    /// An open shell has no reliable volume. A separate solid stock scenario
    /// uses just its measured spans and the same catalog as an imported box.
    /// It never enters the project, part options, optimizer or release.
    fn stock_scenario(&self, p: &PartNode, qty: u32) -> Option<PartNode> {
        let metrics = solid_domain::pricing::stock_estimate(p.metrics.bbox_size_mm)?;
        let mut stock = PartNode::default();
        stock.metrics.bbox_size_mm = metrics.bbox_size_mm;
        stock.metrics.volume_cm3 = metrics.volume_cm3;
        stock.metrics.surface_area_cm2 = metrics.surface_area_cm2;
        stock.options = crate::cad_loader::compute_process_options(&stock.metrics, "", qty).1;
        let preset = self.fdm_filament.preset();
        if let Some(q) = stock
            .options
            .iter_mut()
            .find(|o| o.process == ProcessKind::Fdm)
        {
            q.unit_cost_cny = solid_geometry::printing::preliminary_with_grade(
                false,
                stock.metrics.volume_cm3,
                stock.metrics.surface_area_cm2,
                preset.density_g_cm3,
                preset.price_per_kg,
            )
            .0;
        }
        Self::price_powder(&mut stock, self.sls.grade(&p.part_id));
        self.mold
            .price_part(&mut stock, MoldVariant::WithSliders, None);
        Some(stock)
    }

    pub(super) fn member_estimate<'a>(&self, part: &'a PartNode, qty: u32) -> Estimate<'a> {
        let proxy = !Self::has_measured_volume(part);
        let stock = if proxy {
            self.stock_scenario(part, qty)
        } else {
            None
        };
        let combined = !proxy
            && self
                .graph
                .as_ref()
                .and_then(|g| g.units.iter().find(|u| u.unit_id == part.unit_id))
                .is_some_and(|u| u.locked_indivisible && u.part_ids.len() > 1);
        Estimate {
            part,
            stock,
            proxy,
            combined,
            qty,
        }
    }
}

pub(crate) struct QuoteSheet {
    pub title: String,
    pub detail: String,
    pub basis: String,
    pub warning: bool,
    pub note: String,
    pub rows: [QuoteRow; 5],
    pub clipboard: Option<String>,
}

pub(crate) struct QuoteRow {
    pub process: String,
    pub unit: String,
    pub lot: String,
    pub tool: String,
    pub difference: String,
    pub condition: String,
    pub selected: bool,
}

fn quantity(s: &str) -> Option<u32> {
    let s = s.trim();
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|n| (1..=1_000_000).contains(n))
}

fn name(k: ProcessKind) -> &'static str {
    match k {
        ProcessKind::SlsMjf => "SLS/MJF",
        ProcessKind::StandardHardware => "外购",
        _ => k.short_tag(),
    }
}

// External CAD names must not add spreadsheet rows or evaluate as formulas.
fn cell(value: &str) -> String {
    let mut value = value.replace(
        |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{feff}'),
        " ",
    );
    if value.trim_start().starts_with(['=', '+', '-', '@', '"']) {
        value.insert(0, '\'');
    }
    value
}

fn amount(value: Option<f64>) -> String {
    let Some(value) = value else {
        return "待估".into();
    };
    if value.abs() >= 1e10 {
        return format!("≈{:.3} 亿", value / 1e8);
    }
    let number = format!("{value:.2}");
    let mut out = String::new();
    for (i, byte) in number.bytes().enumerate() {
        let left = number.len() - i;
        if i > 0 && left > 3 && left % 3 == 0 {
            out.push(',');
        }
        out.push(byte as char);
    }
    out
}

impl StudioState {
    /// The dialog has an independent member cursor and quantity. All five
    /// rows go through the same batch, tool-life and shared-mold ledger as Adapt.
    pub(crate) fn quote_sheet(&self, id: &str, input: &str) -> Option<QuoteSheet> {
        let graph = self.graph.as_ref()?;
        let index = graph.parts.iter().position(|p| p.part_id == id)?;
        let part = &graph.parts[index];
        let qty = quantity(input);
        let estimate = self.member_estimate(part, qty.unwrap_or(self.batch_qty.max(1)));
        let rules = self.availability_for(part);
        let [x, y, z] = part.metrics.bbox_size_mm;
        let title = format!(
            "{} / {}    {}",
            index + 1,
            graph.parts.len(),
            compact_member(id)
        );
        let assigned = part.assigned_process;
        let detail = format!(
            "{x:.2} × {y:.2} × {z:.2} mm   ·   当前 {}   ·   项目批量 {}",
            name(assigned),
            self.batch_qty
        );
        let (basis, note) = if qty.is_none() {
            (
                "检查数量",
                "请输入 1 至 1,000,000 的整数。试算数量不会修改项目批量。".to_string(),
            )
        } else if let Some(stock) = estimate.stock.as_ref() {
            (
                "方坯参考",
                format!(
                    "网格需修复。下表仅按同尺寸实心方坯 {:.2} cm³ 估价，不能作为零件或整机报价。",
                    stock.metrics.volume_cm3
                ),
            )
        } else if estimate.proxy {
            (
                "缺少厚度",
                "缺少有效的实体尺寸或厚度，五种工艺均待估。请修复后重新导入。".into(),
            )
        } else if part.is_purchased() {
            ("外购件试算","保留原采购选择。表中是自制成本，差额以当前外购单价为基准，改为自制前需复核采购规格。".into())
        } else if estimate.combined {
            (
                "锁定组共模",
                "表中仅计本件分担的共模费用。确认工艺前须同时核对锁定组内所有零件。".into(),
            )
        } else {
            let usage = match self.print_proofs.get(id).map(|proof| proof.process()) {
                Some(ProcessKind::Fdm) => "FDM 按已确认切片的用料和机时估价。SLA 仍按几何估算。",
                Some(ProcessKind::Sla) => "SLA 按已确认分层的树脂用量估价。FDM 仍按几何估算。",
                _ => "FDM 和 SLA 先按几何估算，定型后按切片用量核价。",
            };
            ("零件估价", format!("{usage}试算不改变项目批量或工艺。"))
        };
        let base = estimate.price(assigned).filter(|_| !estimate.proxy);
        let mut clipboard = String::from("零件 ID\t核价依据\t数量\t当前分配\t工艺\t单价 (元)\t整批 (元)\t其中模费 (元)\t相对当前 (元/件)\t初筛\n");
        let mut has_price = false;
        let rows = ROUTES.map(|route| {
            let kind = route.to_process_kind();
            let selected = assigned == kind;
            let rate = estimate.price(kind).filter(|_| qty.is_some());
            let unit = rate.map(|v| v.0);
            let lot = unit.zip(qty).map(|(v, n)| v * n as f64);
            let tooling = rate.map(|v| v.1);
            let delta = unit
                .zip(base)
                .map(|(v, (prev, _))| ((v - prev) * 100.).round() / 100.);
            let condition = if qty.is_none() {
                "数量无效"
            } else if estimate.proxy && estimate.stock.is_none() {
                "缺少厚度"
            } else if estimate.proxy {
                "需修复"
            } else if rate.is_none() {
                "缺报价"
            } else {
                match rules.reason(route) {
                    None => "待复核",
                    Some(Unavailable::Hardware) => "外购中",
                    other => short_reason(other),
                }
            };
            has_price |= unit.is_some();
            let raw = |value: Option<f64>| value.map(|v| format!("{v:.2}")).unwrap_or_default();
            clipboard.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                cell(id),
                basis,
                qty.unwrap_or_default(),
                name(assigned),
                name(kind),
                raw(unit),
                raw(lot),
                raw(tooling),
                raw(delta),
                condition
            ));
            let difference = match delta {
                None => "—".into(),
                Some(v) if v.abs() < 0.005 => "0.00".into(),
                Some(v) => format!(
                    "{}{}",
                    if v < 0. { "−" } else { "+" },
                    amount(Some(v.abs()))
                ),
            };
            QuoteRow {
                process: name(kind).to_string(),
                unit: amount(unit),
                lot: amount(lot),
                tool: if kind == ProcessKind::Mold {
                    amount(tooling)
                } else {
                    "—".into()
                },
                difference,
                condition: condition.to_owned(),
                selected,
            }
        });
        let warning = qty.is_none() || estimate.proxy || part.is_purchased() || !has_price;
        Some(QuoteSheet {
            title,
            detail,
            basis: basis.to_owned(),
            warning,
            note,
            rows,
            clipboard: has_price.then_some(clipboard),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PartGeometryMetrics;

    fn model() -> StudioState {
        let mut st = StudioState::new();
        let m = PartGeometryMetrics {
            bbox_size_mm: [50., 24., 12.],
            volume_cm3: 14.4,
            surface_area_cm2: 41.76,
            is_watertight: true,
            sla_fits: Some([true; 3]),
            ..Default::default()
        };
        let mut plate = PartNode {
            part_id: "mount".into(),
            display_name: "同名件".into(),
            unit_id: "pair".into(),
            options: crate::cad_loader::compute_process_options(&m, "mount", 200).1,
            metrics: m,
            assigned_process: ProcessKind::Fdm,
            decision_state: DecisionState::Committed,
            ..Default::default()
        };
        st.mold
            .price_part(&mut plate, MoldVariant::WithSliders, None);
        let mut ring = plate.clone();
        ring.part_id = "ring".into();
        st.graph = Some(AssemblyGraph {
            parts: vec![plate, ring],
            units: vec![ManufacturingUnit {
                unit_id: "pair".into(),
                part_ids: vec!["mount".into(), "ring".into()],
                ..Default::default()
            }],
            ..Default::default()
        });
        st.batch_qty = 200;
        st.selected_part_id = "mount".into();
        st
    }

    #[test]
    fn quotation_quantity_changes_are_local_and_tooling_is_included_once() {
        let st = model();
        let g = st.graph.as_ref().unwrap();
        let before = g.clone();
        for qty in [1, 20, 125, 200, 2000, 5000, 50000, 1_000_000] {
            let q = st.quote_sheet("ring", &qty.to_string()).unwrap();
            assert!(q.title.contains("ring") && q.detail.contains("项目批量 200"));
            let text = q.clipboard.unwrap();
            assert_eq!(text.lines().count(), 6);
            for (i, s) in text.lines().skip(1).enumerate() {
                let r: Vec<_> = s.split('\t').collect();
                assert_eq!(r.len(), 10);
                assert_eq!(r[0], "ring");
                let process = ROUTES[i].to_process_kind();
                let (unit, tool) = g.parts[1].price_at(process, f64::from(qty), false);
                assert_eq!(r[2], qty.to_string());
                assert_eq!(r[5], format!("{unit:.2}"));
                assert_eq!(r[6], format!("{:.2}", unit * f64::from(qty)));
                assert_eq!(r[7], format!("{tool:.2}"));
                assert_eq!(tool > 0., process == ProcessKind::Mold);
                assert_eq!(q.rows[i].selected, process == ProcessKind::Fdm);
            }
        }
        assert_eq!(st.graph.as_ref(), Some(&before));
        assert_eq!(st.selected_part_id, "mount");
        assert_eq!(st.batch_qty, 200);
        assert!(st.quote_sheet("missing", "200").is_none());
    }

    #[test]
    fn quotations_separate_purchases_locked_groups_stock_and_missing_thickness() {
        let mut st = model();
        st.graph.as_mut().unwrap().units[0].locked_indivisible = true;
        let q = st.quote_sheet("ring", "200").unwrap();
        assert_eq!(q.basis, "锁定组共模");
        let (_, shared_tool) =
            st.graph.as_ref().unwrap().parts[1].price_at(ProcessKind::Mold, 200., true);
        assert_eq!(q.rows[1].tool, amount(Some(shared_tool)));
        st.graph.as_mut().unwrap().units[0].locked_indivisible = false;
        st.graph.as_mut().unwrap().parts[1].assigned_process = ProcessKind::StandardHardware;
        let q = st.quote_sheet("ring", "200").unwrap();
        assert!(q
            .rows
            .iter()
            .all(|r| !r.selected && r.condition == "外购中"));
        let p = &mut st.graph.as_mut().unwrap().parts[1];
        p.metrics.is_watertight = false;
        p.options.clear();
        let q = st.quote_sheet("ring", "200").unwrap();
        assert_eq!(q.basis, "方坯参考");
        assert!(q
            .rows
            .iter()
            .all(|r| r.difference == "—" && r.condition == "需修复"));
        assert!(q
            .clipboard
            .unwrap()
            .lines()
            .skip(1)
            .all(|r| r.contains("方坯参考")));
        st.graph.as_mut().unwrap().parts[1].metrics.bbox_size_mm[2] = 0.;
        let q = st.quote_sheet("ring", "200").unwrap();
        assert_eq!(q.basis, "缺少厚度");
        assert!(
            q.clipboard.is_none() && q.rows.iter().all(|r| r.unit == "待估" && r.lot == "待估")
        );
    }

    #[test]
    fn quotation_never_copies_stale_values_or_executable_spreadsheet_names() {
        let mut st = model();
        for invalid in [
            "", "0", "-40", "+1", "1.25", "1e3", "1000001", "一百", "NaN",
        ] {
            let q = st.quote_sheet("mount", invalid).unwrap();
            assert!(q.clipboard.is_none() && q.warning);
            assert!(q.rows.iter().all(|r| r.unit == "待估" && r.lot == "待估"));
        }
        let id = "\t =3+2\n中文";
        st.graph.as_mut().unwrap().parts[0].part_id = id.into();
        let q = st.quote_sheet(id, " 200 ").unwrap();
        let text = q.clipboard.unwrap();
        assert_eq!(text.lines().count(), 6);
        assert!(text
            .lines()
            .skip(1)
            .all(|line| line.starts_with('\'') && line.split('\t').count() == 10));
        assert_eq!(amount(Some(3456789.5)), "3,456,789.50");
    }
}
