//! Mold setup, rendering and cooling overlays.
use super::*;

impl SolidViewport3D {
    pub fn set_mold_parting_segments(&mut self, segs: &[[[f32; 3]; 2]], step_mm: f32) {
        self.mold_parting_segments = segs.to_vec();
        self.mold_parting_step_mm = step_mm;
    }

    /// Synchronize `Mold3D` (`LD-17` Demold + `LD-17A` DFM Morph + Moldflow + `LD-19` Cooling & 5x Warpage)!
    #[allow(clippy::too_many_arguments)]
    pub fn sync_mold_stage(
        &mut self,
        cx: &mut Cx,
        part: &PartNode,
        mold: &MoldStageState,
        filling:Option<&std::sync::Arc<FillPreview>>,
        field:FillField,
        solution: Option<crate::state::CoolingReport<'_>>,
        original_mesh:&str,
        review_label:&str,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_dist: f32,
        cam_pan_x: f32,
        cam_pan_y: f32,
    ) {
        self.scene_mode = SceneMode::Mold3D;
        self.mold_state = mold.clone();
        self.has_cooling_solution=solution.is_some();
        self.mold_metrics_cache=solution.as_ref().map(solved_metrics).unwrap_or_default();
        self.mold_review_label=review_label.into();
        self.cam.yaw = cam_yaw;
        self.cam.pitch = cam_pitch;
        self.cam.distance = cam_dist;
        self.cam.pan_x = cam_pan_x;
        self.cam.pan_y = cam_pan_y;

        self.ensure_active_part_uploaded(cx, &part.meshbin_path, &part.display_name);
        if mold.sub_mode==MoldSubMode::Moldflow{self.sync_fill(cx,filling,field);}

        let hx = self.active_part_half[0];
        let hz = self.active_part_half[2];
        let hy = self.active_part_height;

        let signature=format!("{}:{}{}",part.meshbin_path.len(),part.meshbin_path,original_mesh);
        if self.mold_geom_sig != signature {
            self.original_mold_geom=None;
            if original_mesh!=part.meshbin_path {
                if let Some(old)=TriMesh::read_meshbin(Path::new(original_mesh)){
                    let [x,y,z]=self.active_origin_mm;
                    let k=self.active_part_mm_per_unit;
                    let tris=old.indices.as_chunks::<3>().0.iter().map(|t| t.map(|idx| {
                        let p=old.positions[idx as usize];
                        [(p[0]-x)/k,(p[2]-z)/k,(y-p[1])/k]
                    }));
                    let (verts,indices)=faceted_mesh(tris,0.);
                    let geom=Geometry::new(cx);
                    geom.update(cx,indices,verts);
                    self.original_mold_geom=Some(geom);
                }
            }
            let pad = 0.56f32;
            let bx = hx + pad;
            let bz = hz + pad;

            // 1. Translucent Steel-Blue Upper Cavity Block + Golden Sprue Bushing
            let (cv, ci) = build_box_mesh([-bx, 0.0, -bz], [bx, 0.42, bz], 1.0);
            if let Some(g) = &self.mold_cavity_geom {
                g.update(cx, ci, cv);
            }
            let (spv, spi) = build_frustum_mesh(18, 0.42, 0.22, 0.66, 0.14, 0.0);
            if let Some(g) = &self.mold_sprue_geom {
                g.update(cx, spi, spv);
            }

            // 2. Solid Machined Lower Core Plate + Translucent LD-19 Mold Housing Envelope
            let (cov, coi) = build_box_mesh([-bx, -0.44, -bz], [bx, -0.02, bz], 1.0);
            if let Some(g) = &self.mold_core_geom {
                g.update(cx, coi, cov);
            }
            let (hv, hi) = build_box_mesh(
                [-hx - 0.44, -0.30, -hz - 0.42],
                [hx + 0.44, hy + 0.48, hz + 0.42],
                1.0,
            );
            if let Some(g) = &self.mold_housing_geom {
                g.update(cx, hi, hv);
            }

            // 3. 4 Chrome Corner Guide Pillars (sleek diameter so they never block the part)
            let (pv, pi) = build_guide_pillars_mesh(bx - 0.16, bz - 0.16, -0.02, hy + 0.96);
            if let Some(g) = &self.mold_pillars_geom {
                g.update(cx, pi, pv);
            }

            // 4. 8 Chrome Ejector Pins underneath the part (Demold mode baseline)
            let (ev, ei) = build_ejector_pins_mesh(hx * 0.72, hz * 0.72, -0.42, 0.0);
            if let Some(g) = &self.mold_ejectors_geom {
                g.update(cx, ei, ev);
            }

            // 5. 2 Violet Side-Action Sliders on +X and -X flanks
            let s_h = (hy * 0.52).clamp(0.28, 0.58);
            let s_z = (hz * 0.48).clamp(0.24, 0.50);
            let (s1v, s1i) = build_box_mesh([hx + 0.04, 0.06, -s_z], [hx + 0.56, 0.06 + s_h, s_z], 4.0);
            if let Some(g) = &self.mold_slider_pos_geom {
                g.update(cx, s1i, s1v);
            }
            let (s2v, s2i) = build_box_mesh([-hx - 0.56, 0.06, -s_z], [-hx - 0.04, 0.06 + s_h, s_z], 4.0);
            if let Some(g) = &self.mold_slider_neg_geom {
                g.update(cx, s2i, s2v);
            }

            self.mold_geom_sig = signature;
            self.mold_cooling_sig.clear();
            self.mold_warp_sig.clear();
            self.mold_bvh_sig.clear();
        }

        // The same resin and mesh can produce different fields after a
        // gate edit, a coolant change or a material change in the tool.
        let study=solution.as_ref().and_then(|r|r.packing["studio_revision"].as_str()).unwrap_or("");
        let resin = mold.active_resin();
        let bvh_sig = format!(
            "{}:{}:{:.1}:{study}",
            part.meshbin_path, resin.id, mold.ejector_pin_dia_mm
        );
        if let Some(report)=solution.as_ref().filter(|_|self.mold_bvh_sig!=bvh_sig){
            let pins=solved_ejectors(report,self.active_origin_mm,self.active_part_mm_per_unit);
            let pack = build_bvh_ejector_pins_and_rings(
                &pins,
                -0.44,
                mold.ejector_pin_dia_mm,
                self.active_part_mm_per_unit,
            );
            if let Some(g) = &self.mold_bvh_pins_geom {
                g.update(cx, pack.pin_indices, pack.pin_verts);
            }
            if let Some(g) = &self.mold_pin_rings_geom {
                g.update(cx, pack.ring_indices, pack.ring_verts);
            }
            self.mold_pin_anchor_world = pack.anchor;
            self.mold_bvh_sig = bvh_sig;
        }

        if let Some(r)=&solution {
            let cool_sig=format!("{}:{}:{:?}:{study}",part.meshbin_path,resin.id,mold.cooling_type);
            if self.mold_cooling_sig!=cool_sig{
                let (cv,ci,anchor)=solved_channels(r.cycle,self.active_origin_mm,self.active_part_mm_per_unit);
                if let Some(g)=&self.mold_cooling_geom{g.update(cx,ci,cv);}
                self.mold_cool_anchor_world=anchor;
                self.mold_cooling_sig=cool_sig;
            }
            let warp_sig=format!("{}:{:?}",self.mold_cooling_sig,mold.warpage_scale);
            if self.mold_warp_sig!=warp_sig {
                let Some((wv,wi,anchor))=warped_part(&self.active_part_raw_verts,&self.active_part_raw_indices,
                    r.warp,self.active_origin_mm,self.active_part_mm_per_unit,mold.warpage_scale) else{
                    self.mold_warp_sig.clear();
                    self.has_cooling_solution=false;
                    self.area.redraw(cx);
                    return;
                };
                if let Some(g)=&self.mold_warped_part_geom{g.update(cx,wi,wv);}
                self.mold_warp_anchor_world=anchor;
                self.mold_warp_sig=warp_sig;
            }
        }else{
            self.mold_cooling_sig.clear();
            self.mold_warp_sig.clear();
        }
        self.area.redraw(cx);
    }

