//! Machining setup, fixture orientation, tool positions and annotations.
use super::*;

impl SolidViewport3D {
    /// Synchronize `Cnc3D` (`LD-17B` 5-Axis A/C Dual-Axis Trunnion Machining Center)!
    #[allow(clippy::too_many_arguments)]
    pub fn sync_cnc_stage(
        &mut self,
        cx: &mut Cx,
        part: &PartNode,
        cnc: &CncStageState,
        a_deg: f32,
        c_deg: f32,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_dist: f32,
        cam_pan_x: f32,
        cam_pan_y: f32,
    ) {
        self.scene_mode = SceneMode::Cnc3D;
        self.cnc_state = cnc.clone();
        self.cnc_a_deg = a_deg;
        self.cnc_c_deg = c_deg;
        self.cam.yaw = cam_yaw;
        self.cam.pitch = cam_pitch;
        self.cam.distance = cam_dist;
        self.cam.pan_x = cam_pan_x;
        self.cam.pan_y = cam_pan_y;

        self.ensure_active_part_uploaded(cx, &part.meshbin_path, &part.display_name);

        if cnc.reach_path!=part.meshbin_path {self.cnc_state.reach=Default::default();}
        let reach=self.cnc_state.survey();
        let has_cam_tp = cnc.cam_part_id == part.part_id && cnc.cam_toolpath.is_some();
        let cam_len = cnc.cam_toolpath.as_ref().map_or(0, |s| s.len());
        let signature=format!("{}:{:?}:{}:{}:{has_cam_tp}:{cam_len}",part.meshbin_path,cnc.variant,
            reach.map_or("",|q|q.mesh_sha256.as_str()),cnc.show_coolant);
        if self.cnc_geom_sig!=signature {
            let hx = self.active_part_half[0];
            let hz = self.active_part_half[2];
            let r_platter = hx.max(hz).max(0.75) + 0.34;
            let cradle_half_x = r_platter + 0.44;

            // 1. Fixed Cast-Iron Machine Base + Twin A-Axis Trunnion Yoke Pillars + Cobalt A-Axis Rings
            let (yv, yi) = build_cnc_base_yoke_mesh(cradle_half_x, r_platter);
            if let Some(g) = &self.cnc_base_yoke_geom {
                g.update(cx, yi, yv);
            }

            // 2. A-Axis Tilting Cradle U-Frame (rotates around X by A_deg!)
            let (cv, ci) = build_cnc_cradle_mesh(cradle_half_x, r_platter);
            if let Some(g) = &self.cnc_cradle_geom {
                g.update(cx, ci, cv);
            }

            // 3. C-Axis Circular Rotary Platter + Violet Rotary Ring + 5-Axis High-Rise Vise
            let (pv, pi) = build_cnc_platter_vise_mesh(r_platter, hx.min(0.62));
            if let Some(g) = &self.cnc_platter_vise_geom {
                g.update(cx, pi, pv);
            }

            let scale=1./self.active_part_mm_per_unit;
            let [sx,sy,sz]=part.metrics.bbox_size_mm.map(|m|m*scale);
            let stock=3.*scale;
            let (bv,bi)=build_box_mesh([-sx*0.5-stock,-stock,-sy*0.5-stock],
                [sx*0.5+stock,sz+stock,sy*0.5+stock],1.);
            if let Some(g)=&self.cnc_billet_ghost_geom{g.update(cx,bi,bv);}
            if let Some(segs) = cnc
                .cam_toolpath
                .as_ref()
                .filter(|_| cnc.cam_part_id == part.part_id)
            {
                let (tpv, tpi) = build_cnc_cam_segments_mesh(segs, self.active_origin_mm, scale);
                if let Some(g) = &self.cnc_toolpath_geom {
                    g.update(cx, tpi, tpv);
                }
                let (v, i) = build_cnc_spindle_geometry(scale, cnc.show_coolant);
                if let Some(g) = &self.cnc_spindle_geom {
                    g.update(cx, i, v);
                }
            } else if let Some(q)=reach {
                let (tpv,tpi)=build_cnc_toolpath_mesh(q,self.active_origin_mm,scale);
                if let Some(g)=&self.cnc_toolpath_geom{g.update(cx,tpi,tpv);}
                let (v,i)=build_cnc_spindle_geometry(scale,cnc.show_coolant);
                if let Some(g)=&self.cnc_spindle_geom{g.update(cx,i,v);}
            }
            self.cnc_geom_sig = signature;
        }
        self.area.redraw(cx);
    }

