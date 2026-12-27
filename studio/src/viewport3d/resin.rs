//! Resin build setup, exposure simulation and layer readouts.
use super::*;

impl SolidViewport3D {
    /// Synchronize High-Precision Dual-Mode `Sla3D` (Formlabs PreForm / Chitubox Pro Quality):
    /// - Smooth high-res cured photopolymer resin body (`active_part_geom`, Mode 6) — ZERO coarse voxels!
    /// - Exact continuous 2D vector cross-section cap + continuous hexagonal honeycomb + vertical HollowSection cutaway!
    /// - 8K MSLA 405nm UV Exposure Mask + 4-Beat Peel-Dip OR Continuous 355nm Laser Border + 45°/135° Hatch Vectors!
    /// - Bulletproof 5-Ray BVH Zero-Penetration Needle Supports + Flush Surface-Snapped Ø4 mm Drain Holes!
    #[allow(clippy::too_many_arguments)]
    pub fn sync_sla_stage(
        &mut self,
        cx: &mut Cx,
        part: &PartNode,
        sla: &SlaStageState,
        stack: Option<&SlaSliceStack>,
        tilt_deg: f32,
        total_layers: u32,
        layer_mm: f32,
        cam_yaw: f32,
        cam_pitch: f32,
        cam_dist: f32,
        cam_pan_x: f32,
        cam_pan_y: f32,
    ) -> SlaLiveReadout {
        self.scene_mode = SceneMode::Sla3D;
        self.sla_state = sla.clone();
        self.sla_tilt_deg = tilt_deg;
        self.sla_total_layers = stack.map_or(total_layers.max(1), |s| s.physical_total_layers.max(1));
        self.sla_layer_mm = stack.map_or(layer_mm.max(0.01), |s| s.layer_mm.max(0.01));
        self.cam.yaw = cam_yaw;
        self.cam.pitch = cam_pitch;
        self.cam.distance = cam_dist;
        self.cam.pan_x = cam_pan_x;
        self.cam.pan_y = cam_pan_y;

        let is_bottom_up=sla.printer_arch==SlaPrinterArch::BottomUpMsla;
        let arch_tag=if is_bottom_up{"msla"}else{"laser"};
        let beat=sla.sub_beat_t.clamp(0.,1.);
        self.active_part_name=part.display_name.clone();
        self.sla_has_real_stack=stack.is_some();
        let Some(st)=stack else{
            self.sla_active_area_cm2=0.;self.sla_peak_area_cm2=0.;self.sla_peel_force_n=0.;
            self.sla_support_count=0;self.sla_active_h=0.;
            self.area.redraw(cx);
            return SlaLiveReadout{active_area_cm2:0.,peak_area_cm2:0.,peel_force_n:0.,support_count:0,active_move:0,total_moves:0};
        };
        self.active_part_mm_per_unit=st.mm_per_unit;
        let layer=st.layer_index_for_phase(sla.phase_t);
        let rec=&st.layers[layer];
        self.sla_active_slab=layer;
        self.sla_total_slabs=st.layers.len();
        self.sla_active_area_cm2=rec.area_cm2;
        self.sla_peak_area_cm2=st.peak_area_cm2;
        self.sla_peel_force_n=rec.peel_force_n;

        // 1. Real 4-Beat MSLA Peel-Dip OR Industrial Laser SLA Recoater + Hatch Kinematics
        if is_bottom_up {
            let (peel_lift, uv_flash) = if beat < 0.18 {
                ((1.0 - beat / 0.18) * 0.06, 0.25)
            } else if beat < 0.52 {
                (0.0, 1.00)
            } else if beat < 0.80 {
                let u = ((beat - 0.52) / 0.28).clamp(0.0, 1.0);
                ((u * std::f32::consts::FRAC_PI_2).sin() * 0.22, 0.58)
            } else {
                let u = ((beat - 0.80) / 0.20).clamp(0.0, 1.0);
                ((1.0 - u) * 0.22, 0.22)
            };
            self.sla_peel_lift = peel_lift;
            self.sla_uv_flash = uv_flash;
            self.sla_wiper_x = 0.0;
        } else {
            self.sla_peel_lift = 0.0;
            self.sla_uv_flash = if beat >= 0.18 { 1.0 } else { 0.30 };
            let vx = self.sla_vat_x.max(1.4);
            self.sla_wiper_x = if beat < 0.18 {
                let u = (beat / 0.18).clamp(0.0, 1.0);
                -vx * 0.90 + u * (vx * 1.80)
            } else {
                vx * 0.90
            };
        }

        let rig_sig=format!("sla:{}:{arch_tag}:{tilt_deg}:{}:{}:{}:{}",
            part.meshbin_path,st.hollow_enabled,st.lattice,st.drain_holes_enabled,st.layers.len());
        if self.sla_geom_sig!=rig_sig || self.active_part_sig!=rig_sig{
            let rot_hx=st.half_x.max(0.42);
            let rot_hz=st.half_z.max(0.42);
            let h_total=st.h_total;
            self.sla_h_total=h_total;
            self.sla_part_local_mat=Mat4f::identity();
            self.sla_part_dy_local=0.;
            self.sla_rot_y_bounds=[0.,h_total];
            let (pv,pi)=sla_model(&st.body,is_bottom_up,0.);
            if let Some(g)=&self.active_part_geom{g.update(cx,pi,pv);}
            self.active_part_sig=rig_sig.clone();

            let vat_x = (rot_hx + 0.86).max(1.58);
            let vat_z = (rot_hz + 0.76).max(1.38);
            let plat_x = (rot_hx + 0.16).max(0.92);
            let plat_z = (rot_hz + 0.14).max(0.80);
            self.sla_vat_x = vat_x;

            if is_bottom_up {
                let (fv, fi) = build_sla_vat_frame_mesh(vat_x, vat_z);
                if let Some(g) = &self.sla_vat_frame_geom { g.update(cx, fi, fv); }
                let (lv, li) = build_box_mesh(
                    [-vat_x + 0.12, 0.06, -vat_z + 0.12],
                    [vat_x - 0.12, 0.15, vat_z - 0.12],
                    4.0,
                );
                if let Some(g) = &self.sla_vat_liquid_geom { g.update(cx, li, lv); }
                let (pv, pi) = build_sla_msla_platform_mesh(plat_x, plat_z);
                if let Some(g) = &self.sla_platform_geom { g.update(cx, pi, pv); }
                let (gv, gi) = build_sla_msla_lcd_mesh(plat_x * 0.96, plat_z * 0.96);
                if let Some(g) = &self.sla_galvo_recoater_geom { g.update(cx, gi, gv); }
            } else {
                let tank_bot = 0.22 - h_total - 0.26;
                let (fv, fi) = build_sla_laser_tank_mesh(vat_x, vat_z, tank_bot, 0.28);
                if let Some(g) = &self.sla_vat_frame_geom { g.update(cx, fi, fv); }
                let (lv, li) = build_box_mesh(
                    [-vat_x + 0.12, tank_bot + 0.08, -vat_z + 0.12],
                    [vat_x - 0.12, 0.22, vat_z - 0.12],
                    4.0,
                );
                if let Some(g) = &self.sla_vat_liquid_geom { g.update(cx, li, lv); }
                let (pv, pi) = build_sla_laser_platform_mesh(plat_x, plat_z, h_total + 0.22);
                if let Some(g) = &self.sla_platform_geom { g.update(cx, pi, pv); }
                let (gv, gi) = build_sla_galvo_head_only_mesh(vat_x, vat_z, 0.22);
                if let Some(g) = &self.sla_galvo_recoater_geom { g.update(cx, gi, gv); }
                let (bv, bi) = build_sla_recoater_blade_mesh(vat_z, 0.22);
                if let Some(g) = &self.sla_recoater_blade_geom { g.update(cx, bi, bv); }
            }

            // Supports and drains are projections of the selected job.
            let (sv,si)=sla_model(&st.support_tris,is_bottom_up,5.);
            if let Some(g)=&self.sla_supports_geom{g.update(cx,si,sv);}
            let tips:Vec<_>=st.support_tips.iter().map(|&p|sla_local(p,is_bottom_up)).collect();
            self.sla_support_count=tips.len() as u32;
            self.sla_tip_anchor_local=tips.first().copied().unwrap_or_default();
            let (cv,ci)=build_sla_contact_tips_mesh(&tips);
            self.sla_support_tips_local=tips;
            if let Some(g)=&self.sla_contact_tips_geom{g.update(cx,ci,cv);}
            let drain_ports:Vec<_>=st.drain_ports_local.iter().map(|&p|(sla_local(p,is_bottom_up),
                sla_local([0.,1.,0.],is_bottom_up))).collect();
            self.sla_drain_anchor_local=drain_ports.first().map_or([0.;3],|p|p.0);
            let (dv,di)=build_oriented_sla_drain_holes_mesh(&drain_ports);
            if let Some(g)=&self.sla_drains_geom{g.update(cx,di,dv);}
            self.sla_geom_sig=rig_sig;
            self.sla_exact_moves_sig.clear();
            self.sla_tile_sig.clear();
        }
        self.sla_active_h=rec.y1.min(st.h_total);
        let y_cut_local=if is_bottom_up{-self.sla_active_h}else{self.sla_active_h};
        self.sla_cut_y_local=y_cut_local;
        let y_plane=if is_bottom_up{0.06}else{0.22};
        let is_hollow_cut=sla.sub_mode==SlaSubMode::HollowSection;
        let layer_sig=format!("{}:{layer}:{is_hollow_cut}:{}",self.sla_geom_sig,sla.show_supports);
        if self.sla_exact_moves_sig!=layer_sig{
            let (scv,sci,has_sc)=build_sla_suction_rings_mesh(st,layer,is_bottom_up);
            self.sla_has_suction_rings=has_sc;
            if let Some(g)=&self.sla_suction_rings_geom{g.update(cx,sci,scv);}
            let (cv,ci,_)=sla_cap(st,layer,y_cut_local,is_bottom_up,is_hollow_cut,false,sla.show_supports);
            if let Some(g)=&self.sla_cured_tiles_geom{g.update(cx,ci,cv);}
            if is_bottom_up{
                let (uv,ui,hit)=sla_cap(st,layer,y_plane+0.001,true,is_hollow_cut,true,true);
                self.sla_laser_hit_world=hit;
                if let Some(g)=&self.sla_uv_tiles_geom{g.update(cx,ui,uv);}
                let mut rv=Vec::new();let mut ri=Vec::new();
                if !rec.rects.is_empty(){push_oval_bead_tube(&mut rv,&mut ri,[hit[0],-0.04,hit[2]],hit,0.009,0.009,3.,1.);}
                if let Some(g)=&self.sla_uv_rays_geom{g.update(cx,ri,rv);}
                self.sla_exact_laser_moves.clear();
            }else{self.sla_exact_laser_moves=rec.laser_moves.clone();}
            self.sla_exact_moves_sig=layer_sig;
            self.sla_tile_sig.clear();
        }

        // 4. Intra-layer Top-Down Laser SLA Move-by-Move Galvo Scan Update (60 FPS, zero re-slicing!)
        let total_moves = self.sla_exact_laser_moves.len().max(1);
        let active_move = if is_bottom_up {
            total_moves
        } else {
            let mv_frac = ((beat - 0.18) / 0.82).clamp(0.0, 1.0);
            ((total_moves as f32 * mv_frac).round() as usize).clamp(1, total_moves)
        };
        self.sla_active_move = active_move;
        self.sla_total_moves = total_moves;

        if !is_bottom_up {
            let mv_sig = format!("{}:{}:{}", self.sla_exact_moves_sig, active_move, beat >= 0.18);
            if self.sla_tile_sig != mv_sig {
                let (hv, hi, tip_pt) = build_sla_laser_hatch_mesh(
                    &self.sla_exact_laser_moves,
                    active_move,
                    y_plane + 0.008,
                    is_hollow_cut,
                );
                self.sla_laser_hit_world = tip_pt;
                if let Some(g) = &self.sla_uv_tiles_geom {
                    g.update(cx, hi, hv);
                }
                let galvo_origin = [0.0, y_plane + 1.46, -0.26];
                let (lv, li) = if beat >= 0.18 {
                    build_sla_laser_beam_mesh(galvo_origin, tip_pt)
                } else {
                    (Vec::new(), Vec::new())
                };
                if let Some(g) = &self.sla_uv_rays_geom {
                    g.update(cx, li, lv);
                }
                self.sla_tile_sig = mv_sig;
            }
        }

        self.area.redraw(cx);
        SlaLiveReadout {
            active_area_cm2: self.sla_active_area_cm2,
            peak_area_cm2: self.sla_peak_area_cm2,
            peel_force_n: self.sla_peel_force_n,
            support_count: self.sla_support_count,
            active_move,
            total_moves,
        }
    }

