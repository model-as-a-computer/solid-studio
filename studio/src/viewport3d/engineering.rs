//! Wall, datum and physical fit inspection views.
use super::*;

impl SolidViewport3D {
    /// Synchronize `WallSizing3D` (`LD-21` — Reverse-Sized Wall + Anti-Sink Ribs + Coral Thin-Wall Droop Ghost).
    #[allow(clippy::too_many_arguments)]
    pub fn sync_wall_sizing_stage(
        &mut self,
        cx: &mut Cx,
        part_meshbin_path: &str,
        part_display_name: &str,
        ws: &WallSizingResult,
        picker:Option<bool>,
        boundary:Case,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_dist: f32,
        cam_pan_x: f32,
        cam_pan_y: f32,
    ) {
        self.scene_mode = SceneMode::WallSizing3D;
        self.wall_sizing = ws.clone();
        self.cam.yaw = cam_yaw;
        self.cam.pitch = cam_pitch;
        self.cam.distance = cam_dist;
        self.cam.pan_x = cam_pan_x;
        self.cam.pan_y = cam_pan_y;
        self.ensure_active_part_uploaded(cx, part_meshbin_path, part_display_name);

        self.wall_case=boundary;
        self.wall_picker=picker;
        self.sync_wall_mesh(cx);
        self.area.redraw(cx);
    }

    /// Synchronize `DatumLock3D` (`LD-22` — Golden Locked Datum Rings + 3D Click-to-Comment Spatial Pins).
    #[allow(clippy::too_many_arguments)]
    pub fn sync_datum_lock_stage(
        &mut self,
        cx: &mut Cx,
        graph: &AssemblyGraph,
        fea: &FeaAssemblySummary,
        selected_part_id: &str,
        dl: &DatumLockState,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_dist: f32,
        cam_pan_x: f32,
        cam_pan_y: f32,
    ) {
        self.sync_assembly(
            cx,
            graph,
            fea,
            selected_part_id,
            false,
            cam_yaw,
            cam_pitch,
            cam_dist,
            cam_pan_x,
            cam_pan_y,
            Default::default(),
            true,
        );
        self.scene_mode = SceneMode::DatumLock3D;
        self.datum_lock = dl.clone();
        // Optional subtle exploded inspection in DatumLock mode
        if dl.explode_check {
            for gpu in &mut self.gpu_parts {
                gpu.current_offset = [
                    gpu.peel_vec_world[0] * 0.42,
                    gpu.peel_vec_world[1] * 0.42,
                    gpu.peel_vec_world[2] * 0.42,
                ];
            }
        } else {
            for gpu in &mut self.gpu_parts {
                gpu.current_offset = [0.0, 0.0, 0.0];
            }
        }

        let sig = format!("{}:{}:{}", self.loaded_assembly_sig, dl.datums.len(), dl.explode_check);
        if self.datum_rings_sig != sig {
            if let Some(g) = &self.datum_rings_geom {
                let (v, i) = build_datum_rings_mesh(
                    &dl.datums,
                    self.assembly_center_mm,
                    self.assembly_scale,
                );
                g.update(cx, i, v);
            }
            self.datum_rings_sig = sig;
        }
        self.area.redraw(cx);
    }

    /// Synchronize `PhysicalFit3D` (`LD-23` — Deformed 3D Clash Audit + Interactive Snap & Sweep).
    #[allow(clippy::too_many_arguments)]
    pub fn sync_physical_fit_stage(
        &mut self,
        cx: &mut Cx,
        graph: &AssemblyGraph,
        fea: &FeaAssemblySummary,
        selected_part_id: &str,
        fit: &PhysicalFitState,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_dist: f32,
        cam_pan_x: f32,
        cam_pan_y: f32,
    ) {
        self.sync_assembly(
            cx,
            graph,
            fea,
            selected_part_id,
            false,
            cam_yaw,
            cam_pitch,
            cam_dist,
            cam_pan_x,
            cam_pan_y,
            Default::default(),
            true,
        );
        self.scene_mode = SceneMode::PhysicalFit3D;
        self.physical_fit = fit.clone();

        // Replay the exact linear translations the engine audited, including frame zero.
        for gpu in &mut self.gpu_parts {
            gpu.current_offset=[0.;3];
            if fit.predicted(){
                if let Some(node)=graph.part_by_id(&gpu.part_id){
                    fit_view::update(cx,gpu,fit,&node.meshbin_path,self.assembly_center_mm,self.assembly_scale);
                }
            }
            if let (Some(s),Some(pose))=(&fit.snap,fit.snap_pose()){
                if gpu.part_id==s.counterpart_id{
                    gpu.current_offset=snap_view::dir(s.stroke_axis,pose.stroke_mm as f32*self.assembly_scale);
                }else if gpu.part_id==s.part_id{
                    snap_view::update_flex(cx,gpu,s,pose,self.assembly_center_mm,self.assembly_scale);
                }
            }else if (fit.try_sweep_active || fit.scrubbed) && fit.frames>1 {
                if let Some([x,y,z])=fit.translations_mm.get(&gpu.part_id).copied(){
                    let scale=fit.current_pose().map_or(0.,|p|p.progress_ratio as f32)*self.assembly_scale;
                    gpu.current_offset=[x*scale,z*scale,-y*scale];
                }
            }
        }
        self.area.redraw(cx);
    }