    pub(super) fn draw_mold_scene(&mut self, cx: &mut Cx2d) {
        let t = self.mold_state.phase_t.clamp(0.0, 1.0);
        let hy = self.active_part_height;

        if self.mold_state.sub_mode==MoldSubMode::Moldflow{self.draw_fill(cx,t);return;}
        // ---- LD-19 4th Mold Sub-Stage: Real 3D Cooling Channels + 5x Warpage Heatmap + BVH Ejector Stress ----
        if self.mold_state.sub_mode == MoldSubMode::CoolingWarpage {
            // 1. Dark Studio Floor Grid
            if let Some(bed) = &self.pei_bed_geom {
                self.draw_solid.model = Mat4f::translation(vec3(0.0, -0.46, 0.0));
                self.draw_solid.u_color = vec4(0.12, 0.13, 0.15, 1.0);
                self.draw_solid.u_flags = vec4(1.0, 0.0, 0.0, 0.0);
                self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, bed);
            }

            if !self.has_cooling_solution {
                if let Some(orig)=&self.active_part_geom{
                    self.draw_solid.model=Mat4f::identity();
                    self.draw_solid.u_color=vec4(0.58,0.64,0.72,1.);
                    self.draw_solid.u_flags=vec4(0.,0.,0.,0.);
                    self.draw_solid.draw(cx,orig);
                }
                return;
            }
            // 2. Real BVH-Anchored Underside Chrome Ejector Pins + Glowing Stress-Whitening Alert Rings
            if self.mold_state.show_ejector_stress {
                if let Some(pins) = &self.mold_bvh_pins_geom {
                    self.draw_solid.model = Mat4f::identity();
                    self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                    self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                    self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                    self.draw_solid.draw(cx, pins);
                }
                if let Some(rings) = &self.mold_pin_rings_geom {
                    self.draw_solid.model = Mat4f::identity();
                    self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                    self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                    self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                    self.draw_solid.draw(cx, rings);
                }
            }

            // 3. Real 3D Conformal / Straight-Drilled Cooling Water Loops (Inlet Cyan -> Outlet Coral!)
            if self.mold_state.show_cooling_channels {
                if let Some(pipes) = &self.mold_cooling_geom {
                    self.draw_solid.model = Mat4f::identity();
                    self.draw_solid.u_flags = vec4(7.0, 0.0, 0.0, 0.0);
                    self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                    self.draw_solid.u_extra = vec4(t, 0.0, 0.0, 0.0);
                    self.draw_solid.draw(cx, pipes);
                }
            }

            // 4. Real 5x Warped Part Mesh with Crisp Thermal/Warpage Heatmap (Mode 4, submode = 3.0)
            if let Some(warped) = &self.mold_warped_part_geom {
                self.draw_solid.model = Mat4f::identity();
                self.draw_solid.u_color = vec4(0.0, 0.0, 0.0, 1.0);
                self.draw_solid.u_flags = vec4(
                    4.0,
                    0.0,
                    3.0,
                    if self.mold_state.show_warpage_heatmap { 1.0 } else { 0.0 },
                );
                self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                self.draw_solid.u_extra = vec4(t, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, warped);
            }

            // 5. Subtle Translucent Violet Undistorted Original CAD Ghost (for visual 5x deviation comparison!)
            if self.mold_state.show_warpage_ghost {
                if let Some(orig) = &self.active_part_geom {
                    self.draw_ghost.model = Mat4f::identity();
                    self.draw_ghost.u_clip = vec4(0.0, 0.0, 0.0, 0.0);
                    self.draw_ghost.u_tint = vec4(0.70, 0.48, 0.98, 0.22);
                    self.draw_ghost.draw(cx, orig);
                }
            }

            // 6. Translucent Steel-Blue Mold Housing Shell Enclosing the Cooling Loops
            if self.mold_state.show_cavity_core {
                if let Some(h) = &self.mold_housing_geom {
                    self.draw_ghost.model = Mat4f::identity();
                    self.draw_ghost.u_clip = vec4(0.0, 0.0, 0.0, 0.0);
                    self.draw_ghost.u_tint = vec4(0.38, 0.56, 0.80, 0.14);
                    self.draw_ghost.draw(cx, h);
                }
            }
            return;
        }