    pub(super) fn draw_cnc_scene(&mut self, cx: &mut Cx2d) {
        let a_rad = self.cnc_a_deg.to_radians();
        let c_rad = self.cnc_c_deg.to_radians();
        let pivot_y = 0.68f32;
        let part_seat_y = 0.22f32;

        // Compose exact 5-Axis A/C Trunnion kinematic chain:
        //   M_cradle = T(0, pivot_y, 0) * Rx(A)
        //   M_platter = M_cradle * Ry(C)
        //   M_part = M_platter * T(0, part_seat_y, 0)
        let m_cradle = mat4_mul(&mat4_translate(0.0, pivot_y, 0.0), &mat4_rot_x(a_rad));
        let m_platter = mat4_mul(&m_cradle, &mat4_rot_y(c_rad));
        let m_part = self.cnc_fixture(&m_platter,part_seat_y);

        // 1. Dark Studio Grid Floor
        if let Some(bed) = &self.pei_bed_geom {
            self.draw_solid.model = Mat4f::translation(vec3(0.0, -0.58, 0.0));
            self.draw_solid.u_flags = vec4(1.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, bed);
        }

        // 2. 5-Axis A/C Trunnion Base + Yokes + Tilting Cradle + C-Axis Rotary Platter & Vise
        if self.cnc_state.show_trunnion {
            if let Some(yoke) = &self.cnc_base_yoke_geom {
                self.draw_solid.model = mat4_translate(0.0, pivot_y, 0.0);
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, yoke);
            }
            if let Some(cradle) = &self.cnc_cradle_geom {
                self.draw_solid.model = m_cradle;
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, cradle);
            }
            if let Some(plat) = &self.cnc_platter_vise_geom {
                self.draw_solid.model = m_platter;
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, plat);
            }
        }

        // 3. Real Loaded Part Mesh rotating LIVE on the A/C Trunnion Platter!
        let show_sharp = if self.cnc_state.show_sharp_corners
        {
            1.0
        } else {
            0.0
        };
        if let Some(part_g) = &self.active_part_geom {
            self.draw_solid.model = m_part;
            self.draw_solid.u_flags = vec4(5.0, 0.0, show_sharp, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, part_g);
        }

        // Surface contacts or real Phase 4 generated CNC CAM rough/finish/drill toolpath.
        if self.cnc_state.show_toolpath
            && (self.cnc_state.survey().is_some() || self.cnc_state.cam_toolpath.is_some())
        {
            if let Some(tp) = &self.cnc_toolpath_geom {
                self.draw_solid.model = m_part;
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, tp);
            }
        }

        // 5. HSK-63A Vertical Spindle + Slim Shrink-Fit Holder + Golden φ6 Ball-Nose Cutter
        //    tracking the live world-space active cut point on the rotating tilted part!
        let tip_world = self.cnc_active_tip_world(&m_part);
        if let Some(spin) = self.cnc_spindle_geom.as_ref().filter(|_|self.cnc_state.pose().is_some()) {
            self.draw_solid.model = mat4_translate(tip_world[0], tip_world[1], tip_world[2]);
            self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, spin);
        }

        // 6. Translucent 6061 Raw Aluminum Billet Ghost enclosing the part
        if self.cnc_state.show_billet_ghost {
            if let Some(bil) = &self.cnc_billet_ghost_geom {
                self.draw_ghost.model = m_part;
                self.draw_ghost.u_clip = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_ghost.u_tint = vec4(0.56, 0.66, 0.78, 0.16);
                self.draw_ghost.draw(cx, bil);
            }
        }
    }

    pub(super) fn cnc_fixture(&self,table:&Mat4f,seat:f32)->Mat4f{
        // Setup 2 is a re-clamp, not 180 degrees of machine travel.
        let base=mat4_mul(table,&mat4_translate(0.,seat,0.));
        if self.cnc_state.pose().is_some_and(|(p,_)|p.setup==2){
            let flip=mat4_mul(&mat4_translate(0.,self.active_part_height,0.),&mat4_rot_x(std::f32::consts::PI));
            mat4_mul(&base,&flip)
        }else{base}
    }

    pub(super) fn cnc_active_tip_world(&self, m_part: &Mat4f) -> [f32; 3] {
        let Some((s,t))=self.cnc_state.pose() else{return [0.;3]};
        let mut center=[0.;3];
        for i in 0..3{
            center[i]=(s.retract_center_mm[i]*(1.-t)+s.ball_center_mm[i]*t-self.active_origin_mm[i])
                /self.active_part_mm_per_unit;
        }
        let q=mat4_mul_vec4(m_part,[center[0],center[2],-center[1],1.]);
        [q[0],q[1],q[2]]
    }

    pub(super) fn draw_cnc_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        let a_rad = self.cnc_a_deg.to_radians();
        let c_rad = self.cnc_c_deg.to_radians();
        let m_cradle = mat4_mul(&mat4_translate(0.0, 0.68, 0.0), &mat4_rot_x(a_rad));
        let m_platter = mat4_mul(&m_cradle, &mat4_rot_y(c_rad));
        let m_part = self.cnc_fixture(&m_platter,0.22);
        let tip_w = self.cnc_active_tip_world(&m_part);
        // Pin the selected feature to the sampled surface, not the bottom
        // of the ball. Tangential contacts are offset by one tool radius.
        let focus = self.cnc_state.feature();
        let marker = focus.and_then(|f|f.contact).map_or(tip_w,|s|{
            let [x,y,z]=std::array::from_fn(|i|
                (s.surface_mm[i]-self.active_origin_mm[i])/self.active_part_mm_per_unit);
            let w=mat4_mul_vec4(&m_part,[x,z,-y,1.]);
            [w[0],w[1],w[2]]
        });

        let v = &mut self.draw_vec;
        v.begin();
        let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        if let Some((sample,_))=self.cnc_state.pose(){
            if let Some((tx,ty,_))=project_to_screen([tip_w[0],tip_w[1]+0.45,tip_w[2]],view,proj,rect){
                draw_callout_card_left(v,&mut labels,tx,ty,ox+16.,oy+82.,212.,42.,0x66bdff,
                    "Ø6 球头刀 · 伸出 25 mm".into(),
                    "Ø20 刀柄 · 夹具与余料待核".into());
            }
            if let Some((px,py,_))=project_to_screen(marker,view,proj,rect){
                use solid_geometry::mill_access::Obstruction;
                let text=match sample.obstruction{
                    Some(Obstruction::Cutter)=>"刀具受阻",
                    Some(Obstruction::Holder)=>"刀柄受阻",
                    Some(Obstruction::Axis)=>"超出轴限",
                    None=>"进退刀采样净空通过",
                };
                let note=match sample.hit_face{
                    Some(id)=>format!("{text} · 面 #{id}"),
                    None=>text.to_string(),
                };
                let color=if sample.obstruction.is_some() || focus.is_some_and(|f|!f.passed()){0xff6d65}else{0x3de0f5};
                let title=if let Some(f)=focus {
                    format!("{} · 面 #{}",f.label(),sample.face)
                }else{
                    format!("装夹 {} · 当前表面 #{}",sample.setup,sample.face)
                };
                let note=if let Some(f)=focus {
                    format!("{} · 装夹 {} · {} 个采样点", f.result(),sample.setup,f.setup_sites.iter().sum::<usize>())
                }else{note};
                draw_callout_card(v,&mut labels,px,py,(ox+rw-224.).max(ox+230.),oy+96.,208.,42.,color,
                    title,note);
            }
        }
        // Callout 3: A/C Dual-Axis Trunnion Cradle (Lower-Left)
        if let Some((cx0, cy0, _)) = project_to_screen([0.0, 0.48, 0.65], view, proj, rect) {
            draw_callout_card_left(
                v,
                &mut labels,
                cx0,
                cy0,
                ox + 16.0,
                (oy + rh - 188.0).max(oy + 150.0),
                214.0,
                42.0,
                0xb084f8,
                format!("● A/C 双轴摇篮转台 (A{:+.0}° · C{:.0}°)", self.cnc_a_deg, self.cnc_c_deg),
                if self.cnc_state.survey().is_some(){"当前零件 · 单点进退刀复核"}else{"尚无可用进刀数据"}.to_string(),
            );
        }

        // Bottom-Left CNC Simulation Color Legend
        let lx = ox + 14.0;
        let ly = oy + rh - 118.0;
        draw_legend_box(v, lx, ly, 196.0, 66.0);
        labels.push((lx + 10.0, ly + 8.0, "CNC 逐面复核 · 不含连刀".to_string(), 0xd8dce8, 8.0));
        for (hex, txt, dx, dy) in [
            (0x4b9eff, "A 轴摇篮倾摆", 10.0, 27.0),
            (0xa478f2, "C 轴圆盘旋转", 98.0, 27.0),
            (0x3de0f5, "可进刀点", 10.0, 45.0),
            (0xf25852, "受阻与内角", 98.0, 45.0),
        ] {
            v.clear();
            v.rounded_rect(lx + dx, ly + dy + 2.0, 8.0, 8.0, 2.0);
            v.set_color_hex(hex, 0.96);
            v.fill();
            labels.push((lx + dx + 12.0, ly + dy, txt.to_string(), 0xc4cad6, 7.5));
        }

        v.end(cx);
        self.flush_labels(cx, labels);
    }
}
