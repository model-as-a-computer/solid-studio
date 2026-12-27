//! Legend and annotation layout.

use super::*;

pub(super) fn draw_legend_box(v: &mut DrawVector, x: f32, y: f32, w: f32, h: f32) {
    v.clear();
    v.rounded_rect(x, y, w, h, 6.0);
    v.set_color_hex(0x1d1f26, 0.93);
    v.fill();
    v.clear();
    v.rounded_rect(x, y, w, h, 6.0);
    v.set_color_hex(0x3a3d4a, 0.85);
    v.stroke(1.0);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_callout_card(
    v: &mut DrawVector,
    labels: &mut Vec<(f32, f32, String, u32, f32)>,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
    accent: u32,
    title: String,
    sub: String,
) {
    let ex = bx;
    let ey = by + bh * 0.5;
    v.clear();
    v.move_to(ax, ay);
    v.line_to(ex - 16.0, ey);
    v.line_to(ex, ey);
    v.set_color_hex(0x0f1014, 0.85);
    v.stroke(3.4);
    v.clear();
    v.move_to(ax, ay);
    v.line_to(ex - 16.0, ey);
    v.line_to(ex, ey);
    v.set_color_hex(accent, 0.95);
    v.stroke(1.4);

    v.clear();
    v.circle(ax, ay, 4.2);
    v.set_color_hex(0x14161c, 1.0);
    v.fill();
    v.clear();
    v.circle(ax, ay, 4.2);
    v.set_color_hex(accent, 1.0);
    v.stroke(1.5);

    v.clear();
    v.rounded_rect(bx, by, bw, bh, 5.5);
    v.set_color_hex(0x1d2027, 0.94);
    v.fill();
    v.clear();
    v.rounded_rect(bx, by, bw, bh, 5.5);
    v.set_color_hex(accent, 0.78);
    v.stroke(1.1);
    labels.push((bx + 10.0, by + 8.0, title, accent, 8.2));
    labels.push((bx + 10.0, by + 23.0, sub, 0xc8ceda, 7.6));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_callout_card_left(
    v: &mut DrawVector,
    labels: &mut Vec<(f32, f32, String, u32, f32)>,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
    accent: u32,
    title: String,
    sub: String,
) {
    let ex = bx + bw;
    let ey = by + bh * 0.5;
    v.clear();
    v.move_to(ax, ay);
    v.line_to(ex + 16.0, ey);
    v.line_to(ex, ey);
    v.set_color_hex(0x0f1014, 0.85);
    v.stroke(3.4);
    v.clear();
    v.move_to(ax, ay);
    v.line_to(ex + 16.0, ey);
    v.line_to(ex, ey);
    v.set_color_hex(accent, 0.95);
    v.stroke(1.4);

    v.clear();
    v.circle(ax, ay, 4.2);
    v.set_color_hex(0x14161c, 1.0);
    v.fill();
    v.clear();
    v.circle(ax, ay, 4.2);
    v.set_color_hex(accent, 1.0);
    v.stroke(1.5);

    v.clear();
    v.rounded_rect(bx, by, bw, bh, 5.5);
    v.set_color_hex(0x1d2027, 0.94);
    v.fill();
    v.clear();
    v.rounded_rect(bx, by, bw, bh, 5.5);
    v.set_color_hex(accent, 0.78);
    v.stroke(1.1);
    labels.push((bx + 10.0, by + 8.0, title, accent, 8.2));
    labels.push((bx + 10.0, by + 23.0, sub, 0xc8ceda, 7.6));
}

pub(super) fn truncate_cn(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let t: String = s.chars().take(max_chars).collect();
        format!("{t}…")
    }
}
