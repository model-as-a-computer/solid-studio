//! Per-member A4 process review. All geometry is in the original part frame.
//! The PDF is independent of browser printing and never signs off the assembly.
use super::{load_tri_mesh_mm, project_mesh_orthographic, validate_drawing_pdf, PdfCanvas, TriMeshMm};
use solid_domain::{
    mold_inputs::{MoldInputs, ToolMetal},
    MaterialEntry50, PackingCoolingReport, UndercutEjectorReport, WarpageFeaReport,
};
use solid_moldflow::surface_fill::{FrontReview, Metrics};
use std::fmt::Write;
use std::path::Path;

// Standard simplified Chinese PDF companion font. UTF-16BE strings use
// the predefined Adobe-GB1 map. Widths for ASCII CIDs 1-95 are half-width
// to keep numeric values and engineering units within each column.
pub(super) const CHINESE_FONT:&str="/F3 << /Type /Font /Subtype /Type0 /BaseFont /STSong-Light /Encoding /UniGB-UTF16-H /DescendantFonts [ << /Type /Font /Subtype /CIDFontType0 /BaseFont /STSong-Light /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 4 >> /DW 1000 /W [ 1 95 505 ] /FontDescriptor << /Type /FontDescriptor /FontName /STSong-Light /Flags 6 /FontBBox [-25 -254 1000 880] /ItalicAngle 0 /Ascent 880 /Descent -120 /CapHeight 700 /StemV 80 >> >> ] >>";

type Color = [f64; 3];
const INK: Color = [0.06, 0.16, 0.24];
const MUTED: Color = [0.29, 0.37, 0.43];
const TEAL: Color = [0., 0.43, 0.42];
const BLUE: Color = [0.13, 0.34, 0.59];
const RISK: Color = [0.72, 0.24, 0.08];
const RULE: Color = [0.77, 0.83, 0.84];
const LIGHT: Color = [0.94, 0.97, 0.97];

fn tone(ok: bool) -> Color {
    if ok {
        TEAL
    } else {
        RISK
    }
}

impl PdfCanvas {
    pub(super) fn zh(&mut self, x: f64, y: f64, pt: f64, rgb: Color, txt: &str) {
        let _ = write!(
            self.stream,
            "BT /F3 {pt:.2} Tf {:.3} {:.3} {:.3} rg {x:.2} {y:.2} Td <",
            rgb[0], rgb[1], rgb[2]
        );
        for u in txt.encode_utf16() {
            let _ = write!(self.stream, "{u:04X}");
        }
        self.stream.push_str("> Tj ET\n");
    }
    fn section(&mut self, y: f64, title: &str) {
        self.rect(36., y - 1., 3., 12., 0.3, TEAL, Some(TEAL));
        self.zh(47., y, 13., INK, title);
        self.line(36., y - 10., 559., y - 10., 0.6, RULE, None);
    }
}

enum Projection<'a> {
    Gates,
    Ejectors,
    LateFill(&'a FrontReview),
}

pub(crate) struct Study<'a> {
    pub revision: &'a str,
    pub mesh_digest: &'a str,
    pub material: &'a MaterialEntry50,
    pub mold: &'a MoldInputs,
    pub packing: &'a PackingCoolingReport,
    pub conformal: &'a WarpageFeaReport,
    pub straight: &'a WarpageFeaReport,
    pub eject: &'a UndercutEjectorReport,
    pub estimates: &'a [Metrics],
    pub fronts: Option<&'a FrontReview>,
    pub prices: Option<(f64, f64)>,
    pub passed: bool,
    pub original_step: bool,
}

