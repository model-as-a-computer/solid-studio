//! Histogram of measured trial counts from the current engine report.

use crate::v3_engine::PhysicalFitState;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    // Analytic SDF primitive for MonteCarloChart:
    //   u_params.x == 0.0 -> Rounded box (y = radius, z = border_px)
    //   u_params.x == 1.0 -> Anti-aliased line segment u_seg.xy -> u_seg.zw (y = half_w)
    //   u_params.x == 2.0 -> Smooth circle (y = radius_px, z = stroke_px)
    mod.draw.DrawMcPrim = mod.std.set_type_default() do #(DrawMcPrim::script_shader(vm)){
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

    mod.widgets.MonteCarloChartBase = #(MonteCarloChart::register_widget(vm))
    mod.widgets.MonteCarloChart = set_type_default() do mod.widgets.MonteCarloChartBase{
        width: Fill
        height: 152
        draw_text +: {
            color: #xd4d8e4
            text_style: theme.font_regular{ font_size: 7.6 }
        }
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawMcPrim {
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

fn chart_bounds(bins:&[(f32,u32)])->Option<(f32,f32,u32)>{
    if bins.len()<2 {return None;}
    let half=(bins[1].0-bins[0].0)*0.5;
    let peak=bins.iter().map(|b|b.1).max()?;
    if half<=0. || peak==0 {return None;}
    Some((bins[0].0-half,bins.last()?.0+half,peak))
}

#[derive(Script, ScriptHook, Widget)]
pub struct MonteCarloChart {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[rust]
    area: Area,
    #[redraw]
    #[live]
    draw_prim: DrawMcPrim,
    #[redraw]
    #[live]
    draw_text: DrawText,
    #[rust]
    fit: PhysicalFitState,
}

impl MonteCarloChart {
    pub fn set_fit_state(&mut self, cx: &mut Cx, fit: PhysicalFitState) {
        self.fit = fit;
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

}

impl Widget for MonteCarloChart {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        if rect.size.x < 80.0 || rect.size.y < 60.0 {
            return DrawStep::done();
        }

        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        // 1. Dark graphite card backing
        self.draw_box(
            cx,
            [ox, oy, rw, rh],
            5.5,
            hex_v4(0x191b22, 1.0),
            hex_v4(0x323644, 1.0),
            1.0,
        );
        self.area = self.draw_prim.area();

        let plot_l = ox + 12.0;
        let plot_r = ox + rw - 12.0;
        let plot_t = oy + 26.0;
        let plot_b = oy + rh - 34.0;
        let plot_w = (plot_r - plot_l).max(60.0);
        let plot_h = (plot_b - plot_t).max(36.0);

        let Some((lo,hi,peak))=chart_bounds(&self.fit.histogram) else{
            self.draw_text.color=hex_v4(0xb6becc,1.0);
            self.draw_text.text_style.font_size=7.8;
            self.draw_text.draw_abs(cx,dvec2(plot_l as f64, (oy+rh*0.44) as f64),"无有效装配抽样数据");
            return DrawStep::done();
        };
        let dx=plot_w/self.fit.histogram.len() as f32;
        for i in 0..self.fit.histogram.len(){
            let (_,count)=self.fit.histogram[i];
            if count==0 {continue;}
            let h=count as f32 / peak as f32 * plot_h;
            let fail=self.fit.failed_samples.get(i).copied().unwrap_or(0).min(count)as f32/peak as f32*plot_h;
            if h>fail{
                self.draw_box(cx,[plot_l+i as f32*dx,plot_b-h+fail,(dx-1.).max(1.),h-fail],0.,
                    hex_v4(0x549cd6,0.86),hex_v4(0,0.),0.);
            }
            if fail>0.{
                self.draw_box(cx,[plot_l+i as f32*dx,plot_b-h,(dx-1.).max(1.),fail],0.,
                    hex_v4(0xed8b75,0.94),hex_v4(0,0.),0.);
            }
        }
        self.draw_seg(cx,[plot_l,plot_b],[plot_r,plot_b],1.,hex_v4(0x67768a,1.));
        for limit in [0.0,0.5] {
            let x=plot_l+(limit-lo)/(hi-lo)*plot_w;
            self.draw_seg(cx,[x,plot_t],[x,plot_b],1.3,hex_v4(0xf7cf70,1.));
        }
        self.draw_text.text_style.font_size=7.7;
        self.draw_text.color=hex_v4(0xe5ecf6,1.0);
        self.draw_text.draw_abs(cx,dvec2(plot_l as f64,(oy+7.) as f64),
            &format!("{} 次 · {} · Cpk {:.2}",self.fit.mc_runs,self.fit.yield_label(),self.fit.cpk_before));
        self.draw_text.text_style.font_size=7.0;
        self.draw_text.color=hex_v4(0xb5c1d4,1.0);
        self.draw_text.draw_abs(cx,dvec2(plot_l as f64,(plot_b+4.) as f64),&format!("{lo:.2}"));
        self.draw_text.draw_abs(cx,dvec2((plot_r-46.) as f64,(plot_b+4.) as f64),&format!("{hi:.2} mm"));
        self.draw_text.draw_abs(cx,dvec2(plot_l as f64,(oy+rh-15.) as f64),"最不利间隙 · 0 至 0.50 mm · 红色超差");

        DrawStep::done()
    }

    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn histogram_respects_empty_reports_and_wide_gaps() {
        assert_eq!(chart_bounds(&[]),None);
        assert_eq!(chart_bounds(&[(1.,0),(2.,0)]),None);
        assert_eq!(chart_bounds(&[(-5.,22),(5.,800),(15.,178)]),Some((-10.,20.,800)));
    }
}