        let sub = match self.mold_state.sub_mode {
            MoldSubMode::Demold => 0.0,
            MoldSubMode::DfmMorph => 1.0,
            MoldSubMode::Moldflow => 2.0,
            MoldSubMode::CoolingWarpage => 3.0,
        };

        // 1. Dark Studio Grid Floor
        if let Some(bed) = &self.pei_bed_geom {
            self.draw_solid.model = Mat4f::translation(vec3(0.0, -0.44, 0.0));
            self.draw_solid.u_color = vec4(0.12, 0.13, 0.15, 1.0);
            self.draw_solid.u_flags = vec4(1.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, bed);
        }

        // Physical animation kinematics for Demold vs DFM Morph
        let (cavity_lift, part_eject_y, pin_lift, slider_pull) = if self.mold_state.sub_mode == MoldSubMode::Demold {
            let open_f = ((t - 0.25) / 0.55).clamp(0.0, 1.0);
            let eject_f = ((t - 0.65) / 0.35).clamp(0.0, 1.0);
            let slide_f = ((t - 0.35) / 0.45).clamp(0.0, 1.0);
            (
                hy + 0.06 + open_f * 0.66,
                eject_f * 0.24,
                eject_f * 0.24,
                slide_f * 0.58,
            )
        } else {
            (hy + 1.05, 0.0, 0.0, t * 0.95)
        };

