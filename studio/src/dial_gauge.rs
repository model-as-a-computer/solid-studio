//! Native Makepad GPU Tactile Dial-Gauge Widget (`TactileDialGauge`, ADR-21 / `LD-21`).
//!
//! Floats cleanly over the bottom-right corner of the `WallSizing3D` viewport and renders
//! a precision mechanical deflection dial gauge driven by the exact same `WallSizingResult`
//! deflection value (`mm`) as the 3D scene — zero duplicated truth, Retina crispness.

use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    // Analytic SDF primitive for TactileDialGauge:
    //   u_params.x == 0.0 -> Rounded box (y = radius, z = border_px)
    //   u_params.x == 1.0 -> Anti-aliased line segment u_seg.xy -> u_seg.zw (y = half_w)
    //   u_params.x == 2.0 -> Smooth circle / ring (y = radius_px, z = stroke_px)
    mod.draw.DrawDialPrim = mod.std.set_type_default() do #(DrawDialPrim::script_shader(vm)){
        ..mod.draw.DrawQuad

        pixel: fn() {
            let p = self.pos * self.rect_size
            let mode = self.u_params.x

            if mode < 0.5 {
                let rad = self.u_params.y
                let bw = self.u_params.z
                let half = self.rect_size * 0.5
                let q = abs(p - half) - (half - vec2(rad, rad))
                let d = length(max(q, vec2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - rad
                let fill_a = 1.0 - smoothstep(-0.7, 0.7, d)
                if bw > 0.05 {
                    let inner_a = 1.0 - smoothstep(-0.7, 0.7, d + bw)
                    let border_a = clamp(fill_a - inner_a, 0.0, 1.0)
                    let rgb = mix(self.u_color.xyz, self.u_border.xyz, border_a)
                    let a = max(self.u_color.w * fill_a, self.u_border.w * border_a)
                    return vec4(rgb * a, a)
                }
                let a = self.u_color.w * fill_a
                return vec4(self.u_color.xyz * a, a)
            }

            if mode < 1.5 {
                let a_pt = self.u_seg.xy
                let b_pt = self.u_seg.zw
                let ab = b_pt - a_pt
                let denom = max(dot(ab, ab), 0.0001)
                let h = clamp(dot(p - a_pt, ab) / denom, 0.0, 1.0)
                let dist = length(p - a_pt - ab * h)
                let half_w = self.u_params.y
                let cov = 1.0 - smoothstep(half_w - 0.65, half_w + 0.65, dist)
                let alpha = self.u_color.w * cov
                return vec4(self.u_color.xyz * alpha, alpha)
            }

            let center = self.rect_size * 0.5
            let rad = self.u_params.y
            let stroke_w = self.u_params.z
            let d = length(p - center) - rad
            if stroke_w > 0.05 {
                let cov = 1.0 - smoothstep(stroke_w * 0.5 - 0.65, stroke_w * 0.5 + 0.65, abs(d))
                let alpha = self.u_color.w * cov
                return vec4(self.u_color.xyz * alpha, alpha)
            }
            let cov = 1.0 - smoothstep(-0.65, 0.65, d)
            let alpha = self.u_color.w * cov
            return vec4(self.u_color.xyz * alpha, alpha)
        }
    }

    mod.widgets.TactileDialGaugeBase = #(TactileDialGauge::register_widget(vm))
    mod.widgets.TactileDialGauge = set_type_default() do mod.widgets.TactileDialGaugeBase{
        width: 176
        height: 174
        draw_text +: {
            color: #xe4e8f0
            text_style: theme.font_regular{ font_size: 8.5 }
        }
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawDialPrim {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    u_color: Vec4f,
    #[live]
    u_border: Vec4f,
    #[live]
    u_seg: Vec4f,
    #[live]
    u_params: Vec4f,
}

fn hex_v4(hex: u32, a: f32) -> Vec4f {
    vec4(
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
        a,
    )
}

#[derive(Clone, Debug)]
pub struct DialGaugeData {
    pub value_mm: f32,
    pub ghost_mm: f32,
    pub max_mm: f32,
    pub scale_max_mm: f32,
    pub safety_factor: f32,
    pub process_tag: String,
    pub eliminated: bool,
}

impl Default for DialGaugeData {
    fn default() -> Self {
        Self {
            value_mm: 0.62,
            ghost_mm: 1.85,
            max_mm: 1.00,
            scale_max_mm: 2.00,
            safety_factor: 2.7,
            process_tag: "SLS PA12-GF".to_string(),
            eliminated: false,
        }
    }
}

/// Map a deflection reading `v` onto a 220° dial sweep (`200°` left-bottom -> `-20°` right-bottom
/// in screen coordinates where +Y points downward).
pub fn dial_angle_rad(value_mm: f32, scale_max_mm: f32) -> f32 {
    let denom = scale_max_mm.max(0.2);
    let frac = (value_mm / denom).clamp(0.0, 1.0);
    // Start at 160° (lower-left in screen space: cos<0, sin>0) and sweep clockwise 220° to 380° (lower-right: cos>0, sin>0)
    let deg = 160.0 + frac * 220.0;
    deg.to_radians()
}

#[derive(Script, ScriptHook, Widget)]
pub struct TactileDialGauge {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[rust]
    area: Area,
    #[redraw]
    #[live]
    draw_prim: DrawDialPrim,
    #[redraw]
    #[live]
    draw_text: DrawText,
    #[rust]
    data: DialGaugeData,
}

impl TactileDialGauge {
    pub fn set_data(&mut self, cx: &mut Cx, data: DialGaugeData) {
        self.data = data;
        self.area.redraw(cx);
    }

    fn draw_box(
        &mut self,
        cx: &mut Cx2d,
        r: [f32; 4],
        radius: f32,
        fill: Vec4f,
        border: Vec4f,
        border_px: f32,
    ) {
        self.draw_prim.u_color = fill;
        self.draw_prim.u_border = border;
        self.draw_prim.u_seg = vec4(0.0, 0.0, 0.0, 0.0);
        self.draw_prim.u_params = vec4(0.0, radius, border_px, 0.0);
        self.draw_prim.draw_abs(
            cx,
            Rect {
                pos: dvec2(r[0] as f64, r[1] as f64),
                size: dvec2(r[2] as f64, r[3] as f64),
            },
        );
    }

    fn draw_seg(
        &mut self,
        cx: &mut Cx2d,
        p0: [f32; 2],
        p1: [f32; 2],
        width_px: f32,
        color: Vec4f,
    ) {
        let pad = (width_px * 0.5 + 2.0).max(2.5);
        let min_x = p0[0].min(p1[0]) - pad;
        let min_y = p0[1].min(p1[1]) - pad;
        let max_x = p0[0].max(p1[0]) + pad;
        let max_y = p0[1].max(p1[1]) + pad;
        self.draw_prim.u_color = color;
        self.draw_prim.u_border = vec4(0.0, 0.0, 0.0, 0.0);
        self.draw_prim.u_seg = vec4(p0[0] - min_x, p0[1] - min_y, p1[0] - min_x, p1[1] - min_y);
        self.draw_prim.u_params = vec4(1.0, (width_px * 0.5).max(0.6), 0.0, 0.0);
        self.draw_prim.draw_abs(
            cx,
            Rect {
                pos: dvec2(min_x as f64, min_y as f64),
                size: dvec2((max_x - min_x) as f64, (max_y - min_y) as f64),
            },
        );
    }

    fn draw_circle(
        &mut self,
        cx: &mut Cx2d,
        center: [f32; 2],
        radius: f32,
        stroke_px: f32,
        color: Vec4f,
    ) {
        let pad = radius + stroke_px * 0.5 + 2.0;
        self.draw_prim.u_color = color;
        self.draw_prim.u_border = vec4(0.0, 0.0, 0.0, 0.0);
        self.draw_prim.u_seg = vec4(0.0, 0.0, 0.0, 0.0);
        self.draw_prim.u_params = vec4(2.0, radius, stroke_px, 0.0);
        self.draw_prim.draw_abs(
            cx,
            Rect {
                pos: dvec2((center[0] - pad) as f64, (center[1] - pad) as f64),
                size: dvec2((pad * 2.0) as f64, (pad * 2.0) as f64),
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_arc(
        &mut self,
        cx: &mut Cx2d,
        center: [f32; 2],
        radius: f32,
        a0: f32,
        a1: f32,
        steps: usize,
        width_px: f32,
        color: Vec4f,
    ) {
        let n = steps.max(4);
        let mut prev = [center[0] + radius * a0.cos(), center[1] + radius * a0.sin()];
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let a = a0 + (a1 - a0) * t;
            let cur = [center[0] + radius * a.cos(), center[1] + radius * a.sin()];
            self.draw_seg(cx, prev, cur, width_px, color);
            prev = cur;
        }
    }
}

impl Widget for TactileDialGauge {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        if rect.size.x < 60.0 || rect.size.y < 60.0 {
            return DrawStep::done();
        }

        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        let is_pass = !self.data.eliminated && self.data.value_mm <= self.data.max_mm;
        let accent_hex = if is_pass { 0x4cd98a } else { 0xf07368 };

        // 1. Dark glass precision instrument chassis
        self.draw_box(
            cx,
            [ox, oy, rw, rh],
            9.0,
            hex_v4(0x181b23, 0.94),
            hex_v4(if is_pass { 0x3b6e59 } else { 0x7c3e3e }, 0.95),
            1.1,
        );
        self.area = self.draw_prim.area();

        let cx_pt = ox + rw * 0.5;
        let cy_pt = oy + 82.0;
        let r_dial = (rw * 0.34).min(52.0);
        let scale_max = self.data.scale_max_mm.max(self.data.max_mm * 1.8).max(1.5);

        // 2. Dial face backing circle
        self.draw_circle(cx, [cx_pt, cy_pt], r_dial + 6.0, 0.0, hex_v4(0x11141a, 0.95));
        self.draw_circle(cx, [cx_pt, cy_pt], r_dial + 6.0, 1.0, hex_v4(0x2f3544, 0.90));

        // 3. Safe emerald zone arc (0 .. max_mm) + danger coral arc (max_mm .. scale_max)
        let a_start = dial_angle_rad(0.0, scale_max);
        let a_limit = dial_angle_rad(self.data.max_mm, scale_max);
        let a_end = dial_angle_rad(scale_max, scale_max);

        self.draw_arc(cx, [cx_pt, cy_pt], r_dial - 3.0, a_start, a_limit, 22, 6.2, hex_v4(0x3bc97c, 0.92));
        self.draw_arc(cx, [cx_pt, cy_pt], r_dial - 3.0, a_limit, a_end, 18, 6.2, hex_v4(0xd96459, 0.88));

        // 4. Radial tick marks (0, 25%, 50%, 75%, 100%)
        for i in 0..=8 {
            let v = scale_max * (i as f32 / 8.0);
            let a = dial_angle_rad(v, scale_max);
            let major = i % 2 == 0;
            let r_in = r_dial - if major { 12.5 } else { 9.5 };
            let r_out = r_dial + 1.0;
            self.draw_seg(
                cx,
                [cx_pt + r_in * a.cos(), cy_pt + r_in * a.sin()],
                [cx_pt + r_out * a.cos(), cy_pt + r_out * a.sin()],
                if major { 1.5 } else { 1.0 },
                hex_v4(if major { 0xcdd4e2 } else { 0x6f778c }, 0.90),
            );
        }

        // 5. Ghost un-sized thin-wall needle (faint coral dashed)
        let a_ghost = dial_angle_rad(self.data.ghost_mm, scale_max);
        let g_r = r_dial - 9.0;
        self.draw_seg(
            cx,
            [cx_pt + 8.0 * a_ghost.cos(), cy_pt + 8.0 * a_ghost.sin()],
            [cx_pt + g_r * 0.55 * a_ghost.cos(), cy_pt + g_r * 0.55 * a_ghost.sin()],
            1.6,
            hex_v4(0xf07368, 0.55),
        );
        self.draw_seg(
            cx,
            [cx_pt + g_r * 0.68 * a_ghost.cos(), cy_pt + g_r * 0.68 * a_ghost.sin()],
            [cx_pt + g_r * a_ghost.cos(), cy_pt + g_r * a_ghost.sin()],
            1.6,
            hex_v4(0xf07368, 0.55),
        );

        // 6. Live solid precision needle driven by exact same deflection as 3D viewport!
        let a_val = dial_angle_rad(self.data.value_mm, scale_max);
        let n_tip = [cx_pt + (r_dial - 8.0) * a_val.cos(), cy_pt + (r_dial - 8.0) * a_val.sin()];
        let n_tail = [cx_pt - 9.0 * a_val.cos(), cy_pt - 9.0 * a_val.sin()];
        self.draw_seg(cx, n_tail, n_tip, 2.5, hex_v4(accent_hex, 1.0));
        self.draw_circle(cx, [cx_pt, cy_pt], 5.2, 0.0, hex_v4(0x282d38, 1.0));
        self.draw_circle(cx, [cx_pt, cy_pt], 3.0, 0.0, hex_v4(accent_hex, 1.0));

        // 7. Crisp instrument header & live readouts
        self.draw_text.text_style.font_size = 8.4;
        self.draw_text.color = hex_v4(0xb7bfcf, 1.0);
        self.draw_text.draw_abs(
            cx,
            dvec2((ox + 12.0) as f64, (oy + 8.0) as f64),
            "位移表 · 静载",
        );

        // Tick min/max annotations
        self.draw_text.text_style.font_size = 7.0;
        self.draw_text.color = hex_v4(0x8891a6, 1.0);
        self.draw_text.draw_abs(cx, dvec2((cx_pt - r_dial - 8.0) as f64, (cy_pt + 20.0) as f64), "0");
        self.draw_text.draw_abs(
            cx,
            dvec2((cx_pt + r_dial - 8.0) as f64, (cy_pt + 20.0) as f64),
            &format!("{:.1}", scale_max),
        );

        // Big live deflection readout
        self.draw_text.text_style.font_size = 13.5;
        self.draw_text.color = hex_v4(accent_hex, 1.0);
        self.draw_text.draw_abs(
            cx,
            dvec2((cx_pt - 34.0) as f64, (cy_pt + 16.0) as f64),
            &format!("{:.3} mm", self.data.value_mm),
        );

        // Limit badge pill
        self.draw_box(
            cx,
            [ox + 14.0, oy + rh - 44.0, rw - 28.0, 20.0],
            4.5,
            hex_v4(if is_pass { 0x162b21 } else { 0x331c1e }, 0.95),
            hex_v4(accent_hex, 0.72),
            0.9,
        );
        self.draw_text.text_style.font_size = 7.8;
        self.draw_text.color = hex_v4(if is_pass { 0x7ef0ad } else { 0xffa69e }, 1.0);
        let status = if is_pass {
            format!("上限 {:.2} mm ✓ · 安全 {:.1}×", self.data.max_mm, self.data.safety_factor)
        } else {
            format!("未达标 · {:.2}× / 限 {:.2} mm",self.data.safety_factor,self.data.max_mm)
        };
        self.draw_text.draw_abs(
            cx,
            dvec2((ox + 21.0) as f64, (oy + rh - 39.5) as f64),
            &status,
        );

        // Bottom ghost comparison caption
        self.draw_text.text_style.font_size = 7.2;
        self.draw_text.color = hex_v4(0x98a1b5, 1.0);
        self.draw_text.draw_abs(
            cx,
            dvec2((ox + 14.0) as f64, (oy + rh - 18.0) as f64),
            &format!("原件 {:.2}mm · {}", self.data.ghost_mm, self.data.process_tag),
        );

        DrawStep::done()
    }

    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dial_angle_interpolates_and_clamps_cleanly() {
        let a0 = dial_angle_rad(0.0, 2.0);
        let a_mid = dial_angle_rad(1.0, 2.0);
        let a_max = dial_angle_rad(2.0, 2.0);
        let a_over = dial_angle_rad(9.9, 2.0);
        assert!(a_mid > a0 && a_max > a_mid);
        assert!((a_max - a_over).abs() < 1e-5);
    }
}
