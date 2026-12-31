//! Filament and powder views on the build plate.
use super::*;

impl SolidViewport3D {
    pub fn set_preview_overlay(&mut self, overlay: Option<(String, String, u32)>) {
        self.preview_overlay = overlay;
    }

    /// Instant 0ms single-part 3D preview on the PEI build plate while background FabWorker slices.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_part_preview(
        &mut self,
        cx: &mut Cx,
        part_meshbin_path: &str,
        part_display_name: &str,
        part_color: [f32; 4],
        slicing_in_progress: bool,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_dist: f32,
        cam_pan_x: f32,
        cam_pan_y: f32,
    ) {
        self.scene_mode = SceneMode::FabBeads3D;
        self.slicing_in_progress = slicing_in_progress;
        self.active_part_color = part_color;
        self.beads_data = None;
        self.bead_scene = BeadScene::default();
        self.beads_sig.clear();
        self.bay_report=None;
        self.cam.yaw = cam_yaw;
        self.cam.pitch = cam_pitch;
        self.cam.distance = cam_dist;
        self.cam.pan_x = cam_pan_x;
        self.cam.pan_y = cam_pan_y;
        self.ensure_active_part_uploaded(cx, part_meshbin_path, part_display_name);
        self.area.redraw(cx);
    }

    /// Synchronize `FabBeads3D` (`LD-16B`) with real `SBD1` extruded filament beads.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_fab_beads(
        &mut self,
        cx: &mut Cx,
        beads: &BeadsFile,
        part_meshbin_path: &str,
        orientation_deg: u16,
        stream_key: &str,
        bay_report: Option<&str>,
        part_display_name: &str,
        infill_label: &str,
        has_supports: bool,
        fdm_layers: FdmLayerVisibility,
        active_layer: u32,
        active_move: u32,
        bead_color_mode: BeadColorMode,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_dist: f32,
        cam_pan_x: f32,
        cam_pan_y: f32,
    ) {
        self.scene_mode = SceneMode::FabBeads3D;
        self.slicing_in_progress = false;
        self.active_part_name = part_display_name.to_string();
        self.cam.yaw = cam_yaw;
        self.cam.pitch = cam_pitch;
        self.cam.distance = cam_dist;
        self.cam.pan_x = cam_pan_x;
        self.cam.pan_y = cam_pan_y;
        if self.bead_color_mode!=bead_color_mode || self.bay_report.is_some()!=bay_report.is_some() {
            self.beads_dirty=true;
        }
        self.bay_report=bay_report.map(str::to_owned);
        self.bead_color_mode = bead_color_mode;
        self.infill_label = infill_label.to_string();
        self.has_overhang_supports = has_supports;
        let vis_changed = self.fdm_layers.show_outer_wall != fdm_layers.show_outer_wall
            || self.fdm_layers.show_inner_wall != fdm_layers.show_inner_wall
            || self.fdm_layers.show_infill != fdm_layers.show_infill
            || self.fdm_layers.show_supports != fdm_layers.show_supports
            || self.fdm_layers.show_travel != fdm_layers.show_travel;
        self.fdm_layers = fdm_layers;
        if vis_changed {
            self.beads_dirty = true;
        }

        let new_sig = format!(
            "{stream_key}:{orientation_deg}:{}:{}:{}:{:.2}",
            part_meshbin_path,
            beads.layer_count,
            beads.segments.len(),
            beads.layer_height_mm
        );
        let layer_clamped = active_layer.clamp(1, beads.layer_count.max(1));
        let max_moves = beads.moves_in_layer(layer_clamped);
        let move_clamped = active_move.clamp(1, max_moves);

        let need_reload = self.beads_sig != new_sig || self.beads_data.is_none();
        let refresh_layers = need_reload || self.active_layer != layer_clamped || self.beads_dirty;
        let refresh_move = refresh_layers || self.active_move != move_clamped;
        if need_reload {
            let mesh = if part_meshbin_path.is_empty() {
                None
            } else {
                TriMesh::read_meshbin(Path::new(part_meshbin_path))
            };
            self.bead_scene = BeadScene::load(cx, beads, mesh, orientation_deg);
            self.beads_data = Some(beads.clone());
            self.beads_sig = new_sig;
        }
        self.active_layer = layer_clamped;
        self.active_move = move_clamped;
        if refresh_move {
            self.bead_scene.update(cx, beads, DrawLayer {
                layer: (layer_clamped - 1) as u16,
                step: move_clamped - 1,
                visibility: self.fdm_layers,
                color: self.bead_color_mode,
                highlight: self.bay_report.is_none(),
            }, refresh_layers);
            self.beads_dirty = false;
        }
        self.area.redraw(cx);
    }

    /// Show the selected powder build or a single member in its original orientation.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_sls_stage(
        &mut self,
        cx: &mut Cx,
        part_display_name: &str,
        sls: &SlsStageState,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_dist: f32,
        cam_pan_x: f32,
        cam_pan_y: f32,
    ) {
        self.scene_mode = SceneMode::Sls3D;
        self.sls_state = sls.clone();
        self.cam.yaw = cam_yaw;
        self.cam.pitch = cam_pitch;
        self.cam.distance = cam_dist;
        self.cam.pan_x = cam_pan_x;
        self.cam.pan_y = cam_pan_y;
        self.active_part_name=part_display_name.into();
        let Some(job)=&sls.preview else{self.area.redraw(cx);return;};
        let key=format!("sls:{}",job.key);
        if self.active_part_sig!=key{
            let (v,i)=sla_model(&job.triangles,false,0.);
            if let Some(g)=&self.active_part_geom{g.update(cx,i,v);}
            self.active_part_height=job.height;
            self.active_part_sig=key;
        }
        let y=sls.phase_t.clamp(0.,1.)*job.height;
        // Both buffers are camera independent and persist when hidden.
        let section=(job.key.clone(),y.to_bits());
        if self.sls_section_key.as_ref()==Some(&section){
            self.area.redraw(cx);
            return;
        }
        self.sls_section_key=Some(section);
        self.sls_hit=false;
        if let Some(g)=&self.sls_bed_geom{
            let (mut v,mut i)=build_sls_bed_mesh(y+0.06,job.bed_xz);
            sls_section_cap(&job.triangles,y,&mut v,&mut i);
            g.update(cx,i,v);
        }
        if let Some(g)=&self.sls_laser_geom{
            if let Some(spot)=sls_section_hit(&job.triangles,y){
                let (v,i)=build_sls_laser_mesh(spot);
                g.update(cx,i,v);
                self.sls_hit=true;
            }
        }
        self.area.redraw(cx);
    }

    pub(super) fn draw_sls_scene(&mut self, cx: &mut Cx2d) {
        if self.sls_state.preview.is_none(){return;}
        let y_sinter = 0.06 + self.sls_state.phase_t.clamp(0.0, 1.0) * self.active_part_height;
        // 1. Industrial SLS powder-bed chamber frame & powder cake surface
        if let Some(bed) = &self.sls_bed_geom {
            self.draw_solid.model = Mat4f::identity();
            self.draw_solid.u_color = vec4(0.76, 0.78, 0.82, 1.0);
            self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, bed);
        }
        // 2. Every part placed in the current tray, with one shared transform.
        if let Some(part) = &self.active_part_geom {
            self.draw_solid.model = mat4_translate(0.0, 0.06, 0.0);
            self.draw_solid.u_color = vec4(0.16, 0.78, 0.78, 1.0);
            self.draw_solid.u_flags = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(2.0, y_sinter, 1.0, 1.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, part);

            // Unsintered upper powder-cake preview ghost
            self.draw_ghost.model = mat4_translate(0.0, 0.06, 0.0);
            self.draw_ghost.u_clip = vec4(2.0, y_sinter, 2.0, 0.0);
            self.draw_ghost.u_tint = vec4(0.32, 0.86, 0.86, 0.20);
            self.draw_ghost.draw(cx, part);

        }
        // The marker follows a real edge of the section, not a machine toolpath.
        if self.sls_state.show_laser && self.sls_hit {
            if let Some(laser) = &self.sls_laser_geom {
                self.draw_solid.model = Mat4f::identity();
                self.draw_solid.u_color = vec4(0.20, 0.94, 0.92, 1.0);
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, laser);
            }
        }
    }

    pub(super) fn draw_fab_beads_scene(&mut self, cx: &mut Cx2d) {
        if let Some(bed) = &self.pei_bed_geom {
            self.draw_solid.model = Mat4f::identity();
            self.draw_solid.u_color = vec4(0.12, 0.13, 0.15, 1.0);
            self.draw_solid.u_flags = vec4(1.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, bed);
        }

        if self.beads_data.is_none() {
            if let Some(prev) = &self.active_part_geom {
                self.draw_solid.model = Mat4f::identity();
                self.draw_solid.u_color = vec4(
                    self.active_part_color[0],
                    self.active_part_color[1],
                    self.active_part_color[2],
                    self.active_part_color[3],
                );
                self.draw_solid.u_flags = vec4(0.0, 1.0, 0.0, 0.0);
                self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, prev);
            }
            return;
        }

        let bmode = match self.bead_color_mode {
            BeadColorMode::Role => 0.0,
            BeadColorMode::Speed => 1.0,
            BeadColorMode::Flow => 2.0,
        };
        for beads in [&self.bead_scene.history, &self.bead_scene.current].into_iter().flatten() {
            self.draw_solid.model = Mat4f::identity();
            self.draw_solid.u_color = vec4(1.0, 1.0, 1.0, 1.0);
            self.draw_solid.u_flags = vec4(2.0, 0.0, bmode, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, beads);
        }

        if let (None, Some(noz)) = (&self.bay_report,&self.nozzle_geom) {
            let t = self.bead_scene.tip;
            self.draw_solid.model = Mat4f::translation(vec3(t[0], t[1], t[2]));
            self.draw_solid.u_color = vec4(0.86, 0.67, 0.28, 1.0);
            self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, noz);
        }

        if self.fdm_layers.show_ghost {
            if let (Some(ghost), Some(beads)) = (&self.bead_scene.ghost, &self.beads_data) {
                if let Some(z) = beads.extrusion_z_mm(self.active_layer).filter(|_| self.active_layer < beads.layer_count) {
                    let clip_y = self.bead_scene.clip_height(z);
                    self.draw_ghost.model = Mat4f::identity();
                    self.draw_ghost.u_clip = vec4(2.0, clip_y, 0.0, 0.0);
                    self.draw_ghost.u_tint = vec4(0.42, 0.48, 0.58, 0.18);
                    self.draw_ghost.draw(cx, ghost);
                }
            }
        }
    }

    pub(super) fn draw_sls_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        let v = &mut self.draw_vec;
        v.begin();
        let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        let sls=&self.sls_state;
        if let Some(job)=&sls.preview{
            let [bottom,top]=job.z_mm;
            let c=&job.tray.placements[job.active_index];
            let [x,z]=job.anchor_xz;
            let height=(bottom+(top-bottom)*sls.phase_t as f64).clamp(c.bounds_min_mm[2],c.bounds_max_mm[2]);
            let y=0.06+((height-bottom)/(top-bottom))as f32*job.height;
            if let Some((ax, ay, _)) = project_to_screen([x, y, z], view, proj, rect) {
            draw_callout_card_left(
                v,
                &mut labels,
                ax.clamp(ox + 4., (ox + rw - 4.).max(ox+4.)),
                ay.clamp(oy + 4., (oy + rh - 4.).max(oy+4.)),
                ox + 16.0,
                oy + 78.0,
                258.0,
                42.0,
                0x26d0ce,
                format!("● SLS 尼龙烧结 · {}", truncate_cn(&self.active_part_name, 12)),
                format!(
                    "{} · 分层示意 {:.0}%",
                    self.sls_state.material_label,
                    self.sls_state.phase_t * 100.0
                ),
            );
            }
            if rw>=467. && rh>=400. {
                let size=if rw>680.{128.}else{92.};
                let x=ox+rw-size-24.;
                let y=oy+101.;
                draw_legend_box(v,x-8.,y-25.,size+16.,size+52.);
                labels.push((x,y-19.,format!("粉箱 {} · 俯视",job.tray.tray),0xd8e0ef,8.));
                v.clear();v.rounded_rect(x,y,size,size,1.);
                v.set_color_hex(0x12151d,1.);v.fill();
                let step=size/job.tray.bed_mm[0] as f32;
                for i in 1..7{
                    let d=step*(50*i)as f32;
                    v.clear();v.move_to(x+d,y);v.line_to(x+d,y+size);
                    v.move_to(x,y+d);v.line_to(x+size,y+d);v.set_color_hex(0x49546a,0.52);v.stroke(0.6);
                }
                for (index,p) in job.tray.placements.iter().enumerate(){
                    let [a,b,lo]=p.bounds_min_mm;
                    let [c,d,hi]=p.bounds_max_mm;
                    let w=(step*(c-a)as f32).max(0.6);
                    let h=(step*(d-b)as f32).max(0.6);
                    let selected=index==job.active_index;
                    let color=if !p.powder_escape.clear(){0xff975b}else if selected{0x25e5da}else{0x839bd0};
                    v.clear();v.rounded_rect(x+step*a as f32,y+size-step*d as f32,w,h,0.);
                    v.set_color_hex(color,if (lo..=hi).contains(&(bottom+(top-bottom)*sls.phase_t as f64)){
                        if selected{1.}else{0.78}
                    }else{0.22});
                    v.fill();
                }
                labels.push((x,y+size+4.,format!("{} mm · {} 件",job.tray.bed_mm[0],job.tray.placements.len()),0xb0bbd4,7.8));
            }
        }

        let lx = ox + 14.0;
        let ly = oy + rh - 118.0;
        draw_legend_box(v, lx, ly, 248.0, 60.0);
        labels.push((lx+10.,ly+8.,truncate_cn(&sls.status,31),0x62ecea,8.));
        if let Some(job)=&sls.preview{
            let [bottom,top]=job.z_mm;
            let z=bottom+(top-bottom)*sls.phase_t as f64;
            labels.push((lx+10.,ly+26.,format!("层高位置 Z {z:.2} mm · 包络边距 ≥5 mm"),0xd4d8e4,7.6));
            labels.push((lx+10.,ly+42.,if sls.show_nesting{"当前粉箱 · 视图缩放至零件"}else{"单件特写 · 按原方向显示"}.into(),0x89f0c0,7.5));
        }
        v.end(cx);
        self.flush_labels(cx, labels);
    }

    pub(super) fn draw_beads_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        let Some(beads) = &self.beads_data else {
            let ox = rect.pos.x as f32;
            let oy = rect.pos.y as f32;
            let rh = rect.size.y as f32;
            if self.slicing_in_progress {
                let v = &mut self.draw_vec;
                v.begin();
                draw_legend_box(v, ox + 16.0, oy + 62.0, 280.0, 44.0);
                v.end(cx);
                let labels = vec![
                    (
                        ox + 26.0,
                        oy + 70.0,
                        format!("● 正在生成打印路径 · {}", truncate_cn(&self.active_part_name, 16)),
                        0xf4ca72,
                        8.5,
                    ),
                    (
                        ox + 26.0,
                        oy + 87.0,
                        "可旋转查看模型，或在下方停止切片".to_string(),
                        0xc8ceda,
                        7.8,
                    ),
                ];
                self.flush_labels(cx, labels);
            } else if let Some((title, sub, hex)) = self.preview_overlay.clone() {
                let v = &mut self.draw_vec;
                v.begin();
                let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();
                let top_anchor = [0.0f32, self.active_part_height.max(0.18) * 0.82, 0.0];
                if let Some((ax, ay, _)) = project_to_screen(top_anchor, view, proj, rect) {
                    draw_callout_card_left(
                        v,
                        &mut labels,
                        ax,
                        ay,
                        ox + 16.0,
                        oy + 74.0,
                        276.0,
                        42.0,
                        hex,
                        truncate_cn(&title, 28),
                        truncate_cn(&sub, 34),
                    );
                }
                let lx = ox + 14.0;
                let ly = oy + rh - 114.0;
                draw_legend_box(v, lx, ly, 292.0, 56.0);
                labels.push((lx + 10.0, ly + 8.0, truncate_cn(&title, 32), hex, 8.0));
                labels.push((lx + 10.0, ly + 26.0, truncate_cn(&sub, 38), 0xd8dce8, 7.5));
                labels.push((
                    lx + 10.0,
                    ly + 41.0,
                    "左键旋转 · 滚轮缩放 · 左侧参数调整后实时重算".to_string(),
                    0x98a4bc,
                    7.2,
                ));
                v.end(cx);
                self.flush_labels(cx, labels);
            }
            return;
        };

        let v = &mut self.draw_vec;
        v.begin();
        let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        let total_layers = beads.layer_count.max(1);
        let layer = self.active_layer.clamp(1, total_layers);
        let z_mm = beads.extrusion_z_mm(layer)
            .map_or_else(|| "—".to_string(), |z| format!("{z:.2} mm"));
        let ratio = layer.saturating_sub(1) as f32 / total_layers.saturating_sub(1).max(1) as f32;

        if let Some(report)=&self.bay_report {
            // Fab's device report only identifies the layer. Never display a
            // fictional realtime nozzle coordinate or seek control in Ship.
            self.scrubber_rect=Rect::default();
            let left=ox+16.;
            let top=oy+rh-120.;
            let width=(rw-32.).min(492.);
            let (status,material)=report.split_once('\n').unwrap_or((report,""));
            draw_legend_box(v,left,top,width,100.);
            let name=truncate_cn(&self.active_part_name,18);
            labels.push((left+14.,top+10.,format!("虚拟打印  ·  {status}  ·  {name}"),0x73deac,9.2));
            labels.push((left+14.,top+33.,format!("第 {layer} / {total_layers} 层    Z {z_mm}    ·    本层完整路径预览"),0xe1e4ee,8.6));
            labels.push((left+14.,top+55.,material.into(),0xb8c2d5,8.2));
            for (value,hex) in [(1.,0x3a404d),(layer as f32/total_layers as f32,0x56d29f)] {
                v.clear();
                v.rounded_rect(left+14.,top+80.,((width-28.)*value).max(4.),5.,2.5);
                v.set_color_hex(hex,1.);
                v.fill();
            }
            v.end(cx);
            self.flush_labels(cx,labels);
            return;
        }

        if let Some((nx, ny, _)) = project_to_screen(self.bead_scene.tip, view, proj, rect) {
            draw_callout_card_left(
                v,
                &mut labels,
                nx,
                ny,
                ox + 16.0,
                oy + 88.0,
                224.0,
                44.0,
                0xf2c464,
                format!("● {:.1} mm 喷嘴 · 第 {} 步 · {}", beads.nozzle_mm, self.active_move,
                    if self.bead_scene.traveling { "空走" } else { "挤出" }),
                format!("真实三维丝管 + {}", self.infill_label),
            );
        }

        if self.has_overhang_supports {
            if let Some(sup_w) = self.bead_scene.support {
                if let Some((sx, sy, _)) = project_to_screen(sup_w, view, proj, rect) {
                    let bw = 196.0;
                    draw_callout_card(
                        v,
                        &mut labels,
                        sx,
                        sy,
                        (ox + rw - bw - 68.0).max(ox + 260.0),
                        oy + 96.0,
                        bw,
                        42.0,
                        0xa478f2,
                        "● 悬垂区 · 紫罗兰支撑路径".to_string(),
                        "拆除难度与接触面需试打确认".to_string(),
                    );
                }
            }
        }

        // Bottom-Left 6-role legend
        let lx = ox + 14.0;
        let lw = 152.0;
        let lh = 144.0;
        let ly = oy + rh - lh - 56.0;
        draw_legend_box(v, lx, ly, lw, lh);
        labels.push((lx + 10.0, ly + 8.0, "挤出丝路径图例".to_string(), 0xd8dce8, 8.0));
        for (i, (hex, txt)) in [
            (0xef822b, "外墙丝路"),
            (0xf0b840, "内墙丝路"),
            (0x32bdd8, "填充丝路"),
            (0x9b72ee, "悬垂自动支撑"),
            (0x66bdff, "喷头空驶轨迹"),
            (0x50c885, "当前正在挤出丝"),
        ]
        .iter()
        .enumerate()
        {
            let ry_row = ly + 28.0 + i as f32 * 18.0;
            v.clear();
            v.rounded_rect(lx + 10.0, ry_row + 2.0, 8.0, 8.0, 2.0);
            v.set_color_hex(*hex, 0.96);
            v.fill();
            labels.push((lx + 23.0, ry_row, (*txt).to_string(), 0xc4cad6, 7.7));
        }

        // Right-edge interactive vertical layer rail
        let rail_w = 26.0f32;
        let rail_h = (rh * 0.42).clamp(180.0, 248.0);
        let rail_x = ox + rw - rail_w - 14.0;
        let rail_y = oy + rh * 0.28;
        self.scrubber_rect = Rect {
            pos: dvec2((rail_x - 14.0) as f64, (rail_y - 8.0) as f64),
            size: dvec2((rail_w + 24.0) as f64, (rail_h + 16.0) as f64),
        };
        v.clear();
        v.rounded_rect(rail_x, rail_y, rail_w, rail_h, 10.0);
        v.set_color_hex(0x1f2027, 0.93);
        v.fill();
        v.clear();
        v.rounded_rect(rail_x, rail_y, rail_w, rail_h, 10.0);
        v.set_color_hex(0x3c404e, 0.90);
        v.stroke(1.0);
        labels.push((rail_x + 5.0, rail_y + 7.0, total_layers.to_string(), 0xb8becb, 7.4));
        labels.push((rail_x + 10.0, rail_y + rail_h - 18.0, "1".to_string(), 0xb8becb, 7.4));

        let track_x = rail_x + rail_w * 0.5;
        let track_top = rail_y + 24.0;
        let track_bot = rail_y + rail_h - 24.0;
        let track_len = (track_bot - track_top).max(40.0);
        let thumb_y = track_bot - ratio * track_len;
        v.clear();
        v.rounded_rect(track_x - 2.0, track_top, 4.0, track_len, 2.0);
        v.set_color_hex(0x363946, 0.92);
        v.fill();
        v.clear();
        v.rounded_rect(track_x - 2.2, thumb_y, 4.4, (track_bot - thumb_y).max(2.0), 2.0);
        v.set_color_hex(0x48c882, 0.95);
        v.fill();
        v.clear();
        v.circle(track_x, thumb_y, 5.0);
        v.set_color_hex(0xffffff, 1.0);
        v.fill();

        let pill_w = 114.0f32;
        let pill_x = rail_x - pill_w - 8.0;
        let pill_y = thumb_y - 11.0;
        v.clear();
        v.rounded_rect(pill_x, pill_y, pill_w, 22.0, 5.0);
        v.set_color_hex(0x1b2722, 0.95);
        v.fill();
        v.clear();
        v.rounded_rect(pill_x, pill_y, pill_w, 22.0, 5.0);
        v.set_color_hex(0x48c47e, 0.85);
        v.stroke(1.0);
        labels.push((pill_x + 8.0, pill_y + 5.0, format!("{layer} 层 · {z_mm}"), 0x66e49e, 8.0));

        v.end(cx);
        self.flush_labels(cx, labels);
    }
}