        // 2. Lower Core Plate + 4 Chrome Guide Pillars + 8 Animated Ejector Pins (Demold & Moldflow)
        if self.mold_state.sub_mode != MoldSubMode::DfmMorph {
            if self.mold_state.show_cavity_core {
                if let Some(core) = &self.mold_core_geom {
                    self.draw_solid.model = Mat4f::identity();
                    self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                    self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                    self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                    self.draw_solid.draw(cx, core);
                }
                if let Some(pil) = &self.mold_pillars_geom {
                    self.draw_solid.model = Mat4f::identity();
                    self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                    self.draw_solid.draw(cx, pil);
                }
            }
            if self.mold_state.show_ejectors {
                if let Some(ej) = &self.mold_ejectors_geom {
                    self.draw_solid.model = Mat4f::translation(vec3(0.0, pin_lift, 0.0));
                    self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                    self.draw_solid.draw(cx, ej);
                }
            }
        }

        // 3. Real Active Part Mesh (Draft Heatmap / DFM Morph / Moldflow)
        let compare=self.mold_state.sub_mode==MoldSubMode::DfmMorph && t<0.20;
        let geometry=if compare{self.original_mold_geom.as_ref().or(self.active_part_geom.as_ref())}
            else{self.active_part_geom.as_ref()};
        if let Some(part_g) = geometry {
            self.draw_solid.model = Mat4f::translation(vec3(0.0, part_eject_y, 0.0));
            let parting_y = part_eject_y + hy * 0.36;
            self.draw_solid.u_color = vec4(
                parting_y,
                if self.mold_state.show_parting_line { 1.0 } else { 0.0 },
                0.0,
                1.0,
            );
            self.draw_solid.u_flags = vec4(
                4.0,
                0.0,
                sub,
                if self.mold_state.show_draft_heatmap { 1.0 } else { 0.0 },
            );
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(
                t,
                if self.mold_state.morph_draft { 1.0 } else { 0.0 },
                if self.mold_state.morph_fillets { 1.0 } else { 0.0 },
                if self.mold_state.morph_pass_through { 1.0 } else { 0.0 },
            );
            self.draw_solid.draw(cx, part_g);
        }

