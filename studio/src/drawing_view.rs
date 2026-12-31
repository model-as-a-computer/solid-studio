//! Geometry projections and inspection notes for the selected revision.

use crate::model::{format_cny, ShipViewMode};
use crate::v3_engine::{IsoDrawingData, ProcessLedgerBucket};
use makepad_widgets::*;
#[path="guide_view.rs"]
mod guide_view;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    // Analytic SDF primitive for IsoDrawingView:
    //   u_params.x == 0.0 -> Rounded/sharp box (y = radius, z = border_px)
    //   u_params.x == 1.0 -> Anti-aliased line segment u_seg.xy -> u_seg.zw (y = half_w)
    //   u_params.x == 2.0 -> Smooth circle / ring (y = radius_px, z = stroke_px)
    mod.draw.DrawBlueprintPrim = mod.std.set_type_default() do #(DrawBlueprintPrim::script_shader(vm)){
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

    mod.widgets.IsoDrawingViewBase = #(IsoDrawingView::register_widget(vm))
    mod.widgets.IsoDrawingView = set_type_default() do mod.widgets.IsoDrawingViewBase{
        width: Fill
        height: Fill
        draw_text +: {
            color: #x111827
            text_style: theme.font_regular{ font_size: 8.4 }
        }
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawBlueprintPrim {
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

/// Map normalized `[0..1]×[0..1]` orthographic coordinates into an aspect-preserving view box.
pub fn map_ortho_pt(pt: [f32; 2], box_rect: [f32; 4], aspect_w_over_h: f32) -> [f32; 2] {
    let bx = box_rect[0];
    let by = box_rect[1];
    let bw = box_rect[2].max(10.0);
    let bh = box_rect[3].max(10.0);
    let asp = aspect_w_over_h.max(1e-6);
    let (draw_w, draw_h) = if bw / bh > asp {
        (bh * asp, bh)
    } else {
        (bw, bw / asp)
    };
    let ox = bx + (bw - draw_w) * 0.5;
    let oy = by + (bh - draw_h) * 0.5;
    [
        ox + pt[0].clamp(0.0, 1.0) * draw_w,
        oy + pt[1].clamp(0.0, 1.0) * draw_h,
    ]
}

#[derive(Script, ScriptHook, Widget)]
pub struct IsoDrawingView {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[rust]
    area: Area,
    #[redraw]
    #[live]
    draw_prim: DrawBlueprintPrim,
    #[redraw]
    #[live]
    draw_text: DrawText,
    #[rust]
    mode: ShipViewMode,
    #[rust]
    drawing: IsoDrawingData,
    #[rust]
    buckets: Vec<ProcessLedgerBucket>,
    #[rust]
    unpriced: usize,
    #[rust]
    total_unit_cny: f64,
    #[rust]
    total_tooling_cny: f64,
}

// Measure with the actual font (including fallback glyphs) before
// painting a single-line cell. Character counts overrun mixed CJK/Latin
// tables, particularly with unit labels and wide numeric identifiers.
fn cell(draw:&mut DrawText,cx:&mut Cx2d,x:f32,y:f32,width:f32,value:&str){
    if width<=1.0 || value.is_empty(){return}
    let value=value.lines().next().unwrap_or_default();
    let mut fits=|text:&str|{
        draw.layout(cx,0.,0.,None,false,Align::default(),text).size_in_lpxs.width*draw.font_scale<=width-1.
    };
    let at=dvec2(x as f64,y as f64);
    if fits(value){
        draw.draw_abs(cx,at,value);
        return
    }
    let mut lo=0;
    let mut hi=value.chars().count();
    let mut best=String::new();
    while lo<=hi{
        let mid=(lo+hi)/2;
        let prefix=format!("{}…",value.chars().take(mid).collect::<String>());
        if fits(&prefix){best=prefix;lo=mid+1;}
        else if mid==0{break}
        else{hi=mid-1}
    }
    if !best.is_empty(){draw.draw_abs(cx,at,&best);}
}

impl IsoDrawingView {
    pub fn set_content(
        &mut self,
        cx: &mut Cx,
        mode: ShipViewMode,
        drawing: IsoDrawingData,
        buckets: Vec<ProcessLedgerBucket>,
        unpriced: usize,
        total_unit_cny: f64,
        total_tooling_cny: f64,
    ) {
        self.mode = mode;
        self.drawing = drawing;
        self.buckets = buckets;
        self.unpriced = unpriced;
        self.total_unit_cny = total_unit_cny;
        self.total_tooling_cny = total_tooling_cny;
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
        self.draw_prim.u_params = vec4(1.0, (width_px * 0.5).max(0.55), 0.0, 0.0);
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

    fn draw_dash_dot_line(&mut self, cx: &mut Cx2d, p0: [f32; 2], p1: [f32; 2], color: Vec4f) {
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let len = dx.hypot(dy).max(1.0);
        let ux = dx / len;
        let uy = dy / len;
        let mut s = 0.0f32;
        let mut toggle = true;
        while s < len {
            let seg = if toggle { 10.0 } else { 2.5 };
            let s2 = (s + seg).min(len);
            self.draw_seg(
                cx,
                [p0[0] + ux * s, p0[1] + uy * s],
                [p0[0] + ux * s2, p0[1] + uy * s2],
                0.9,
                color,
            );
            s += seg + 4.0;
            toggle = !toggle;
        }
    }

    fn draw_dim_h(
        &mut self,
        cx: &mut Cx2d,
        x0: f32,
        x1: f32,
        y: f32,
        ext_from_y: f32,
        label: &str,
    ) {
        let col = hex_v4(0x1d5bbf, 0.95);
        // Extension lines
        self.draw_seg(cx, [x0, ext_from_y], [x0, y - 4.0], 0.8, hex_v4(0x5d84c4, 0.80));
        self.draw_seg(cx, [x1, ext_from_y], [x1, y - 4.0], 0.8, hex_v4(0x5d84c4, 0.80));
        // Main line + arrows
        self.draw_seg(cx, [x0, y], [x1, y], 1.1, col);
        self.draw_seg(cx, [x0, y], [x0 + 5.5, y - 2.4], 1.1, col);
        self.draw_seg(cx, [x0, y], [x0 + 5.5, y + 2.4], 1.1, col);
        self.draw_seg(cx, [x1, y], [x1 - 5.5, y - 2.4], 1.1, col);
        self.draw_seg(cx, [x1, y], [x1 - 5.5, y + 2.4], 1.1, col);
        // Label centered cleanly above line
        self.draw_text.text_style.font_size = 8.0;
        self.draw_text.color = hex_v4(0x16459c, 1.0);
        let size=self.draw_text.layout(cx,0.,0.,None,false,Align::default(),label).size_in_lpxs.width;
        let mid_x = 0.5 * (x0 + x1-size);
        self.draw_text.draw_abs(cx, dvec2(mid_x as f64, (y - 12.5) as f64), label);
    }

    fn draw_dim_v(
        &mut self,
        cx: &mut Cx2d,
        y0: f32,
        y1: f32,
        x: f32,
        ext_from_x: f32,
        label: &str,
    ) {
        let col = hex_v4(0x1d5bbf, 0.95);
        self.draw_seg(cx, [ext_from_x, y0], [x - 4.0, y0], 0.8, hex_v4(0x5d84c4, 0.80));
        self.draw_seg(cx, [ext_from_x, y1], [x - 4.0, y1], 0.8, hex_v4(0x5d84c4, 0.80));
        self.draw_seg(cx, [x, y0], [x, y1], 1.1, col);
        self.draw_seg(cx, [x, y0], [x - 2.4, y0 + 5.5], 1.1, col);
        self.draw_seg(cx, [x, y0], [x + 2.4, y0 + 5.5], 1.1, col);
        self.draw_seg(cx, [x, y1], [x - 2.4, y1 - 5.5], 1.1, col);
        self.draw_seg(cx, [x, y1], [x + 2.4, y1 - 5.5], 1.1, col);
        self.draw_text.text_style.font_size = 7.8;
        self.draw_text.color = hex_v4(0x16459c, 1.0);
        self.draw_text.draw_abs(
            cx,
            dvec2((x + 4.0) as f64, (0.5 * (y0 + y1) - 5.0) as f64),
            label,
        );
    }

    fn draw_blueprint_sheet(&mut self, cx: &mut Cx2d, ox: f32, oy: f32, rw: f32, rh: f32) {
        // 1. Crisp off-white technical drawing sheet + ISO double border
        self.draw_box(
            cx,
            [ox + 6.0, oy + 6.0, rw - 12.0, rh - 12.0],
            5.0,
            hex_v4(0xf8f9fc, 1.0),
            hex_v4(0x334155, 1.0),
            1.4,
        );
        self.area = self.draw_prim.area();

        let fx = ox + 14.0;
        let fy = oy + 14.0;
        let fw = (rw - 28.0).max(160.0);
        let fh = (rh - 28.0).max(160.0);
        self.draw_box(
            cx,
            [fx, fy, fw, fh],
            0.0,
            hex_v4(0x000000, 0.0),
            hex_v4(0x1e293b, 1.0),
            1.2,
        );

        // 2. Top sheet header bar
        let hdr_h = 24.0;
        self.draw_box(
            cx,
            [fx, fy, fw, hdr_h],
            0.0,
            hex_v4(0xeef2f8, 1.0),
            hex_v4(0x94a3b8, 1.0),
            0.9,
        );
        let part_label=if self.drawing.part_name==self.drawing.engine_id || self.drawing.part_name.is_empty(){
            self.drawing.engine_id.clone()
        }else{format!("{} · {}",self.drawing.engine_id,self.drawing.part_name)};
        self.draw_text.text_style.font_size = 8.6;
        self.draw_text.color = hex_v4(0x0f172a, 1.0);
        let badge_w=58.0;
        cell(&mut self.draw_text,cx,fx+8.,fy+6.,fw-badge_w-20.,&part_label);
        self.draw_box(
            cx,
            [fx + fw - badge_w - 6.0, fy + 4.0, badge_w, 16.0],
            3.5,
            hex_v4(0xdcfce7, 1.0),
            hex_v4(0x15803d, 0.8),
            0.8,
        );
        self.draw_text.text_style.font_size = 7.2;
        self.draw_text.color = hex_v4(0x166534, 1.0);
        self.draw_text.draw_abs(
            cx,
            dvec2((fx + fw - badge_w) as f64, (fy + 6.5) as f64),
            "投影预览",
        );

        // Compute clean quadrants inside the sheet
        let body_y = fy + hdr_h + 6.0;
        let body_h = (fh - hdr_h - 12.0).max(140.0);
        let left_w = fw * if fw<300.{0.51}else{0.54};
        let right_x = fx + left_w + 8.0;
        let right_w = fw - left_w - 14.0;
        let top_h = body_h * 0.49;
        let bot_y = body_y + top_h + 6.0;
        let bot_h = (body_h - top_h - 8.0).max(90.0);

        let w_mm = self.drawing.width_mm.max(0.000001);
        let h_mm = self.drawing.height_mm.max(0.000001);
        let d_mm = self.drawing.depth_mm.max(0.000001);
        let ink = hex_v4(0x0f172a, 0.96);
        let cl_col = hex_v4(0xc83737, 0.78);

        // 3. FRONT VIEW (top-left quadrant)
        let inset=if fw<300.{17.}else{28.};
        let fv_box = [fx+inset, body_y + 42.0, (left_w-inset-58.).max(20.), (top_h - 70.0).max(20.0)];
        let front_edges = self.drawing.front_edges.clone();
        for (a, b) in &front_edges {
            let p0 = map_ortho_pt(*a, fv_box, w_mm / h_mm);
            let p1 = map_ortho_pt(*b, fv_box, w_mm / h_mm);
            self.draw_seg(cx, p0, p1, 1.25, ink);
        }
        let [left,top]=map_ortho_pt([0.,0.],fv_box,w_mm/h_mm);
        let [right,bottom]=map_ortho_pt([1.,1.],fv_box,w_mm/h_mm);
        self.draw_dim_h(
            cx,
            left,right,top-12.,top,&format!("{w_mm:.3}"),
        );
        self.draw_dim_v(cx,top,bottom,right+10.,right,&format!("{h_mm:.3}"));

        self.draw_text.text_style.font_size = 7.6;
        self.draw_text.color = hex_v4(0x475569, 1.0);
        self.draw_text.draw_abs(cx, dvec2((fx + 8.0) as f64, (body_y + 2.0) as f64), "主视图 (FRONT)");

        // 4. SECTION A-A VIEW (top-right quadrant)
        let sv_box = [right_x + 8.0, body_y + 42.0, (right_w - 16.0).max(20.0), (top_h - 70.0).max(20.0)];
        let sec_edges = self.drawing.section_edges.clone();
        for (a, b) in &sec_edges {
            let p0 = map_ortho_pt(*a, sv_box, w_mm / h_mm);
            let p1 = map_ortho_pt(*b, sv_box, w_mm / h_mm);
            self.draw_seg(cx, p0, p1, 1.35, ink);
        }
        self.draw_text.text_style.font_size = 7.6;
        self.draw_text.color = hex_v4(0x475569, 1.0);
        self.draw_text.draw_abs(cx, dvec2((right_x + 4.0) as f64, (body_y + 2.0) as f64), "A-A 剖视图 (X-Z)");
        self.draw_text.text_style.font_size = 7.2;
        self.draw_text.color = hex_v4(0x15803d, 1.0);
        cell(&mut self.draw_text,cx,right_x+4.,body_y+top_h-19.,right_w-6.,&self.drawing.bilateral_note);

        // 5. TOP VIEW (bottom-left quadrant)
        let tv_box = [fx+inset, bot_y + 26.0, (left_w-2.*inset).max(32.), (bot_h - 50.).max(20.)];
        let top_edges = self.drawing.top_edges.clone();
        for (a, b) in &top_edges {
            let p0 = map_ortho_pt(*a, tv_box, w_mm / d_mm);
            let p1 = map_ortho_pt(*b, tv_box, w_mm / d_mm);
            self.draw_seg(cx, p0, p1, 1.25, ink);
        }
        let [l,y]=map_ortho_pt([0.,0.5],tv_box,w_mm/d_mm);
        let [r,_]=map_ortho_pt([1.,0.5],tv_box,w_mm/d_mm);
        self.draw_dash_dot_line(cx,[l-6.,y],[r+6.,y],cl_col);
        self.draw_text.text_style.font_size=7.4;
        self.draw_text.color=cl_col;
        for x in [l-12.,r+7.] { self.draw_text.draw_abs(cx,dvec2(x as f64,(y-4.) as f64),"A"); }
        self.draw_text.text_style.font_size = 7.6;
        self.draw_text.color = hex_v4(0x475569, 1.0);
        self.draw_text.draw_abs(cx, dvec2((fx + 8.0) as f64, (bot_y + 2.0) as f64), "俯视图 (TOP)");
        self.draw_text.text_style.font_size = 7.2;
        self.draw_text.color = hex_v4(0x1d5bbf, 1.0);
        self.draw_text.draw_abs(
            cx,
            dvec2((fx + 10.0) as f64, (bot_y + bot_h - 14.0) as f64),
            &format!("Y 深度 {d_mm:.3} mm"),
        );

        // Use the full width of each title row. Even the revision suffix
        // and a five-digit quantity must never share a text column.
        let title_h=(bot_h*0.54).clamp(68.,124.);
        let notes_h=bot_h-title_h-6.;
        if notes_h>=20.{
            self.draw_box(cx,[right_x,bot_y+2.,right_w,notes_h],2.,hex_v4(0xffffff,1.),hex_v4(0x64748b,1.),0.9);
            self.draw_text.text_style.font_size=7.4;
            self.draw_text.color=hex_v4(0x0f172a,1.);
            cell(&mut self.draw_text,cx,right_x+5.,bot_y+5.,right_w-10.,"加工与检验");
            self.draw_text.text_style.font_size=6.9;
            self.draw_text.color=hex_v4(0x334155,1.);
            for (i,line) in self.drawing.tech_notes.iter().take(((notes_h-17.)/13.) as usize).enumerate(){
                cell(&mut self.draw_text,cx,right_x+5.,bot_y+18.+i as f32*13.,right_w-10.,line);
            }
        }

        let y=bot_y+bot_h-title_h;
        self.draw_box(cx,[right_x,y,right_w,title_h],0.,hex_v4(0xf1f5f9,1.),hex_v4(0x334155,1.),0.9);
        let labels=[self.drawing.drawing_code.clone(),format!("材料  {}",self.drawing.material_spec),
            format!("批量  {} 台",self.drawing.batch_qty),self.drawing.yield_label.clone(),self.drawing.roughness_spec.clone()];
        let h=title_h/labels.len() as f32;
        for (i,text) in labels.iter().enumerate(){
            let top=y+i as f32*h;
            if i>0{self.draw_seg(cx,[right_x,top],[right_x+right_w,top],0.7,hex_v4(0x94a3b8,1.));}
            self.draw_text.text_style.font_size=if right_w<112.{6.6}else{7.4};
            self.draw_text.color=hex_v4(if i==0{0x16459c}else{0x0f172a},1.);
            cell(&mut self.draw_text,cx,right_x+5.,top+(h-11.)/2.,right_w-10.,text);
        }
    }

    fn draw_assembly_guide(&mut self, cx: &mut Cx2d, ox: f32, oy: f32, rw: f32, rh: f32) {
        self.draw_box(
            cx,
            [ox + 8.0, oy + 8.0, rw - 16.0, rh - 16.0],
            6.0,
            hex_v4(0xf8f9fc, 1.0),
            hex_v4(0x334155, 1.0),
            1.2,
        );
        self.area = self.draw_prim.area();
        if let Some(page)=self.drawing.operation.clone(){
            self.draw_operation(cx,ox,oy,rw,rh,&page);
            return;
        }
        let ix = ox + 20.0;
        let iy = oy + 18.0;
        let iw = (rw - 40.0).max(200.0);

        self.draw_text.text_style.font_size = 11.5;
        self.draw_text.color = hex_v4(0x0f172a, 1.0);
        cell(&mut self.draw_text,cx,ix,iy,iw,&format!("装配复核 · {} · {}",self.drawing.engine_id,self.drawing.project_name));
        self.draw_text.text_style.font_size = 8.0;
        self.draw_text.color = hex_v4(0x15803d, 1.0);
        cell(&mut self.draw_text,cx,ix,iy+20.,iw,&format!("装配顺序待确认 · {} 台 · {} · {} · {}",
            self.drawing.batch_qty,self.drawing.material_spec,self.drawing.yield_label,self.drawing.part_name));

        let card_top = iy + 42.0;
        let card_h = ((rh - 104.0) / 4.0).clamp(50.0, 147.0);
        let front_edges = self.drawing.front_edges.clone();
        let steps = self.drawing.assembly_steps.clone();
        for (idx, (title, desc)) in steps.iter().skip(4*self.drawing.page).take(4).enumerate() {
            let cy = card_top + idx as f32 * (card_h + 8.0);
            self.draw_box(
                cx,
                [ix, cy, iw, card_h],
                5.0,
                hex_v4(0xffffff, 1.0),
                hex_v4(0xcbd5e1, 1.0),
                1.0,
            );
            let step=4*self.drawing.page+idx;
            let detail=self.drawing.details.get(step).cloned().flatten();
            let side=(card_h-16.).min(iw*0.20).min(128.);
            let thumb=[ix+8.,cy+8.,side,side];
            let zoom=[ix+16.+side,cy+8.,side,side];
            let mut caption=String::new();
            for (j,frame) in [thumb,zoom].iter().enumerate(){
                self.draw_box(cx,*frame,3.,hex_v4(0xf1f5f9,1.),hex_v4(0xcbd5e1,1.),0.8);
                let inner=[frame[0]+3.,frame[1]+3.,side-6.,side-6.];
                if let Some(d)=&detail{
                    let pos=|p:[f32;2]|[inner[0]+inner[2]*p[0],inner[1]+inner[3]*p[1]];
                    let edges=if j==0{d.overview.as_slice()}else{d.enlarged.as_slice()};
                    for &(a,b) in edges{
                        self.draw_seg(cx,pos(a),pos(b),if j==0{0.8}else{1.15},
                            hex_v4(if j==0{0x334155}else{0x134e91},1.));
                    }
                    if j==0{
                        let [a,b]=d.window;
                        let p=pos([(a-0.125).max(0.),(b-0.125).max(0.)]);
                        let q=pos([(a+0.125).min(1.),(b+0.125).min(1.)]);
                        self.draw_box(cx,[p[0],p[1],q[0]-p[0],q[1]-p[1]],0.,
                            hex_v4(0xF59E0B,0.15),hex_v4(0xD97706,1.),1.2);
                    }
                    caption=format!("{} · 4× 局部 · 视野 {:.2} mm",d.plane,d.field_mm);
                }else{
                    let (edges,h)=if j==0{(&front_edges,self.drawing.height_mm)}else{(&self.drawing.top_edges,self.drawing.depth_mm)};
                    let aspect=self.drawing.width_mm/h.max(1e-6);
                    let lines=edges.iter().map(|&(a,b)|(map_ortho_pt(a,inner,aspect),map_ortho_pt(b,inner,aspect))).collect::<Vec<_>>();
                    for (a,b) in lines{self.draw_seg(cx,a,b,0.85,hex_v4(0x1e293b,0.9));}
                    caption="主视 X-Z · 俯视 X-Y".into();
                }
            }
            let tx=zoom[0]+side+12.;
            let max_width=(iw-(tx-ix)-6.).max(20.);
            let head=format!("{:02}   {title}",step+1);
            let font=if card_h>=84.{9.6}else{8.3};
            let gap=(card_h*0.255).min(23.);
            let y=cy+(card_h-2.*gap-12.)*0.5;
            for (row,(line,size,color)) in [(&head,font,0x1e3a8a),(desc,8.1,0x334155),(&caption,7.7,0x0F766E)].into_iter().enumerate(){
                self.draw_text.text_style.font_size=size;
                self.draw_text.color=hex_v4(color,1.);
                cell(&mut self.draw_text,cx,tx,y+row as f32*gap,max_width,line);
            }
        }
    }

    fn draw_bom_rfq(&mut self, cx: &mut Cx2d, ox: f32, oy: f32, rw: f32, rh: f32) {
        self.draw_box(
            cx,
            [ox + 8.0, oy + 8.0, rw - 16.0, rh - 16.0],
            6.0,
            hex_v4(0x1b1e26, 1.0),
            hex_v4(0x343948, 1.0),
            1.1,
        );
        self.area = self.draw_prim.area();

        let ix = ox + 20.0;
        let iy = oy + 20.0;
        let iw = (rw - 40.0).max(200.0);

        self.draw_text.text_style.font_size = 11.2;
        self.draw_text.color = hex_v4(0xf1f4fa, 1.0);
        cell(&mut self.draw_text,cx,ix,iy,iw,&format!("工艺与询价汇总 · {} 台 · {}",self.drawing.batch_qty,self.drawing.project_name));
        self.draw_text.text_style.font_size = 8.4;
        self.draw_text.color = hex_v4(0x6de8a2, 1.0);
        cell(&mut self.draw_text,cx,ix,iy+20.,iw,&if self.unpriced>0 {
            format!("仅供检查 · {} 件需修复后核价",self.unpriced)
        } else {format!("单台成本 ¥{} · 模具/夹具 ¥{} · {}",
            format_cny(self.total_unit_cny),format_cny(self.total_tooling_cny),self.drawing.yield_label)});

        let hdr_y = iy + 46.0;
        self.draw_box(cx, [ix, hdr_y, iw, 24.0], 3.0, hex_v4(0x252a36, 1.0), hex_v4(0x3c4356, 1.0), 0.8);
        self.draw_text.text_style.font_size = 8.0;
        self.draw_text.color = hex_v4(0x9ca6bc, 1.0);
        let starts=[0.,iw*0.26,iw*0.37,iw*0.60,iw];
        for (i,title) in ["工艺", "件数","单台成本","预期交付物"].into_iter().enumerate(){
            let pad=if i==0{10.}else{0.};
            cell(&mut self.draw_text,cx,ix+starts[i]+pad,hdr_y+6.,starts[i+1]-starts[i]-pad-6.,title);
        }
        let buckets = self.buckets.clone();
        let row_cnt = buckets.len().clamp(6, 8) as f32;
        let row_h = ((rh - 126.0) / row_cnt - 5.0).clamp(21.0, 36.0);
        for (idx, b) in buckets.iter().take(8).enumerate() {
            let ry = hdr_y + 30.0 + idx as f32 * (row_h + 5.0);
            self.draw_box(
                cx,
                [ix, ry, iw, row_h],
                4.0,
                hex_v4(0x20242e, 1.0),
                hex_v4(0x313746, 1.0),
                0.8,
            );
            let rgb = b.process.rgba();
            self.draw_circle(
                cx,
                [ix + 14.0, ry + row_h * 0.5],
                4.5,
                0.0,
                vec4(rgb[0], rgb[1], rgb[2], 1.0),
            );
            let fields=[b.label.clone(),format!("{} 件",b.part_count),
                if self.unpriced>0 {"待估".into()} else {format!("¥{} ({}%)",format_cny(b.unit_cost_cny),b.share_pct)},b.file_format_hint.clone()];
            for (i,line) in fields.iter().enumerate(){
                let pad=if i==0{26.}else{0.};
                self.draw_text.text_style.font_size=if iw<480.{7.4}else if i==3{7.8}else{8.5};
                self.draw_text.color=hex_v4([0xe6ebf5,0xe6ebf5,0x7ef0ad,0xbcc8dd][i],1.);
                cell(&mut self.draw_text,cx,ix+starts[i]+pad,ry+(row_h-13.)/2.,starts[i+1]-starts[i]-pad-6.,line);
            }
        }
    }
}

impl Widget for IsoDrawingView {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        if rect.size.x < 80.0 || rect.size.y < 80.0 {
            return DrawStep::done();
        }
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        if self.mode!=ShipViewMode::BomRfq && self.drawing.front_edges.is_empty() && self.drawing.top_edges.is_empty(){
            self.draw_text.text_style.font_size=9.;
            self.draw_text.color=hex_v4(0xc6cad7,1.);
            self.draw_text.draw_abs(cx,dvec2((ox+12.) as f64,(oy+15.) as f64),"所选零件无可用投影");
            return DrawStep::done();
        }
        match self.mode {
            ShipViewMode::Dual3D2D => self.draw_blueprint_sheet(cx, ox, oy, rw, rh),
            ShipViewMode::AssemblyGuide => self.draw_assembly_guide(cx, ox, oy, rw, rh),
            ShipViewMode::BomRfq => self.draw_bom_rfq(cx, ox, oy, rw, rh),
        }

        DrawStep::done()
    }

    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ortho_mapping_keeps_points_strictly_inside_view_box() {
        let bx = [20.0, 40.0, 180.0, 120.0];
        for p in [[0.0, 0.0], [1.0, 1.0], [0.5, 0.5], [-0.2, 1.5]] {
            let m = map_ortho_pt(p, bx, 1.6);
            assert!(m[0] >= bx[0] - 1e-4 && m[0] <= bx[0] + bx[2] + 1e-4);
            assert!(m[1] >= bx[1] - 1e-4 && m[1] <= bx[1] + bx[3] + 1e-4);
        }
    }
}