    pub(super) fn draw_datum_lock_scene(&mut self, cx: &mut Cx2d) {
        self.draw_assembly_scene(cx);
        if let Some(rings) = &self.datum_rings_geom {
            self.draw_solid.model = Mat4f::identity();
            self.draw_solid.u_color = vec4(0.98, 0.78, 0.22, 1.0);
            self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, rings);
        }
    }

    pub(super) fn draw_physical_fit_scene(&mut self, cx: &mut Cx2d) {
        let fit=&self.physical_fit;
        let comp=fit.compensated;
        let pose=fit.current_pose().filter(|f|f.progress_ratio>0.);
        for part in &self.gpu_parts {
            let is_clash=if fit.snap_mode{false}else if let Some(f)=pose{
                f.penetration_count>0 && f.pair.as_ref().is_some_and(|ids|ids.contains(&part.part_id))
            }else{!comp && fit.clashes.iter().any(|c|c.part_id==part.part_id || c.other_id==part.part_id)};
            let loose=!fit.snap_mode && pose.is_none() &&
                fit.loose_pairs.iter().any(|(a,b)|a==&part.part_id || b==&part.part_id);
            let col = if is_clash {
                vec4(0.95, 0.25, 0.24, 1.0)
            } else if loose {
                vec4(1.0, 0.65, 0.2, 1.0)
            } else if comp && !part.is_outer_cover {
                vec4(
                    part.color_rgba[0] * 0.55 + 0.14,
                    part.color_rgba[1] * 0.55 + 0.38,
                    part.color_rgba[2] * 0.55 + 0.20,
                    1.0,
                )
            } else {
                vec4(
                    part.color_rgba[0],
                    part.color_rgba[1],
                    part.color_rgba[2],
                    1.0,
                )
            };
            let sel = if is_clash || part.part_id == self.selected_part_id {
                1.0
            } else {
                0.0
            };
            self.draw_solid.model = self.joint_model(&part.part_id,false)
                .unwrap_or_else(||Mat4f::translation(vec3(
                    part.current_offset[0],part.current_offset[1],part.current_offset[2])));
            self.draw_solid.u_color = col;
            self.draw_solid.u_flags = vec4(0.0, sel, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            let geom=fit_view::active(part,fit).map(|f|&f.geom).unwrap_or(&part.geom);
            self.draw_solid.draw(cx,geom);
        }
    }

    pub(super) fn draw_datum_lock_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        let v = &mut self.draw_vec;
        v.begin();
        let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        // Project golden Datum Lock rings onto clean screen badges
        for (idx, dt) in self.datum_lock.datums.iter().take(3).enumerate() {
            let wp = [
                (dt.world_center_mm[0] - self.assembly_center_mm[0]) * self.assembly_scale,
                (dt.world_center_mm[2] - self.assembly_center_mm[2]) * self.assembly_scale,
                -(dt.world_center_mm[1] - self.assembly_center_mm[1]) * self.assembly_scale,
            ];
            if let Some((sx, sy, _)) = project_to_screen(wp, view, proj, rect) {
                let sx = sx.clamp(ox + 26.0, ox + rw - 26.0);
                let sy = sy.clamp(oy + 66.0, oy + rh - 86.0);
                v.clear();
                v.circle(sx, sy, 10.0);
                v.set_color_hex(0xf5c542, 0.95);
                v.stroke(2.0);
                let tag_x = if idx == 0 { ox + 16.0 } else { (ox + rw - 238.0).max(ox + 260.0) };
                let tag_y = oy + 76.0 + (idx as f32) * 48.0;
                if idx == 0 {
                    draw_callout_card_left(
                        v,
                        &mut labels,
                        sx,
                        sy,
                        tag_x,
                        tag_y,
                        246.0,
                        38.0,
                        0xf5c542,
                        format!("候选 {}", truncate_cn(&dt.title_zh, 18)),
                        truncate_cn(&dt.tolerance_spec, 26),
                    );
                } else {
                    draw_callout_card(
                        v,
                        &mut labels,
                        sx,
                        sy,
                        tag_x,
                        tag_y,
                        224.0,
                        38.0,
                        0xf5c542,
                        format!("候选 {}", truncate_cn(&dt.title_zh, 16)),
                        truncate_cn(&dt.tolerance_spec, 24),
                    );
                }
            }
        }

        // Project 3D Spatial Comment Pins (`#1`, `#2`, ...) directly onto their clicked 3D coordinates!
        for pin in &self.datum_lock.pins {
            let Some(zone)=&pin.region else{continue;};
            let mut pt=pin.world_pos;
            if let Some(r)=&pin.offset{pt[r.axis]=r.plane_mm;}
            let c=self.assembly_center_mm;
            let s=self.assembly_scale;
            let offset=self.gpu_parts.iter().find(|p|p.part_id==pin.part_id).map_or([0.;3],|p|p.current_offset);
            let mark=[(pt[0]-c[0])*s+offset[0],(pt[2]-c[2])*s+offset[1],-(pt[1]-c[1])*s+offset[2]];
            if let Some((px, py, _)) = project_to_screen(mark, view, proj, rect) {
                if zone.kind!=solid_geometry::Region::Note {
                    let edge=[mark[0]+zone.radius_mm*s,mark[1],mark[2]];
                    if let Some((ex,ey,_))=project_to_screen(edge,view,proj,rect){
                        v.clear();
                        v.circle(px,py,((ex-px).hypot(ey-py)).max(9.));
                        v.set_color_hex(match zone.kind {
                            solid_geometry::Region::Avoid=>0xe47964,
                            solid_geometry::Region::Grow=>0x66b5ff,
                            _=>0x52d78a,
                        },0.92);
                        v.stroke(2.);
                    }
                }
                if px >= ox + 8.0 && px <= ox + rw - 8.0 && py >= oy + 46.0 && py <= oy + rh - 52.0 {
                    v.clear();
                    v.circle(px, py, 11.5);
                    v.set_color_hex(0x3a84f2, 0.96);
                    v.fill();
                    v.clear();
                    v.circle(px, py, 11.5);
                    v.set_color_hex(0xffffff, 0.94);
                    v.stroke(1.4);
                    labels.push((px - 6.0, py - 5.5, format!("#{}", pin.pin_num), 0xffffff, 8.2));

                    let note_short = truncate_cn(&pin.note, 18);
                    let bw = (note_short.chars().count() as f32 * 8.2 + 24.0).clamp(96.0, 210.0);
                    let bx = (px + 14.0).min(ox + rw - bw - 10.0);
                    let by = (py - 11.0).clamp(oy + 52.0, oy + rh - 76.0);
                    v.clear();
                    v.rounded_rect(bx, by, bw, 22.0, 4.0);
                    v.set_color_hex(0x162235, 0.94);
                    v.fill();
                    v.clear();
                    v.rounded_rect(bx, by, bw, 22.0, 4.0);
                    v.set_color_hex(0x5aa8ff, 0.90);
                    v.stroke(1.0);
                    labels.push((bx + 7.0, by + 4.5, note_short, 0xd8ecff, 7.6));
                }
            }
        }

        // Bottom-left spatial pin hint bar
        let lx = ox + 14.0;
        let ly = oy + rh - 104.0;
        draw_legend_box(v, lx, ly, 268.0, 46.0);
        if self.datum_lock.pin_mode_active {
            labels.push((lx + 10.0, ly + 8.0, "📍 3D 批注模式已开启：单击模型任意位置落针".to_string(), 0x76b8ff, 7.9));
            labels.push((lx + 10.0, ly + 25.0, format!("已落针 {} 处 · 批注将自动同步至右侧 Octos", self.datum_lock.pins.len()), 0xc8d2e4, 7.5));
        } else {
            labels.push((lx + 10.0, ly + 8.0, "几何候选基准与工艺让位建议".to_string(), 0xf5d46e, 7.9));
            labels.push((lx + 10.0, ly + 25.0, "开启左侧「3D 批注模式」可在零件表面直接挂针提要求".to_string(), 0xc4cad6, 7.5));
        }

        v.end(cx);
        self.flush_labels(cx, labels);
    }

    pub(super) fn draw_physical_fit_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        if self.physical_fit.snap_pose().is_some(){
            self.snap_overlay(cx,rect,view,proj);
            return
        }
        let v = &mut self.draw_vec;
        v.begin();
        let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        let fit=&self.physical_fit;
        let pose=fit.current_pose().filter(|f|f.progress_ratio>0.);
        let danger=pose.map_or(fit.clash_count>0 || fit.unresolved>0,|f|f.penetration_count>0 || f.unresolved_pairs>0);
        let accent=if danger{0xf0655b}else if pose.is_none() && fit.loose_count>0 {0xffbf4b}else{0x76b8ff};
        let head=pose.map_or_else(||fit.summary(),|f|format!("{} · {:.2}%",f.worst_pair,f.progress_ratio*100.));
        let sub=pose.map_or_else(||format!("{} · {}",fit.gap_label(),fit.yield_label()),
            |f|format!("{}{} {:+.3} mm",if f.approximate{"估算"}else{""},
                if f.penetration_count>0{"穿透"}else if f.unresolved_pairs>0{"未解"}else{"最小间隙"},f.min_clearance_mm));
        let point=pose.and_then(|f|f.hotspot_mm).map(|p|p.map(|x|x as f32))
            .or(fit.hotspot)
            .or_else(||fit.current_pose()?.hotspot_mm.map(|p|p.map(|x|x as f32)));
        let c=self.assembly_center_mm;
        let s=self.assembly_scale;
        let target_pt=point.map_or([0.;3],|p|[(p[0]-c[0])*s,(p[2]-c[2])*s,-(p[1]-c[1])*s]);
        if let Some((ax, ay, _)) = project_to_screen(target_pt, view, proj, rect) {
            draw_callout_card_left(
                v,
                &mut labels,
                ax.clamp(ox+6.,ox+rw.max(12.)-6.),
                ay.clamp(oy+6.,oy+rh.max(12.)-6.),
                ox + 16.0,
                oy + 76.0,
                274.0,
                42.0,
                accent,
                head,
                sub,
            );
        }

        fit_view::legend(v,&mut labels,fit,&self.gpu_parts,rect,view,proj);
        let tw=(rw-36.).clamp(1.,460.);
        let tx=ox+(rw-tw)*0.5;
        let ty=oy+rh-96.;
        draw_legend_box(v,tx,ty,tw,36.);
        let color=if fit.frames>0 && (!fit.sweep_pass || !fit.drift_pass) {0xff9a8c}else{0x99c8f5};
        if let Some(frame)=fit.current_pose().filter(|_|fit.frames>1){
            let label=if fit.selected_joint.is_some(){fit.joint_caption()}else{"拆装轨迹".into()};
            let pos=if frame.phase=="refined"{format!("加密 {:.2}%",100.*frame.progress_ratio)}
                else{format!("{}/{}",frame.frame_index+1,fit.frames)};
            labels.push((tx+10.,ty+11.,format!("{label} · {pos} · {:+.3} mm",frame.min_clearance_mm),color,7.8));
            let [x,y,w]=motion_view::track(rect);
            v.clear();
            v.rounded_rect(x,y-2.,w,4.,2.);
            v.set_color_hex(0x474b59,0.97);
            v.fill();
            for q in &fit.trace{
                v.clear();
                let warn=q.penetration_count>0 || q.unresolved_pairs>0;
                v.circle(x+w*q.progress_ratio as f32,y,if warn{3.4}else{2.2});
                v.set_color_hex(if warn{0xf96754}else{0x8aa2b4},1.);
                v.fill();
            }
            for q in fit.refined.iter().filter(|p|p.penetration_count>0){
                v.clear();
                v.circle(x+w*q.progress_ratio as f32,y,4.0);
                v.set_color_hex(0xf96754,1.);
                v.fill();
            }
            if let Some(t)=fit.first_contact_ratio{
                v.clear();
                v.rounded_rect(x+w*t-1.8,y-9.,3.6,18.,1.6);
                v.set_color_hex(0xff6539,1.);
                v.fill();
            }
            v.clear();
            v.circle(x+w*frame.progress_ratio as f32,y,6.);
            v.set_color_hex(0xffffff,1.);
            v.fill();
        }else{labels.push((tx+10.,ty+11.,fit.motion_label(),color,7.8));}

        v.end(cx);
        self.flush_labels(cx, labels);
    }
}