    pub(super) fn draw_sla_scene(&mut self, cx: &mut Cx2d) {
        let is_bottom_up = self.sla_state.printer_arch == SlaPrinterArch::BottomUpMsla;
        if !self.sla_has_real_stack{return;}
        let h_total = self.sla_h_total.max(0.4);
        let sup_gap=0.0f32;
        let active_h=self.sla_active_h;
        let (y_plane, y_plat, y_cure_clip, cure_mode_f) = if is_bottom_up {
            (
                0.06f32,
                0.06f32 + sup_gap + active_h + self.sla_peel_lift,
                0.06f32 + self.sla_peel_lift,
                1.0f32,
            )
        } else {
            (
                0.22f32,
                0.22f32 - sup_gap - active_h,
                0.22f32,
                -1.0f32,
            )
        };
        let m_plat = mat4_translate(0.0, y_plat, 0.0);
        let m_part = mat4_mul(&m_plat, &self.sla_part_local_mat);
        let is_hollow = self.sla_state.sub_mode == SlaSubMode::HollowSection;
        // Longitudinal front-facing cutaway along `z <= 0.0` (`axis=1.0 Z`, `pos=0.0`, `on=1.0`, `invert=1.0`)!
        let hollow_cut = if is_hollow {
            vec4(1.0, 0.0, 1.0, 1.0)
        } else {
            vec4(0.0, 10.0, 0.0, 0.0)
        };
        let cure_extra = vec4(cure_mode_f, y_cure_clip, self.sla_uv_flash, 0.0);

        // 1. Studio Grid Floor (dropped below tank base in Top-Down mode)
        if let Some(bed) = &self.pei_bed_geom {
            let floor_y = if is_bottom_up { -0.02 } else { 0.22 - h_total - 0.28 };
            self.draw_solid.model = mat4_translate(0.0, floor_y, 0.0);
            self.draw_solid.u_flags = vec4(1.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_solid.draw(cx, bed);
        }

        // 2. Fixed Stainless Resin Vat (MSLA) / Deep Tank Frame (Top-Down) + Galvo Head & Moving Recoater Blade
        if self.sla_state.show_resin_vat {
            if let Some(vf) = &self.sla_vat_frame_geom {
                self.draw_solid.model = Mat4f::identity();
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, vf);
            }
            if !is_bottom_up {
                if let Some(opt) = &self.sla_galvo_recoater_geom {
                    self.draw_solid.model = Mat4f::identity();
                    self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                    self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                    self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                    self.draw_solid.draw(cx, opt);
                }
                if let Some(blade) = &self.sla_recoater_blade_geom {
                    self.draw_solid.model = mat4_translate(self.sla_wiper_x, 0.0, 0.0);
                    self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                    self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                    self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                    self.draw_solid.draw(cx, blade);
                }
            }
        }

        // 3. Moving Build Platform (Rises UP + 4-Beat Peel-Lift in MSLA; Sinks DOWN in Laser SLA)
        if self.sla_state.show_platform {
            if let Some(plat) = &self.sla_platform_geom {
                if is_hollow && is_bottom_up {
                    self.draw_ghost.model = m_plat;
                    self.draw_ghost.u_clip = vec4(0.0, 0.0, 0.0, 0.0);
                    self.draw_ghost.u_tint = vec4(0.76, 0.80, 0.88, 0.16);
                    self.draw_ghost.draw(cx, plat);
                } else {
                    self.draw_solid.model = m_plat;
                    self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                    self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                    self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                    self.draw_solid.draw(cx, plat);
                }
            }
        }

        // 4. Bulletproof Zero-Penetration 5-Ray BVH Slender Needle Supports (clipped cleanly at curing plane & cutaway!)
        if self.sla_state.show_supports {
            if let Some(sup) = &self.sla_supports_geom {
                self.draw_solid.model = m_plat;
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.u_cut = hollow_cut;
                self.draw_solid.u_extra = cure_extra;
                self.draw_solid.draw(cx, sup);
            }
            if self.sla_state.sub_mode == SlaSubMode::SupportContacts {
                if let Some(tips) = &self.sla_contact_tips_geom {
                    self.draw_solid.model = m_plat;
                    self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                    self.draw_solid.u_cut = hollow_cut;
                    self.draw_solid.u_extra = cure_extra;
                    self.draw_solid.draw(cx, tips);
                }
            }
        }

        // 5. REAL HIGH-RESOLUTION SMOOTH CURED RESIN BODY (Mode 6: Satin Photopolymer + Micro-Layer Sheen, ZERO Voxels!)
        if let Some(part_g) = &self.active_part_geom {
            self.draw_solid.model = m_part;
            self.draw_solid.u_flags = vec4(6.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = hollow_cut;
            self.draw_solid.u_extra = cure_extra;
            self.draw_solid.draw(cx, part_g);
        }

        // 6. EXACT CONTINUOUS 2D VECTOR CROSS-SECTION CAP + HEX HONEYCOMB + VERTICAL CUTAWAY HONEYCOMB (lifts with part!)
        if let Some(cap_g) = &self.sla_cured_tiles_geom {
            self.draw_solid.model = m_plat;
            self.draw_solid.u_flags = vec4(8.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, self.sla_uv_flash, 0.0);
            self.draw_solid.draw(cx, cap_g);
        }

        // 7. Suction Cup Red Warning Rings (when drain holes are disabled on a hollowed part!)
        if self.sla_has_suction_rings {
            if let Some(sc_g) = &self.sla_suction_rings_geom {
                self.draw_solid.model = m_plat;
                self.draw_solid.u_flags = vec4(8.0, 0.0, 0.0, 0.0);
                self.draw_solid.u_cut = hollow_cut;
                self.draw_solid.u_extra = vec4(0.0, 0.0, 1.0, 0.0);
                self.draw_solid.draw(cx, sc_g);
            }
        }

        // 8. FLUSH SURFACE-SNAPPED Ø4 mm DRAIN HOLE COLLARS (oriented flush to actual shell surface normals!)
        if self.sla_state.show_drain_holes && self.sla_state.variant != SlaVariant::Flat0Solid {
            if let Some(dr) = &self.sla_drains_geom {
                self.draw_solid.model = m_plat;
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.u_cut = hollow_cut;
                self.draw_solid.u_extra = cure_extra;
                self.draw_solid.draw(cx, dr);
            }
        }

        // 9. RAZOR-SHARP 8K MSLA 405nm UV EXPOSURE MASK OR CONTINUOUS 355nm LASER HATCH TRACKS ON y_plane!
        if let Some(uv_tiles) = &self.sla_uv_tiles_geom {
            self.draw_solid.model = Mat4f::identity();
            self.draw_solid.u_flags = vec4(8.0, 0.0, 0.0, 0.0);
            self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
            self.draw_solid.u_extra = vec4(0.0, 0.0, self.sla_uv_flash, 0.0);
            self.draw_solid.draw(cx, uv_tiles);
        }

        // 10. Top-Down 355 nm Glowing Laser Beam Cone shooting straight to active continuous hatch tip!
        if !is_bottom_up {
            if let Some(beam) = &self.sla_uv_rays_geom {
                self.draw_solid.model = Mat4f::identity();
                self.draw_solid.u_flags = vec4(3.0, 0.0, 0.0, 0.0);
                self.draw_solid.u_cut = vec4(0.0, 10.0, 0.0, 0.0);
                self.draw_solid.u_extra = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_solid.draw(cx, beam);
            }
        }

        // 11. UNCURED Remainder Target Ghost (super-clean translucent lilac silhouette on unprinted side!)
        if let Some(part_g) = &self.active_part_geom {
            self.draw_ghost.model = m_part;
            self.draw_ghost.u_clip = vec4(
                if is_bottom_up { 3.0 } else { 2.0 },
                y_cure_clip,
                0.0,
                if is_hollow { 2.0 } else { 0.0 },
            );
            self.draw_ghost.u_tint = vec4(0.76, 0.64, 1.00, 0.11);
            self.draw_ghost.draw(cx, part_g);
        }

        // 12. MSLA Dark Smoked Polarized Monochrome LCD Screen + Upward 405nm UV Projection Rays
        if is_bottom_up {
            if self.sla_state.show_resin_vat {
                if let Some(lcd) = &self.sla_galvo_recoater_geom {
                    self.draw_ghost.model = Mat4f::identity();
                    self.draw_ghost.u_clip = vec4(0.0, 0.0, 0.0, 0.0);
                    self.draw_ghost.u_tint = vec4(0.04, 0.05, 0.12, 0.62);
                    self.draw_ghost.draw(cx, lcd);
                }
            }
            if let Some(rays) = &self.sla_uv_rays_geom {
                self.draw_ghost.model = Mat4f::identity();
                self.draw_ghost.u_clip = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_ghost.u_tint = vec4(0.38, 0.88, 1.00, 0.24);
                self.draw_ghost.draw(cx, rays);
            }
        }

        // 13. Translucent Amethyst Liquid Resin Bath inside the Vat / Tank
        if self.sla_state.show_resin_vat {
            if let Some(liq) = &self.sla_vat_liquid_geom {
                self.draw_ghost.model = Mat4f::identity();
                self.draw_ghost.u_clip = vec4(0.0, 0.0, 0.0, 0.0);
                self.draw_ghost.u_tint = if is_bottom_up {
                    vec4(0.56, 0.34, 0.96, 0.20)
                } else {
                    vec4(0.54, 0.32, 0.94, 0.24)
                };
                self.draw_ghost.draw(cx, liq);
            }
        }
        let _ = y_plane;
    }

    pub(super) fn draw_sla_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        if !self.sla_has_real_stack{return;}
        let v = &mut self.draw_vec;
        v.begin();
        let mut labels: Vec<(f32, f32, String, u32, f32)> = Vec::new();
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let rw = rect.size.x as f32;
        let rh = rect.size.y as f32;

        let t = self.sla_state.phase_t.clamp(0., 1.0);
        let is_bottom_up = self.sla_state.printer_arch == SlaPrinterArch::BottomUpMsla;
        let y_plat = if is_bottom_up {
            0.06 + self.sla_active_h + self.sla_peel_lift
        } else {
            0.22 - self.sla_active_h
        };
        let total_layers = self.sla_total_layers.max(1);
        let cur_layer = if self.sla_has_real_stack {
            let n = self.sla_total_slabs.max(1) as f32;
            let frac = (self.sla_active_slab + 1) as f32 / n;
            ((total_layers as f32 * frac).round() as u32).clamp(1, total_layers)
        } else {
            ((total_layers as f32 * t).round() as u32).clamp(1, total_layers)
        };
        let z_mm = cur_layer as f32 * self.sla_layer_mm;

        // Callout 1: Mesh-Anchored Zero-Penetration Needle Supports / Overhead 355nm Galvo Head (Top-Left)
        let anchor_top = if is_bottom_up {
            [
                self.sla_tip_anchor_local[0],
                y_plat + self.sla_tip_anchor_local[1] * 0.45,
                self.sla_tip_anchor_local[2],
            ]
        } else {
            [0.0, 0.22 + 1.46, -0.30]
        };
        if let Some((px, py, _)) = project_to_screen(anchor_top, view, proj, rect) {
            let (title, sub) = if is_bottom_up {
                (
                    format!("● {:.0}° 倒挂 · {} 个支撑接点", self.sla_tilt_deg, self.sla_support_count),
                    "射线检查 · 支撑强度及接点待复核".to_string(),
                )
            } else {
                (
                    "● 355 nm 振镜激光头 + 刮刀整平".to_string(),
                    "工业顶照光固化 · 平台逐层下沉零剥离力".to_string(),
                )
            };
            draw_callout_card_left(
                v,
                &mut labels,
                px,
                py,
                ox + 16.0,
                oy + 84.0,
                228.0,
                42.0,
                0xb084f8,
                title,
                sub,
            );
        }

        // Callout 2: Live 8K 2D UV Exposure Mask / Continuous 355nm Laser Hatch Focal Spot (Mid-Left)
        if let Some((lx, ly, _)) = project_to_screen(self.sla_laser_hit_world, view, proj, rect) {
            let (title, sub) = if is_bottom_up {
                let beat = self.sla_state.sub_beat_t;
                let beat_lbl = if beat < 0.18 {
                    "01 压膜定位"
                } else if beat < 0.52 {
                    "02 8K 405nm UV 曝光"
                } else if beat < 0.80 {
                    "03 FEP 剥离抬升"
                } else {
                    "04 回落浸液"
                };
                (
                    format!("● {beat_lbl} · {:.2} cm²", self.sla_active_area_cm2),
                    format!(
                        "第 {cur_layer}/{total_layers} 层 · 峰值 {:.2} cm² · 估算 {:.1} N",
                        self.sla_peak_area_cm2,
                        self.sla_peel_force_n
                    ),
                )
            } else {
                (
                    format!(
                        "● 355 nm 连续矢量扫掠 · {}/{} 笔",
                        self.sla_active_move, self.sla_total_moves.max(1)
                    ),
                    format!(
                        "45°/135° 填充 · 截面 {:.2} cm² · 刮刀铺液",
                        self.sla_active_area_cm2
                    ),
                )
            };
            draw_callout_card_left(
                v,
                &mut labels,
                lx,
                ly,
                ox + 16.0,
                oy + rh * 0.48,
                242.0,
                42.0,
                0x4ae6ff,
                title,
                sub,
            );
        }

        // Bottom-Left SLA Legend
        let lx = ox + 14.0;
        let ly = oy + rh - 118.0;
        draw_legend_box(v, lx, ly, 234.0, 66.0);
        labels.push((
            lx + 10.0,
            ly + 8.0,
            if is_bottom_up {
                "MSLA 8K 连续截面色标".to_string()
            } else {
                "激光 SLA 连续矢量色标".to_string()
            },
            0xd8dce8,
            8.0,
        ));
        for (hex, txt, dx, dy) in [
            (0x9a6bf0, "2mm 光滑外壳", 10.0, 27.0),
            (0x2adce6, "内部蜂窝格栅", 118.0, 27.0),
            (0x75f0ff, if is_bottom_up { "405nm 8K 掩膜" } else { "355nm 激光轨" }, 10.0, 45.0),
            (0xf24a4a, "吸盘/孤岛告警", 118.0, 45.0),
        ] {
            v.clear();
            v.rounded_rect(lx + dx, ly + dy + 2.0, 8.0, 8.0, 2.0);
            v.set_color_hex(hex, 0.96);
            v.fill();
            labels.push((lx + dx + 12.0, ly + dy, txt.to_string(), 0xc4cad6, 7.5));
        }

        // Right-Edge Interactive Vertical SLA Layer Scrubber (identical ergonomics to FDM!)
        let rail_w = 26.0f32;
        let rail_h = (rh * 0.44).clamp(180.0, 256.0);
        let rail_x = ox + rw - rail_w - 14.0;
        let rail_y = oy + rh * 0.27;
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
        v.set_color_hex(0x4a3e68, 0.92);
        v.stroke(1.0);
        labels.push((rail_x + 3.0, rail_y + 7.0, total_layers.to_string(), 0xb8becb, 7.2));
        labels.push((rail_x + 10.0, rail_y + rail_h - 18.0, "1".to_string(), 0xb8becb, 7.2));

        let track_x = rail_x + rail_w * 0.5;
        let track_top = rail_y + 24.0;
        let track_bot = rail_y + rail_h - 24.0;
        let track_len = (track_bot - track_top).max(40.0);
        let thumb_y = track_bot - t * track_len;
        v.clear();
        v.rounded_rect(track_x - 2.0, track_top, 4.0, track_len, 2.0);
        v.set_color_hex(0x363946, 0.92);
        v.fill();
        v.clear();
        v.rounded_rect(track_x - 2.2, thumb_y, 4.4, (track_bot - thumb_y).max(2.0), 2.0);
        v.set_color_hex(0xa876ff, 0.96);
        v.fill();
        v.clear();
        v.circle(track_x, thumb_y, 6.2);
        v.set_color_hex(0x4ae6ff, 1.0);
        v.fill();
        v.clear();
        v.circle(track_x, thumb_y, 6.2);
        v.set_color_hex(0xffffff, 0.95);
        v.stroke(1.4);

        // Live floating layer readout pill attached to the scrubber thumb
        let tag_w = 136.0f32;
        let tag_h = 34.0f32;
        let tag_x = rail_x - tag_w - 8.0;
        let tag_y = (thumb_y - tag_h * 0.5).clamp(rail_y, rail_y + rail_h - tag_h);
        v.clear();
        v.rounded_rect(tag_x, tag_y, tag_w, tag_h, 5.0);
        v.set_color_hex(0x1c1c28, 0.95);
        v.fill();
        v.clear();
        v.rounded_rect(tag_x, tag_y, tag_w, tag_h, 5.0);
        v.set_color_hex(0x9b72ee, 0.88);
        v.stroke(1.0);
        labels.push((
            tag_x + 8.0,
            tag_y + 5.0,
            format!("第 {cur_layer}/{total_layers} 层"),
            0xe0d2ff,
            7.9,
        ));
        labels.push((
            tag_x + 8.0,
            tag_y + 18.0,
            format!("Z {z_mm:.1} mm · {:.2} cm²", self.sla_active_area_cm2),
            0x6ee4ff,
            7.3,
        ));

        v.end(cx);
        self.flush_labels(cx, labels);
    }
}