        // Mode 3 interprets the morph progress and draft flag as a clip plane.
        self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
        // 4. Two Animated Violet Side-Action Sliders (in Demold when variant != PassThrough; ghost receding in DfmMorph!)
        let has_solid_sliders = self.mold_state.sub_mode == MoldSubMode::Demold
            && self.mold_state.show_sliders
            && self.mold_state.variant != MoldVariant::PassThrough;
        if has_solid_sliders {
            if let Some(s1) = &self.mold_slider_pos_geom {
                self.draw_solid.model = Mat4f::translation(vec3(slider_pull, 0.0, 0.0));
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, s1);
            }
            if self.mold_state.variant == MoldVariant::WithSliders {
                if let Some(s2) = &self.mold_slider_neg_geom {
                    self.draw_solid.model = Mat4f::translation(vec3(-slider_pull, 0.0, 0.0));
                    self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                    self.draw_solid.draw(cx, s2);
                }
            }
        }

        // 5. Golden Sprue Cone + Translucent Steel-Blue Upper Cavity Block (Demold) OR
        //    Translucent Violet Original Design Ghost + Ghosted Receding Sliders (LD-17A DfmMorph!)
        if self.mold_state.sub_mode == MoldSubMode::Demold && self.mold_state.show_cavity_core {
            if let Some(sprue) = &self.mold_sprue_geom {
                self.draw_solid.model = Mat4f::translation(vec3(0.0, cavity_lift, 0.0));
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, sprue);
            }
            if let Some(cav) = &self.mold_cavity_geom {
                self.draw_ghost.model = Mat4f::translation(vec3(0.0, cavity_lift, 0.0));
                self.draw_ghost.u_clip = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_ghost.u_tint = vec4(0.45, 0.64, 0.86, 0.28);
                self.draw_ghost.draw(cx, cav);
            }
        } else if self.mold_state.sub_mode == MoldSubMode::DfmMorph {
            if self.mold_state.show_orig_ghost && !compare {
                if let Some(part_g)=&self.original_mold_geom {
                    self.draw_ghost.model=Mat4f::identity();
                    self.draw_ghost.u_clip=vec4(0.,0.,0.,0.);
                    self.draw_ghost.u_tint=vec4(0.70,0.48,0.98,0.18);
                    self.draw_ghost.draw(cx,part_g);
                }
            }
        }
    }

    pub(super) fn draw_mold_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        if self.mold_state.sub_mode==MoldSubMode::Moldflow{self.draw_fill_overlay(cx,rect,view,proj);return;}
        let v = &mut self.draw_vec;
        v.begin();
        let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;
        let t = self.mold_state.phase_t.clamp(0.0, 1.0);
        let hx = self.active_part_half[0];
        let hy = self.active_part_height;

        if self.mold_state.sub_mode == MoldSubMode::CoolingWarpage && !self.has_cooling_solution {
            labels.push((ox+20.,oy+84.,"原始几何 · 等待完整求解结果".into(),0xf4ca72,8.));
        }else if self.mold_state.sub_mode == MoldSubMode::CoolingWarpage {
            let m = &self.mold_metrics_cache;
            // Callout 1 (Top-Left): Real 3D Cooling Water Channels (Conformal vs Straight)
            if self.mold_state.show_cooling_channels {
                if let Some((cx0, cy0, _)) =
                    project_to_screen(self.mold_cool_anchor_world, view, proj, rect)
                {
                    let title = format!(
                        "● {} (进 {:.1}°C → 出 {:.2}°C)",
                        self.mold_state.cooling_type.label(),
                        m.coolant_in_c,
                        m.coolant_out_c
                    );
                    let sub = format!(
                        "模壁 {:.0}°C · 直钻 {:.1}s / 随形 {:.1}s ({}%)",
                        m.hotspot_temp_c,
                        m.straight_cycle_s,
                        m.conformal_cycle_s,
                        m.cycle_saved_pct
                    );
                    draw_callout_card_left(
                        v,
                        &mut labels,
                        cx0,
                        cy0,
                        ox + 16.0,
                        oy + 78.0,
                        224.0,
                        42.0,
                        0x38d8f8,
                        title,
                        sub,
                    );
                }
            }

            // Callout 2 (Top-Right): Real 5x Warpage vs Original Ghost
            if let Some((wx0, wy0, _)) =
                project_to_screen(self.mold_warp_anchor_world, view, proj, rect)
            {
                let bw = 220.0;
                let col = if m.warpage_pass { 0x4ad888 } else { 0xf46054 };
                let title = format!(
                    "● 出模翘曲 {:.3} mm ({})",
                    m.warpage_mm,
                    self.mold_state.warpage_scale.label()
                );
                let sub=format!("公差 {:.2} mm · {} · HEX8 场插值",m.tolerance_mm,if m.warpage_pass {"通过"}else{"超差"});
                draw_callout_card(
                    v,
                    &mut labels,
                    wx0,
                    wy0,
                    (ox + rw - bw - 16.0).max(ox + 260.0),
                    oy + 78.0,
                    bw,
                    42.0,
                    col,
                    title,
                    sub,
                );
            }

            // Callout 3 (Bottom-Right): Real BVH Dual-Raycast Undercut & Ejector Pin Whitening Verdict
            if self.mold_state.show_ejector_stress {
                if let Some((px0, py0, _)) =
                    project_to_screen(self.mold_pin_anchor_world, view, proj, rect)
                {
                    let bw = 222.0;
                    let risk=m.whitening_risk_count+m.punching_risk_count>0 || !m.pin_layout_pass || !m.direct_pull_clear;
                    let col=if risk {0xf4a836}else{0x4ad888};
                    let title=if !m.pin_layout_pass{
                        "● 顶针座不足或受力失衡".into()
                    }else if m.whitening_risk_count+m.punching_risk_count>0{
                        format!("● 顶白 {} · 顶穿 {} · {:.1} MPa",m.whitening_risk_count,m.punching_risk_count,m.max_pin_stress_mpa)
                    }else if !m.direct_pull_clear{
                        "● 存在倒扣 · 直出未通过".into()
                    }else{
                        format!("● 顶出估算 {:.1} MPa 通过",m.max_pin_stress_mpa)
                    };
                    let sub = format!(
                        "倒扣 {:.0} mm² · 包紧力 {:.2} kN · 顶针 Ø{:.0}mm",
                        m.undercut_area_mm2, m.demold_force_kn, self.mold_state.ejector_pin_dia_mm
                    );
                    draw_callout_card(
                        v,
                        &mut labels,
                        px0,
                        py0,
                        (ox + rw - bw - 16.0).max(ox + 260.0),
                        (oy + rh - 140.0).max(oy + 170.0),
                        bw,
                        42.0,
                        col,
                        title,
                        sub,
                    );
                }
            }

            // Bottom-Left Compact LD-19 Legend
            let lx = ox + 14.0;
            let ly = oy + rh - 118.0;
            draw_legend_box(v, lx, ly, 208.0, 66.0);
            labels.push((lx + 10.0, ly + 8.0, "冷却、翘曲与顶针色标".to_string(), 0xd8dce8, 8.0));
            for (hex, txt, dx, dy) in [
                (0x30d4f8, "水路进→出温升", 10.0, 27.0),
                (0x3cd890, "中等位移", 112.0, 27.0),
                (0xf4564a, "翘曲峰值", 10.0, 45.0),
                (0xf4b238, "顶针顶白告警", 112.0, 45.0),
            ] {
                v.clear();
                v.rounded_rect(lx + dx, ly + dy + 2.0, 8.0, 8.0, 2.0);
                v.set_color_hex(hex, 0.96);
                v.fill();
                labels.push((lx + dx + 12.0, ly + dy, txt.to_string(), 0xc4cad6, 7.5));
            }
        } else if self.mold_state.sub_mode == MoldSubMode::DfmMorph {
            let x=ox+14.;let y=oy+78.;
            draw_legend_box(v,x,y,252.,67.);
            let mode=if t<0.2 || self.original_mold_geom.is_none() {"原设计"}else{"复测几何"};
            labels.push((x+10.,y+9.,format!("{} · {}",mode,self.mold_review_label),0xd9e5ed,7.8));
            labels.push((x+10.,y+28.,"轮廓对比 · 紫色为原设计".to_string(),0xc5a8f9,7.6));
            labels.push((x+10.,y+46.,"先复测再切换几何 · 待选参数不改变模型".to_string(),0xc5cedc,7.6));
        } else {
            // Phase 6: Draw real extracted 3D Mold Parting-Line polyline in glowing cyan!
            if self.mold_state.show_parting_line && !self.mold_parting_segments.is_empty() {
                let eject_f = ((t - 0.65) / 0.35).clamp(0.0, 1.0);
                let part_eject_y = eject_f * 0.24;
                let [mx, my, mz] = self.active_origin_mm;
                let k = self.active_part_mm_per_unit.max(0.001);
                let stride = (self.mold_parting_segments.len() / 600).max(1);
                v.clear();
                for seg in self.mold_parting_segments.iter().step_by(stride) {
                    let a = [
                        (seg[0][0] - mx) / k,
                        (seg[0][2] - mz) / k + part_eject_y,
                        (my - seg[0][1]) / k,
                    ];
                    let b = [
                        (seg[1][0] - mx) / k,
                        (seg[1][2] - mz) / k + part_eject_y,
                        (my - seg[1][1]) / k,
                    ];
                    if let (Some((x0, y0, z0)), Some((x1, y1, z1))) = (
                        project_to_screen(a, view, proj, rect),
                        project_to_screen(b, view, proj, rect),
                    ) {
                        if z0 < 1.0 && z1 < 1.0 && (x1 - x0).hypot(y1 - y0) < 95.0 {
                            v.move_to(x0, y0);
                            v.line_to(x1, y1);
                        }
                    }
                }
                v.set_color_hex(0x40f0ff, 0.85);
                v.stroke(1.9);
            }

            // LD-17 Demold Callouts (Upper Cavity, Side Sliders, Parting Line + Ejector Pins)
            let open_f = ((t - 0.25) / 0.55).clamp(0.0, 1.0);
            let cav_y = hy + 0.28 + open_f * 0.92;
            if let Some((cx0, cy0, _)) = project_to_screen([-hx * 0.4, cav_y, 0.0], view, proj, rect) {
                let parting_sub = if !self.mold_parting_segments.is_empty() {
                    format!(
                        "实测分型线 {} 段 · 阶差 {:.2} mm",
                        self.mold_parting_segments.len(),
                        self.mold_parting_step_mm
                    )
                } else {
                    "发光分型线无干涉 · 行程可控".to_string()
                };
                draw_callout_card_left(
                    v,
                    &mut labels,
                    cx0,
                    cy0,
                    ox + 16.0,
                    oy + 78.0,
                    196.0,
                    40.0,
                    0x66bdff,
                    "● 上模仁 (型腔) 沿开模轴升起".to_string(),
                    parting_sub,
                );
            }
            if self.mold_state.variant != MoldVariant::PassThrough && self.mold_state.show_sliders {
                let slide_x = hx + 0.36 + ((t - 0.35) / 0.45).clamp(0.0, 1.0) * 0.62;
                if let Some((sx0, sy0, _)) = project_to_screen([slide_x, 0.30, 0.0], view, proj, rect) {
                    let bw = 198.0;
                    draw_callout_card(
                        v,
                        &mut labels,
                        sx0,
                        sy0,
                        (ox + rw - bw - 16.0).max(ox + 260.0),
                        oy + 82.0,
                        bw,
                        40.0,
                        0xb084f8,
                        "● 侧滑块抽芯示意".to_string(),
                        "倒扣特征需侧向抽芯 · 可切 M-B 评估直出".to_string(),
                    );
                }
            }
            // Bottom-Left Draft Heatmap Legend
            let lx = ox + 14.0;
            let ly = oy + rh - 118.0;
            draw_legend_box(v, lx, ly, 194.0, 66.0);
            labels.push((lx + 10.0, ly + 8.0, "拔模斜度与分型色标".to_string(), 0xd8dce8, 8.0));
            for (hex, txt, dx, dy) in [
                (0x38c87a, "≥1.5° 法向估算", 10.0, 27.0),
                (0xf0c23c, "0.1–1.4° 拉伤风险", 98.0, 27.0),
                (0xf05a54, "倒扣 (需滑块)", 10.0, 45.0),
                (0x40e4ff, "发光分型线", 98.0, 45.0),
            ] {
                v.clear();
                v.rounded_rect(lx + dx, ly + dy + 2.0, 8.0, 8.0, 2.0);
                v.set_color_hex(hex, 0.96);
                v.fill();
                labels.push((lx + dx + 12.0, ly + dy, txt.to_string(), 0xc4cad6, 7.5));
            }
        }

        v.end(cx);
        self.flush_labels(cx, labels);
    }
}