impl Study<'_> {
    fn sheet(&self, title: &str) -> PdfCanvas {
        let mut p = PdfCanvas::new(595.28, 841.89);
        p.rect(36., 800., 15., 5., 0.1, TEAL, Some(TEAL));
        p.text(58., 799., 9., true, INK, "SOLID  /  STUDIO     +     MOLD");
        p.zh(408., 799., 9., MUTED, "注塑工艺复核     仅供工程评审");
        p.zh(35., 758., 24., INK, title);
        let id = &self.packing.part_id;
        let label = if id.chars().count() > 49 {
            format!("{}...", id.chars().take(45).collect::<String>())
        } else {
            id.clone()
        };
        if label.is_ascii() {
            p.text(36., 734., 10., true, MUTED, &label)
        } else {
            p.zh(36., 734., 9., MUTED, &label)
        }
        p.line(36., 718., 559., 718., 1.2, INK, None);
        p.line(36., 51., 559., 51., 0.6, RULE, None);
        let rev = self.revision.get(..16).unwrap_or(self.revision);
        let digest = self.mesh_digest.get(..16).unwrap_or(self.mesh_digest);
        p.text(
            36.,
            34.,
            8.,
            false,
            MUTED,
            &format!(
                "REV  {rev}        MESH  {digest}        N = {}",
                self.packing.batch_qty
            ),
        );
        p
    }

    pub fn tool_name(&self) -> &'static str {
        match self.mold.tool {
            ToolMetal::Alu7075 => "7075 铝合金",
            ToolMetal::P20 => "P20 模具钢",
            ToolMetal::Steel718H => "718H 模具钢",
        }
    }

    fn overview(&self) -> Result<PdfCanvas, String> {
        let mut p = self.sheet("成型周期与质量评估");
        let pc = self.packing;
        let direct = pc.sink_layout == "straight";
        let (layout, cycle, w) = if direct {
            ("直钻水路", &pc.straight, self.straight)
        } else {
            ("随形水路", &pc.conformal, self.conformal)
        };
        let thermal = cycle.thermal.as_ref().ok_or("Missing thermal grid")?;
        let mat = self.material;
        let ready = self.passed && self.mold.feed.is_some() && self.original_step;
        p.zh(
            432.,
            760.,
            13.,
            tone(ready),
            if !self.passed {
                "有风险，需复核"
            } else if self.mold.feed.is_none() {
                "未选浇口，初估"
            } else if !self.original_step {
                "需核对源几何"
            } else {
                "模型估算符合限值"
            },
        );
        p.zh(36., 696., 10., MUTED, "材料牌号");
        p.text(103., 696., 10., true, INK, &mat.material_id);
        p.zh(270., 696., 10., MUTED, "模具");
        p.zh(
            305.,
            696.,
            10.,
            INK,
            &format!("{}    {} 穴", self.tool_name(), self.mold.cavities),
        );
        p.zh(481., 696., 10., TEAL, layout);
        p.zh(36., 674., 10., MUTED, "材料温度");
        p.zh(103.,674.,10.,INK,&format!("熔体 {:.0} °C      模具 {:.0} °C      顶出 {:.0} °C      流向收缩 {:.2}%      横向收缩 {:.2}%",
            mat.melt_temp_c,mat.mold_temp_c,mat.eject_temp_c,mat.shrink_flow_pct,mat.shrink_trans_pct));
        for (i, (name, value, detail, ink)) in [
            (
                "总周期",
                format!("{:.2} s", cycle.total_cycle_s),
                format!("{}   每模", layout),
                BLUE,
            ),
            (
                "最大缩痕",
                format!("{:.3} mm", pc.max_sink_mark_mm),
                "限值 0.080 mm".into(),
                tone(pc.sink_mark_pass),
            ),
            (
                "最大翘曲",
                format!("{:.3} mm", w.max_warpage_mm),
                format!("限值 {:.3} mm", w.tolerance_mm),
                tone(w.pass),
            ),
        ]
        .iter()
        .enumerate()
        {
            let x = 36. + 178. * i as f64;
            p.rect(x, 578., 167., 77., 0.3, LIGHT, Some(LIGHT));
            p.zh(x + 12., 636., 10., MUTED, name);
            p.text(x + 12., 610., 19., true, *ink, value);
            p.zh(x + 12., 590., 9., MUTED, detail);
        }
        p.section(550., "单周期时间分配");
        let mut offset = 36.;
        for (i, (name, t, color)) in [
            ("充模", pc.fill_time_s, BLUE),
            ("保压至冻结", pc.gate_freeze_time_s, [0.21, 0.52, 0.72]),
            ("保压后冷却", cycle.after_pack_s, TEAL),
            ("开合模与顶出", pc.open_close_s, [0.58, 0.69, 0.72]),
        ]
        .iter()
        .enumerate()
        {
            let width = 523. * t / cycle.total_cycle_s;
            if width > 0. {
                p.rect(offset, 511., width, 14., 0.1, *color, Some(*color));
            }
            offset += width;
            let x = 36. + 132. * i as f64;
            p.rect(x, 490., 6., 6., 0.1, *color, Some(*color));
            p.zh(x + 12., 489., 9., INK, name);
            p.text(x + 12., 472., 10., true, INK, &format!("{t:.2} s"));
        }
        p.section(439., "冷却方案对照");
        let cols = [46., 133., 218., 309., 394., 481.];
        for (x, title) in cols.iter().zip([
            "水路",
            "周期 / s",
            "模壁温差 / °C",
            "顶出温度 / °C",
            "翘曲 / mm",
            "平面度 / mm",
        ]) {
            p.zh(*x, 409., 9., MUTED, title);
        }
        for (i, (name, c, warp)) in [
            ("直钻", &pc.straight, self.straight),
            ("随形", &pc.conformal, self.conformal),
        ]
        .iter()
        .enumerate()
        {
            let y = 385. - i as f64 * 27.;
            let chosen = (i == 0) == direct;
            if chosen {
                p.rect(36., y - 8., 523., 24., 0.3, LIGHT, Some(LIGHT));
            }
            p.zh(
                cols[0],
                y,
                10.,
                if chosen { TEAL } else { INK },
                &format!("{name}{}", if chosen { "  已选" } else { "" }),
            );
            for (x, value) in cols[1..].iter().zip([
                format!("{:.2}", c.total_cycle_s),
                format!("{:.2}", c.mold_wall_delta_c),
                format!("{:.2}", c.center_temperature_c),
                format!("{:.3}", warp.max_warpage_mm),
                format!("{:.3}", warp.flatness_error_mm),
            ]) {
                p.text(*x, y, 10., chosen, INK, &value);
            }
        }
        p.zh(
            36.,
            329.,
            9.,
            MUTED,
            &format!(
                "冷却液入口 {:.1} °C     出口 {:.1} °C     流量 {:.1} L/min     雷诺数 {:.0}",
                cycle.coolant_inlet_c, cycle.coolant_outlet_c, pc.coolant_flow_lpm, cycle.coolant_reynolds
            ),
        );
        p.section(294., "核算条件与结果边界");
        let ccx = w.calculix_comparison.as_ref().map_or_else(
            || "未执行独立位移校核".into(),
            |r| {
                format!(
                    "CalculiX {} 同网格同载荷 · {} 节点 · 位移差 {:.2e} mm",
                    r.version, r.nodes_checked, r.max_vector_error_mm
                )
            },
        );
        let quote = self.prices.map_or_else(
            || "无本批次报价".into(),
            |(piece, tool)| {
                format!(
                    "单件估算 {:.2} 元    内含 {} 套模具共 {:.2} 元的批量摊销",
                    piece,
                    pc.batch_qty.div_ceil(self.mold.tool.capacity(self.mold.cavities)),
                    tool
                )
            },
        );
        let details = [
            (
                "工艺边界",
                format!(
                    "保压压力 {:.2} MPa     压降 {:.2} MPa     冻结温度 {:.1} °C",
                    pc.packing_pressure_mpa, pc.packing_pressure_drop_mpa, pc.freeze_temperature_c
                ),
            ),
            (
                "热平衡",
                format!(
                    "三维有限体积     {} 个单元     相对能量误差 {:.2e}",
                    thermal.active_cells, thermal.relative_energy_error
                ),
            ),
            (
                "结构计算",
                format!(
                    "C3D8I    {} 个单元    {} 个自由度    PCG 残差 {:.2e}",
                    w.hex_element_count, w.dof_count, w.pcg_residual
                ),
            ),
            ("位移复核", ccx),
            ("成本口径", quote),
        ];
        for (i, (label, value)) in details.iter().enumerate() {
            let y = 262. - 24. * i as f64;
            p.zh(36., y, 10., MUTED, label);
            p.zh(118., y, 10., INK, value);
        }
        p.rect(36., 72., 523., 67., 0.3, LIGHT, Some(LIGHT));
        let warning = if self.mold.feed.is_some() {
            "采用所选浇口的表面充模估算。尚未完成三维充模校核。"
        } else {
            "尚未指定浇口。采用等效浇口和均匀初温，周期及报价仅供初选。"
        };
        p.zh(
            47.,
            115.,
            10.,
            if self.mold.feed.is_some() { INK } else { RISK },
            warning,
        );
        p.zh(
            47.,
            92.,
            10.,
            INK,
            if self.original_step {
                "已核对源 STEP。模具寿命、水路可制造性和试模质量仍需现场确认。"
            } else {
                "本件为三角网格重建，仅限评审。交付前需关联源 STEP 并重新复核。"
            },
        );
        Ok(p)
    }

    fn projection(&self, p: &mut PdfCanvas, mesh: &TriMeshMm, plate: Projection<'_>) {
        let [w, h, _] = mesh.span_mm();
        let scale = (455. / w.max(0.001)).min(194. / h.max(0.001));
        let cx = 0.5 * (mesh.bbox_min[0] + mesh.bbox_max[0]);
        let cy = 0.5 * (mesh.bbox_min[1] + mesh.bbox_max[1]);
        let xy = |x: f64, y: f64| (297.5 + (x - cx) * scale, 553. + (y - cy) * scale);
        p.rect(36., 427., 523., 251., 0.5, RULE, Some([0.98, 0.99, 0.99]));
        let curves = project_mesh_orthographic(
            mesh,
            0,
            1,
            2,
            if matches!(plate, Projection::Ejectors) {
                -1.
            } else {
                1.
            },
        );
        for visible in [false, true] {
            for edge in curves.iter().filter(|e| e.visible == visible) {
                let (x, y) = xy(edge.u0, edge.v0);
                let (u, v) = xy(edge.u1, edge.v1);
                p.line(
                    x,
                    y,
                    u,
                    v,
                    if visible { 0.75 } else { 0.4 },
                    if visible { INK } else { RULE },
                    if visible { None } else { Some("2 2") },
                );
            }
        }
        if let Projection::LateFill(fronts) = plate {
            for line in &fronts.meetings {
                let [a, b] = line.endpoints_mm;
                let (x, y) = xy(a[0] as f64, a[1] as f64);
                let (u, v) = xy(b[0] as f64, b[1] as f64);
                p.line(x, y, u, v, 0.8, RISK, None);
            }
        }
        let mut marker = |x: f64, y: f64, r: f64, label: &str, c: Color| {
            let (x, y) = xy(x, y);
            if r == 0. {
                // Vent review points have no specified diameter. Use a
                // leader to keep the label clear of the flow-front line.
                let a = x + if x > 450. { -23. } else { 23. };
                let b = y + if y > 600. { -15. } else { 15. };
                p.line(x, y, a, b, 1., c, None);
                p.circle(x, y, 2., 4., [1.; 3], None);
                p.circle(x, y, 3., 0.9, c, None);
                p.circle(x, y, 0.6, 1.2, c, None);
                p.rect(a - 10., b - 6., 20., 12., 0.2, c, Some(c));
                p.text(
                    a - if label.len() > 2 { 7. } else { 5. },
                    b - 3.,
                    8.,
                    true,
                    [1.; 3],
                    label,
                );
                return;
            }
            let radius = (scale * r).max(2.);
            p.circle(x, y, radius, 1.2, c, None);
            p.line(x - 2., y, x + 2., y, 0.65, c, None);
            p.line(x, y - 2., x, y + 2., 0.65, c, None);
            let tx = if x > 485. {
                x - radius - 20.
            } else {
                x + radius + 4.
            };
            p.text(tx, y + 3., 8., true, c, label);
        };
        if let Projection::LateFill(fronts) = plate {
            for (i, zone) in fronts.vent_review.iter().take(VENTS).enumerate() {
                marker(
                    zone.point_mm[0] as f64,
                    zone.point_mm[1] as f64,
                    0.,
                    &format!("V{}", i + 1),
                    TEAL,
                );
            }
        } else if let Projection::Gates = plate {
            if let Some(feed) = &self.mold.feed {
                for (i, g) in feed.gates.iter().enumerate() {
                    marker(
                        g.point_mm[0] as f64,
                        g.point_mm[1] as f64,
                        0.5 * g.diameter_mm as f64,
                        &format!("P{}", i + 1),
                        BLUE,
                    );
                }
            }
        } else {
            for pin in &self.eject.ejector_pins {
                marker(
                    pin.x as f64,
                    pin.y as f64,
                    pin.dia_mm * 0.5,
                    &format!("E{:02}", pin.pin_id),
                    tone(!pin.whitening_risk && !pin.punching_risk),
                );
            }
        }
        p.text(46., 436., 8., false, MUTED, &format!("XY    {w:.2} x {h:.2} mm"));
    }

    fn ejection(&self, mesh: &TriMeshMm, start: usize) -> PdfCanvas {
        let e = self.eject;
        let mut p = self.sheet("顶针位置与脱模复核");
        p.zh(
            424.,
            761.,
            13.,
            tone(e.ejection_pass),
            if e.ejection_pass {
                "顶出估算通过"
            } else {
                "顶出需复核"
            },
        );
        p.zh(
            36.,
            695.,
            10.,
            INK,
            &format!(
                "零件坐标    沿 Z 轴顶出     顶针 {}/{} 根     脱模力 {:.3} kN     倒扣 {} 处",
                e.ejector_pins.len(),
                e.requested_pin_count,
                e.demold_force_kn,
                e.pocket_count
            ),
        );
        self.projection(&mut p, mesh, Projection::Ejectors);
        p.section(400., "顶针载荷与局部应力");
        let cols = [39., 82., 219., 282., 345., 409., 473.];
        for (x, key) in cols.iter().zip([
            "编号",
            "中心坐标 / mm",
            "直径 / mm",
            "反力 / N",
            "接触 / MPa",
            "剪切 / MPa",
            "局部风险",
        ]) {
            p.zh(*x, 371., 9., MUTED, key)
        }
        if e.ejector_pins.is_empty() {
            p.zh(
                39.,
                345.,
                10.,
                RISK,
                "未找到可用顶针位置。请检查零件接触面和水路间距。",
            );
        }
        for (i, pin) in e.ejector_pins.iter().skip(start).take(PINS).enumerate() {
            let y = 347. - 22. * i as f64;
            if i % 2 == 0 {
                p.rect(36., y - 7., 523., 20., 0.2, LIGHT, Some(LIGHT));
            }
            for (x, value) in cols.iter().zip([
                format!("E{:02}", pin.pin_id),
                format!("{:.2} / {:.2} / {:.2}", pin.x, pin.y, pin.z),
                format!("{:.1}", pin.dia_mm),
                format!("{:.2}", pin.load_n),
                format!("{:.2}", pin.stress_mpa),
                format!("{:.2}", pin.punching_shear_mpa),
            ]) {
                p.text(*x, y, 9., false, INK, &value)
            }
            let risk = match (pin.whitening_risk, pin.punching_risk) {
                (false, false) => "未超限",
                (true, true) => "顶白与顶穿",
                (true, false) => "顶白",
                (false, true) => "顶穿",
            };
            p.zh(
                cols[6],
                y,
                9.,
                tone(!pin.punching_risk && !pin.whitening_risk),
                risk,
            );
        }
        p.line(36., 160., 559., 160., 0.5, RULE, None);
        p.zh(
            36.,
            139.,
            10.,
            INK,
            &format!(
                "接触应力上限 {:.2} MPa    剪切上限 {:.2} MPa    顶白 {} 处    顶穿 {} 处",
                e.allowable_pin_stress_mpa,
                e.allowable_shear_mpa,
                e.whitening_risk_count,
                e.punching_risk_count
            ),
        );
        p.zh(
            36.,
            116.,
            10.,
            tone(e.reactions_balanced),
            if e.reactions_balanced {
                "顶出反力与力矩平衡。"
            } else {
                "反力或力矩未平衡，请重新布置顶针。"
            },
        );
        p.zh(
            36.,
            93.,
            10.,
            tone(e.direct_pull_clear),
            if e.direct_pull_clear {
                "当前开模方向未检出直出倒扣。"
            } else {
                "存在倒扣，不能直接脱模。请复核分型面、滑块方向和抽芯行程。"
            },
        );
        p.zh(
            36.,
            71.,
            9.,
            MUTED,
            "位置图为零件平面投影，坐标采用装配坐标系。标记最小半径仅供辨认，实际直径以表内数值为准。",
        );
        p
    }

    fn gates(&self, mesh: &TriMeshMm) -> Result<PdfCanvas, String> {
        let mut p = self.sheet("浇口布置与充模对照");
        let feed = self.mold.feed.as_ref().ok_or("No gate layout")?;
        if self.estimates.len() != 4
            || feed.candidate >= 4
            || self.estimates.iter().enumerate().any(|(i, m)| {
                m.candidate != i
                    || m.material_id != self.packing.material_id
                    || m.cavities != self.mold.cavities
            })
        {
            return Err("Gate comparison and cooling selection disagree".into());
        }
        let active = &self.estimates[feed.candidate];
        p.text(
            440.,
            761.,
            14.,
            true,
            BLUE,
            &format!("G{}   /   {} gates", feed.candidate, feed.gates.len()),
        );
        p.zh(36.,695.,10.,INK,&format!("表面充模估算    流道 {:.2} 立方厘米    最低前沿温度 {:.1} °C    合模力 {:.2} t    焊接线 {:.2} mm",
            active.runner_cm3,active.lowest_front_c,active.clamp_t,active.weld_length_mm));
        self.projection(&mut p, mesh, Projection::Gates);
        p.section(400., "四组浇口对照");
        let cols = [39., 98., 186., 272., 359., 464.];
        for (x, title) in cols.iter().zip([
            "方案",
            "充模 / s",
            "压力 / MPa",
            "周期 / s",
            "单件 / 元",
            "工艺提示",
        ]) {
            p.zh(*x, 372., 9., MUTED, title)
        }
        for (i, m) in self.estimates.iter().enumerate() {
            let y = 349. - 21. * i as f64;
            let current = i == feed.candidate;
            if current {
                p.rect(36., y - 7., 523., 20., 0.2, LIGHT, Some(LIGHT));
            }
            for (x, value) in cols.iter().zip([
                format!("G{i}"),
                format!("{:.3}", m.arrival_max_s),
                format!("{:.2}", m.pressure_mpa),
                format!("{:.2}", m.cycle_s),
                format!("{:.2}", m.piece_cny),
            ]) {
                p.text(*x, y, 10., current, if current { TEAL } else { INK }, &value);
            }
            p.zh(
                cols[5],
                y,
                9.,
                tone(m.warning.is_empty()),
                if m.warning.is_empty() {
                    "未触发警示"
                } else {
                    "有风险"
                },
            );
        }
        p.zh(
            36.,
            261.,
            9.,
            MUTED,
            "单件费用未计入模具摊销。充模结果来自表面网格，请结合三维流动分析及试模数据复核。",
        );
        p.section(223., "所选方案坐标");
        let cols = [39., 103., 181., 258., 337., 411., 494.];
        for (x, key) in cols.iter().zip([
            "浇口",
            "X / mm",
            "Y / mm",
            "Z / mm",
            "直径 / mm",
            "延迟 / s",
            "三角面",
        ]) {
            p.zh(*x, 195., 9., MUTED, key)
        }
        for (i, g) in feed.gates.iter().enumerate() {
            let [x, y, z] = g.point_mm;
            let y0 = 172. - 21. * i as f64;
            for (u, item) in cols.iter().zip([
                format!("P{}", i + 1),
                format!("{x:.3}"),
                format!("{y:.3}"),
                format!("{z:.3}"),
                format!("{:.2}", g.diameter_mm),
                format!("{:.3}", g.delay_s),
                g.face.to_string(),
            ]) {
                p.text(*u, y0, 9., false, INK, &item);
            }
        }
        Ok(p)
    }

    fn late_fill(&self, mesh: &TriMeshMm) -> Result<PdfCanvas, String> {
        let feed = self.mold.feed.as_ref().ok_or("Gate locations missing")?;
        let result = self.fronts.ok_or("Missing fill-front analysis")?;
        let estimate = self.estimates.get(feed.candidate).ok_or("Unknown gate layout")?;
        if result.vent_review.is_empty() || result.length_mm() != estimate.weld_length_mm {
            return Err("Gate map disagrees with arrival times".into());
        }
        let mut p = self.sheet("汇合线与排气位置复核");
        p.text(
            425.,
            761.,
            12.,
            true,
            BLUE,
            &format!("G{}     /     {:.3} s", feed.candidate, estimate.arrival_max_s),
        );
        p.zh(
            36.,
            695.,
            10.,
            INK,
            &format!(
                "不同浇口汇合线 {:.2} mm    最后 10% 充模时间 {:.3} 至 {:.3} s    共 {} 个晚填区",
                result.length_mm(),
                result.late_start_s,
                estimate.arrival_max_s,
                result.vent_review.len()
            ),
        );
        self.projection(&mut p, mesh, Projection::LateFill(result));
        p.section(400., "末填点     零件坐标，按晚填区面积排序");
        let cols = [39., 86., 165., 238., 312., 393., 475.];
        for (x, key) in cols.iter().zip([
            "标记",
            "X / mm",
            "Y / mm",
            "Z / mm",
            "到达 / s",
            "面积 / mm²",
            "原网格面",
        ]) {
            p.zh(*x, 375., 9., MUTED, key)
        }
        for (i, z) in result.vent_review.iter().take(VENTS).enumerate() {
            let y = 356. - 19. * i as f64;
            if i % 2 == 0 {
                p.rect(36., y - 5., 523., 18., 0.1, LIGHT, Some(LIGHT));
            }
            let [x, b, c] = z.point_mm;
            for (u, item) in cols.iter().zip([
                format!("V{}", i + 1),
                format!("{x:.3}"),
                format!("{b:.3}"),
                format!("{c:.3}"),
                format!("{:.4}", z.arrival_s),
                format!("{:.2}", z.area_mm2),
                z.face.to_string(),
            ]) {
                p.text(*u, y, 9., false, INK, &item);
            }
        }
        p.zh(
            36.,
            109.,
            9.,
            INK,
            "红线为不同浇口的交界。V 为末填点。投影包含背面，请按 Z 坐标及原网格面号复核。",
        );
        p.zh(
            36.,
            91.,
            9.,
            MUTED,
            "本页列出面积最大的 12 区以内。完整坐标、时刻与交界线段见同件的 _fill.json。",
        );
        p.zh(
            36.,
            73.,
            9.,
            RISK,
            "表面估算未求解气体压力或熔接强度。排气槽位置与尺寸需结合模具和试模结果确定。",
        );
        Ok(p)
    }

    pub(crate) fn write(&self, mesh: &Path, path: &Path) -> Result<bool, String> {
        let model = load_tri_mesh_mm(mesh)?;
        let mut pages = vec![self.overview()?];
        if self.mold.feed.is_some() {
            pages.push(self.gates(&model)?);
            pages.push(self.late_fill(&model)?);
        }
        let count = self.eject.ejector_pins.len();
        for i in (0..count.max(1)).step_by(PINS) {
            pages.push(self.ejection(&model, i));
        }
        let total = pages.len();
        for (i, page) in pages.iter_mut().enumerate() {
            page.text(514., 34., 9., true, INK, &format!("{:02} / {total:02}", i + 1));
        }
        let bytes = PdfCanvas::document(&pages);
        std::fs::write(path, &bytes).map_err(|e| e.to_string())?;
        let saved = std::fs::read(path).map_err(|e| e.to_string())?;
        Ok(bytes == saved && validate_drawing_pdf(&saved, total))
    }
}
const PINS: usize = 9;
const VENTS: usize = 12;
