//! Render the same two projected layers used by the A4 operation pages.
use super::*;
use crate::v3_engine::GuideOperation;
use solid_ingest::assembly::guide::Entry;

fn notes(entry: &Entry) -> Vec<(String, u32)> {
    let mut rows = vec![];
    let navy = 0x1e3a8a;
    let gray = 0x334155;
    if let Some(j) = &entry.joint {
        let kind = match j.kind.as_str() {
            "fixed" => "固定",
            "revolute" => "转动",
            "continuous" => "连续回转",
            "prismatic" => "滑动",
            _ => &j.kind,
        };
        rows.push((format!("{} · {kind}", j.name), navy));
        rows.push((format!("{} → {}", j.parent, entry.link), gray));
        let [x, y, z] = j.pivot_mm;
        rows.push((format!("原点 XYZ   {x:.2}   {y:.2}   {z:.2} mm"), gray));
        if let Some([a, b, c]) = j.axis_world {
            let range = if j.coupled {
                "联动待核".into()
            } else if let Some([lo, hi]) = j.travel {
                format!("{lo:.2} 至 {hi:.2} {}", if j.units == "deg" { "°" } else { "mm" })
            } else if j.kind == "continuous" {
                "连续回转".into()
            } else {
                "限位待核".into()
            };
            rows.push((format!("轴向   {a:.2}   {b:.2}   {c:.2}  ·  {range}"), gray));
        } else {
            let [a, b, c] = j.relative_rpy_deg;
            rows.push((format!("相对转角 RPY   {a:.2}°   {b:.2}°   {c:.2}°"), gray));
        }
        let basis = if entry.members.is_empty() {
            "仅坐标系，无零件"
        } else if j.parent_members.is_empty() {
            "上级为坐标系"
        } else {
            "核对零位与对中"
        };
        rows.push((
            format!("先核对第 {} 步 · {basis}", entry.parent_operation.unwrap_or(0)),
            0x0f766e,
        ));
    } else {
        rows.push((format!("建立基准 · {}", entry.link), navy));
        rows.push(("按原始装配坐标复核原点与朝向".into(), gray));
        rows.push((format!("{} 个可见实体", entry.members.len()), gray));
    }
    rows
}

impl IsoDrawingView {
    fn guide_text(&mut self, cx: &mut Cx2d, x: f32, y: f32, width: f32, size: f32, hex: u32, line: &str) {
        self.draw_text.text_style.font_size = size;
        self.draw_text.color = hex_v4(hex, 1.);
        cell(&mut self.draw_text, cx, x, y, width, line);
    }
    pub(super) fn draw_operation(
        &mut self,
        cx: &mut Cx2d,
        ox: f32,
        oy: f32,
        rw: f32,
        rh: f32,
        page: &GuideOperation,
    ) {
        let left = ox + 20.;
        let width = (rw - 40.).max(100.);
        self.guide_text(
            cx,
            left,
            oy + 18.,
            width,
            11.5,
            0x0f172a,
            &format!(
                "装配顺序  {:02} / {:02}  ·  {}",
                page.index + 1,
                page.total,
                self.drawing.project_name
            ),
        );
        self.guide_text(
            cx,
            left,
            oy + 40.,
            width,
            8.0,
            0x475569,
            "按关节层级复核 · 绿色为上级，蓝色为当前件，橙色十字为关节原点",
        );
        let h = (rh - 110.) / page.rows.len().max(1) as f32 - 8.;
        for (r, (entry, detail)) in page.rows.iter().enumerate() {
            let top = oy + 69. + (h + 8.) * r as f32;
            self.draw_box(
                cx,
                [left, top, width, h],
                5.,
                hex_v4(0xffffff, 1.),
                hex_v4(0xcbd5e1, 1.),
                1.,
            );
            let side = (h - 20.).min(width * 0.24).min(221.).max(12.);
            let mut lines = notes(entry);
            let mut tx = left + 12.;
            if let Some(pair) = detail {
                let y = top + 0.5 * (h - side);
                for j in 0..2 {
                    let x = left + 10. + (side + 9.) * j as f32;
                    self.draw_box(
                        cx,
                        [x, y, side, side],
                        3.,
                        hex_v4(0xf4f7fb, 1.),
                        hex_v4(0xdbe4f0, 1.),
                        0.8,
                    );
                    let screen = |[a, b]: [f32; 2]| [x + 3. + a * (side - 6.), y + 3. + b * (side - 6.)];
                    for (layer, ink) in [(pair.parent.as_ref(), 0x0a766c), (pair.child.as_ref(), 0x164cb2)] {
                        let Some(layer) = layer else { continue };
                        let edges = if j == 0 {
                            layer.overview.as_slice()
                        } else {
                            &layer.enlarged
                        };
                        for &(a, b) in edges {
                            self.draw_seg(
                                cx,
                                screen(a),
                                screen(b),
                                if j == 0 { 0.80 } else { 1.1 },
                                hex_v4(ink, 0.94),
                            );
                        }
                    }
                    if j == 0 {
                        let [u, v] = pair.window;
                        let [a, b] = screen([(u - 0.125).max(0.), (v - 0.125).max(0.)]);
                        let [c, d] = screen([(u + 0.125).min(1.), (v + 0.125).min(1.)]);
                        self.draw_box(
                            cx,
                            [a, b, c - a, d - b],
                            0.,
                            hex_v4(0xe57c18, 0.08),
                            hex_v4(0xd97706, 1.),
                            1.2,
                        );
                    }
                    if entry.joint.is_some() {
                        let [a, b] = screen(if j == 0 { pair.window } else { [0.5, 0.5] });
                        self.draw_seg(cx, [a - 5., b], [a + 5., b], 1.6, hex_v4(0xea580c, 1.));
                        self.draw_seg(cx, [a, b - 5.], [a, b + 5.], 1.6, hex_v4(0xea580c, 1.));
                    }
                }
                tx += side * 2. + 18.;
                lines.push((
                    format!("{} · 4× 局部 · 视野 {:.2} mm", pair.plane, pair.field_mm),
                    0x0f766e,
                ));
            }
            let gap = ((h - 12.) / lines.len() as f32).clamp(11., 24.);
            let y = top + (h - gap * lines.len() as f32) * 0.5;
            for (i, (value, color)) in lines.iter().enumerate() {
                let size = if i == 0 && gap >= 18. {
                    9.4
                } else if gap >= 15. {
                    8.2
                } else {
                    6.7
                };
                self.guide_text(
                    cx,
                    tx,
                    y + i as f32 * gap,
                    width + left - tx - 6.,
                    size,
                    *color,
                    value,
                );
            }
        }
        self.guide_text(
            cx,
            left,
            oy + rh - 33.,
            width,
            7.9,
            0x995116,
            "装配前需另核插入路径、紧固、扭矩与工装可达性。",
        );
    }
}
