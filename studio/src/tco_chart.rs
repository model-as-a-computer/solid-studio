//! Interactive Native Makepad GPU SDF Log-Scale TCO Crossover Chart (`TcoCrossoverChart`)
//! matching `LD-18` (ADR-18 `2 Allocate` Global Batch & Cost-Driven Process Allocator).
//!
//! Renders 3 live mathematical TCO curves across `50 -> 5,000 台` on a logarithmic X-axis using
//! `DrawQuad`-backed analytic SDF primitives (`DrawTcoPrim`) so deferred `Fill` layout alignment
//! works cleanly on Frame 1 with razor-sharp Retina anti-aliasing:
//! - Dashed Warm Amber: Zero-Mold Prototyping (`零开模试产`)
//! - Luminous Emerald: Hybrid Aluminum Mold (`当前混搭 7075 铝模 ★`) with active batch dot
//! - Crisp Cobalt: All-Steel Permanent Mold (`718H 全钢模`) with crossover markers
//! - Dashed Coral Redline: Target unit cost ceiling
//!
//! Clicking any X position snaps `batch_qty` cleanly to `50 / 200 / 1,000 / 5,000`.

use crate::model::{format_cny, GlobalStrategy, TcoAnalysis};
use makepad_widgets::*;
use crate::state::{TradeAxis,TradePlot};
#[path="trade_plot.rs"]
mod trade_plot;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    // Analytic SDF primitive inheriting DrawQuad so Makepad turtle alignment shifts it cleanly
    // on Frame 1 even underneath deferred `height: Fill` viewports.
    //   u_params.x == 0.0 -> Rounded box (u_params.y = radius, u_params.z = border_px)
    //   u_params.x == 1.0 -> Anti-aliased line segment from u_seg.xy to u_seg.zw (u_params.y = half_width_px)
    //   u_params.x == 2.0 -> Smooth circle / ring (u_params.y = radius_px, u_params.z = stroke_px; z==0 => filled)
    mod.draw.DrawTcoPrim = mod.std.set_type_default() do #(DrawTcoPrim::script_shader(vm)){
        ..mod.draw.DrawQuad

        pixel: fn() {
            let p = self.pos * self.rect_size
            let mode = self.u_params.x

            // Mode 0: Rounded card / pill with fill + optional crisp border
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

            // Mode 1: Crisp anti-aliased line segment (capsule SDF)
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

            // Mode 2: Smooth circle fill or stroked ring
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

    mod.widgets.TcoCrossoverChartBase = #(TcoCrossoverChart::register_widget(vm))
    mod.widgets.TcoCrossoverChart = set_type_default() do mod.widgets.TcoCrossoverChartBase{
        width: Fill
        height: Fill
        draw_text +: {
            color: #xd4d8e4
            text_style: theme.font_regular{ font_size: 8.2 }
        }
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawTcoPrim {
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

fn hex_vec4(hex: u32, a: f32) -> Vec4f {
    vec4(
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
        a,
    )
}

#[derive(Clone, Debug, Default)]
pub enum TcoChartAction {
    #[default]
    None,
    BatchSelected(u32),
    MixSelected(TradeAxis,usize),
}

#[derive(Script, ScriptHook, Widget)]
pub struct TcoCrossoverChart {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[rust]
    area: Area,
    #[redraw]
    #[live]
    draw_prim: DrawTcoPrim,
    #[redraw]
    #[live]
    draw_text: DrawText,
    #[rust]
    last_rect: Rect,
    #[rust]
    data: TcoAnalysis,
    #[rust]
    trade:TradePlot,
}

impl TcoCrossoverChart {
    pub fn set_analysis(&mut self, cx: &mut Cx, analysis: TcoAnalysis,trade:TradePlot) {
        self.trade=trade;
        self.data = analysis;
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

    fn x_for_qty(qty: f64, left: f32, width: f32) -> f32 {
        let lo = 50.0f64.ln();
        let hi = 5000.0f64.ln();
        let t = ((qty.clamp(50.0, 5000.0).ln() - lo) / (hi - lo)) as f32;
        left + t * width
    }

    fn qty_from_x(abs_x: f64, rect: Rect) -> u32 {
        let left = rect.pos.x + 54.0;
        let width = (rect.size.x - 74.0).max(40.0);
        let t = ((abs_x - left) / width).clamp(0.0, 1.0);
        let lo = 50.0f64.ln();
        let hi = 5000.0f64.ln();
        let approx = (lo + t * (hi - lo)).exp();
        let stops = [50u32, 200, 1000, 5000];
        *stops
            .iter()
            .min_by_key(|&&s| ((s as f64).ln() - approx.ln()).abs().mul_add(1000.0, 0.0) as i64)
            .unwrap_or(&200)
    }
}

impl Widget for TcoCrossoverChart {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        self.last_rect=rect;
        if rect.size.x < 196.0 || rect.size.y < 86.0 {
            return DrawStep::done();
        }
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        let plot_l = ox + 56.0;
        let plot_r = ox + rw - 16.0;
        let plot_t = oy + 12.0;
        let plot_b = oy + rh - 24.0;
        let plot_w = (plot_r - plot_l).max(60.0);
        let plot_h = (plot_b - plot_t).max(40.0);

        let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();

        // 1. Dark graphite chart card backing (sets our hit-test area!)
        self.draw_box(
            cx,
            [ox, oy, rw, rh],
            5.5,
            hex_vec4(0x1b1c22, 1.0),
            hex_vec4(0x353844, 1.0),
            1.0,
        );
        self.area = self.draw_prim.area();

        if self.data.unpriced>0 {
            labels.push((ox+14.,oy+rh*0.44,"需修复实体后比较整机成本".into(),0xffc48c,9.0));
        } else if !self.trade.points.is_empty(){
            self.draw_frontier(cx,[ox,oy],rw,rh,&mut labels);
        }else if self.data.points.len() >= 2 {
            // Dynamic Y scale ceiling focused on 120..5,000 so the 3-way crossover pops clearly
            let p_mid_max = self
                .data
                .points
                .iter()
                .map(|p| {
                    p.zero_mold_tco
                        .max(p.hybrid_alu_tco)
                        .max(p.all_steel_tco)
                })
                .fold(0.0f64, f64::max);
            let y_max = (p_mid_max.max(self.data.active_unit_tco_cny) * 1.12)
                .max(self.data.target_budget_cny * 1.55)
                .max(100.0);
            let y_for_val = |val: f64| -> f32 {
                let frac = (val / y_max).clamp(0.0, 1.02) as f32;
                plot_b - frac * plot_h
            };

            // 2. Horizontal gridlines & Y ticks
            for step_i in 0..=4 {
                let frac = step_i as f32 / 4.0;
                let gy = plot_b - frac * plot_h;
                self.draw_seg(cx, [plot_l, gy], [plot_r, gy], 1.0, hex_vec4(0x2d303c, 0.90));
                let val = y_max * frac as f64;
                labels.push((
                    ox + 7.0,
                    gy - 5.5,
                    format!("¥{}", format_cny(val)),
                    0x8d93a4,
                    7.4,
                ));
            }

            // Vertical log-scale subtle guide lines at 50 / 200 / 1,000 / 5,000
            for q in [50u32, 200, 1000, 5000] {
                let vx = Self::x_for_qty(q as f64, plot_l, plot_w);
                self.draw_seg(cx, [vx, plot_t], [vx, plot_b], 1.0, hex_vec4(0x282b36, 0.85));
            }

            // 3. Target budget dashed coral redline
            if self.data.target_budget_cny>0.0 {
            let ry = y_for_val(self.data.target_budget_cny);
            let mut dx = plot_l;
            while dx < plot_r - 4.0 {
                self.draw_seg(
                    cx,
                    [dx, ry],
                    [(dx + 6.0).min(plot_r), ry],
                    1.4,
                    hex_vec4(0xd96459, 0.88),
                );
                dx += 11.0;
            }
            labels.push((
                (plot_r - 108.0).max(plot_l + 80.0),
                (ry - 13.0).max(plot_t + 1.0),
                format!("目标红线 ¥{}", format_cny(self.data.target_budget_cny)),
                0xf0857c,
                7.6,
            ));

            }
            // 4. Active batch vertical luminous emerald cursor line
            let bx = Self::x_for_qty(self.data.batch_qty as f64, plot_l, plot_w);
            self.draw_seg(cx, [bx, plot_t], [bx, plot_b], 1.6, hex_vec4(0x4cd98a, 0.45));

            // 5. Curve 1: Zero-Mold Prototyping (dashed warm amber #f0a442)
            let pts = self.data.points.clone();
            for win in pts.windows(2) {
                if !self.data.available[0] {break;}
                let x0 = Self::x_for_qty(win[0].qty as f64, plot_l, plot_w);
                let y0 = y_for_val(win[0].zero_mold_tco);
                let x1 = Self::x_for_qty(win[1].qty as f64, plot_l, plot_w);
                let y1 = y_for_val(win[1].zero_mold_tco);
                let segs = 3usize;
                for s in 0..segs {
                    if s % 2 == 0 {
                        let t0 = s as f32 / segs as f32;
                        let t1 = (s as f32 + 0.68) / segs as f32;
                        self.draw_seg(
                            cx,
                            [x0 + (x1 - x0) * t0, y0 + (y1 - y0) * t0],
                            [x0 + (x1 - x0) * t1, y0 + (y1 - y0) * t1],
                            2.1,
                            hex_vec4(0xf0a442, 0.95),
                        );
                    }
                }
            }

            // 6. Curve 2: All-Steel 718H Mold (crisp cobalt #5aa8ff)
            for win in pts.windows(2) {
                if !self.data.available[2] {break;}
                let x0 = Self::x_for_qty(win[0].qty as f64, plot_l, plot_w);
                let y0 = y_for_val(win[0].all_steel_tco);
                let x1 = Self::x_for_qty(win[1].qty as f64, plot_l, plot_w);
                let y1 = y_for_val(win[1].all_steel_tco);
                self.draw_seg(cx, [x0, y0], [x1, y1], 2.2, hex_vec4(0x5aa8ff, 0.94));
            }

            // 7. Curve 3: Hybrid Aluminum Mold ★ (luminous emerald #4cd98a)
            for win in pts.windows(2) {
                if !self.data.available[1] {break;}
                let x0 = Self::x_for_qty(win[0].qty as f64, plot_l, plot_w);
                let y0 = y_for_val(win[0].hybrid_alu_tco);
                let x1 = Self::x_for_qty(win[1].qty as f64, plot_l, plot_w);
                let y1 = y_for_val(win[1].hybrid_alu_tco);
                self.draw_seg(cx, [x0, y0], [x1, y1], 2.6, hex_vec4(0x4cd98a, 1.0));
            }

            // 8. Active batch glowing dot & callout pill
            let active_y = y_for_val(self.data.active_unit_tco_cny);
            let dot_hex = match self.data.strategy {
                GlobalStrategy::ZeroMold => 0xf0a442,
                GlobalStrategy::HybridOptimal => 0x4cd98a,
                GlobalStrategy::AllSteel => 0x5aa8ff,
            };
            self.draw_circle(cx, [bx, active_y], 8.5, 0.0, hex_vec4(dot_hex, 0.28));
            self.draw_circle(cx, [bx, active_y], 4.4, 0.0, hex_vec4(dot_hex, 1.0));
            self.draw_circle(cx, [bx, active_y], 4.4, 1.5, hex_vec4(0xffffff, 0.95));

            let pill_w = 104.0f32;
            let pill_h = 20.0f32;
            let px = (bx + 10.0).min(plot_r - pill_w - 4.0);
            let py = (active_y + 7.0).min(plot_b - pill_h - 3.0);
            self.draw_box(
                cx,
                [px, py, pill_w, pill_h],
                4.0,
                hex_vec4(0x162920, 0.96),
                hex_vec4(dot_hex, 0.88),
                1.0,
            );
            labels.push((
                px + 7.0,
                py + 4.0,
                format!("当前 ¥{}", format_cny(self.data.active_unit_tco_cny)),
                0x74eba6,
                7.9,
            ));

            // 9. Crossover marker dot & badge for steel inflection point
            if self.data.steel_beats_alu_qty>0 && plot_w>=124. {
            let sx = Self::x_for_qty(self.data.steel_beats_alu_qty as f64, plot_l, plot_w);
            let steel_y = pts
                .iter()
                .min_by_key(|p| (p.qty as i64 - self.data.steel_beats_alu_qty as i64).abs())
                .map_or(plot_t + 36.0, |p| y_for_val(p.hybrid_alu_tco));
            self.draw_circle(cx, [sx, steel_y], 3.8, 0.0, hex_vec4(0x5aa8ff, 1.0));
            self.draw_circle(cx, [sx, steel_y], 3.8, 1.2, hex_vec4(0xffffff, 0.90));

            let sp_w = 114.0f32.min((plot_r - plot_l - 10.0).max(0.0));
            let sp_x = (sx - sp_w * 0.5).clamp(plot_l + 6.0, (plot_r - sp_w - 4.0).max(plot_l + 6.0));
            let sp_y = (plot_t + 16.0).min((steel_y - 26.0).max(plot_t + 6.0));
            self.draw_seg(
                cx,
                [sx, steel_y - 4.0],
                [sx, sp_y + 19.0],
                1.1,
                hex_vec4(0x5aa8ff, 0.70),
            );
            self.draw_box(
                cx,
                [sp_x, sp_y, sp_w, 19.0],
                4.0,
                hex_vec4(0x182436, 0.96),
                hex_vec4(0x5296f0, 0.88),
                1.0,
            );
            labels.push((
                sp_x + 7.0,
                sp_y + 3.5,
                if sp_w < 100.0 { format!("{} 台", self.data.steel_beats_alu_qty) } else { format!("{} 台注塑交点", self.data.steel_beats_alu_qty) },
                0x90c6ff,
                7.6,
            ));

            }
            // 10. X-axis log tick labels (`50 / 200 / 1,000 / 5,000 台`)
            let x_ticks: [(u32, &str); 4] = [
                (50, "50 台"),
                (200, "200 台"),
                (1000, "1,000 台"),
                (5000, "5,000 台"),
            ];
            for (q, txt) in x_ticks {
                let tx = Self::x_for_qty(q as f64, plot_l, plot_w);
                let is_cur = q == self.data.batch_qty;
                let col = if is_cur { 0x6de8a2 } else { 0x8d93a4 };
                let lbl = if is_cur {
                    format!("{txt} ★")
                } else {
                    txt.to_string()
                };
                labels.push((
                    (tx - 16.0).clamp(plot_l - 6.0, (plot_r - 40.0).max(plot_l - 6.0)),
                    plot_b + 5.0,
                    lbl,
                    col,
                    7.8,
                ));
            }
        }

        for (lx, ly, txt, hex, sz) in labels {
            self.draw_text.text_style.font_size = sz;
            self.draw_text.color = hex_vec4(hex, 1.0);
            self.draw_text.draw_abs(cx, dvec2(lx as f64, ly as f64), &txt);
        }

        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        if self.last_rect.size.x<196. || self.last_rect.size.y<86.{return;}
        if let Hit::FingerDown(fe) = event.hits(cx, self.area) {
            let live_rect = self.area.rect(cx);
            let hit_rect = if live_rect.size.x > 40.0 {
                live_rect
            } else {
                self.last_rect
            };
            if hit_rect.contains(fe.abs) {
                if self.trade.axis!=TradeAxis::Batch{
                    let d=fe.abs-hit_rect.pos;
                    if let Some(idx)=self.trade_hit(d.x as f32,d.y as f32,hit_rect.size.x as f32,hit_rect.size.y as f32){
                        cx.widget_action(self.widget_uid(),TcoChartAction::MixSelected(self.trade.axis,idx));
                    }
                    return
                }
                let q = Self::qty_from_x(fe.abs.x, hit_rect);
                cx.widget_action(self.widget_uid(), TcoChartAction::BatchSelected(q));
            }
        }
    }
}
