//! Pass the selected engineering state to the viewport.
use super::*;

impl App {
    pub(super) fn sync_viewport_3d(&mut self, cx: &mut Cx) {
        let vp_ref = self.ui.widget(cx, ids!(viewport_3d));
        let Some(mut vp) = vp_ref.borrow_mut::<SolidViewport3D>() else {
            return;
        };

        vp.subsystem_selection = self.state.subsystem_selecting().then(|| self.state.sub_editor.selected.clone());
        vp.cap_preview = if self.state.top_stage == TopStage::Import {
            self.cap_preview()
        } else {
            None
        };
        if self.state.top_stage==TopStage::Ship {
            if let Some((beads,layer))=self.state.virtual_layer() {
                let job=&self.state.printer_job;
                let caption=match job.status.as_str(){
                    "paused"=>"已暂停",
                    "finished"=>"已完成",
                    _=>"正在演练",
                };
                let material=self.state.virtual_detail().lines().nth(1).unwrap_or("");
                let report=format!("{caption} · {:.1}%\n{material}",job.progress_pct);
                let layers=crate::model::FdmLayerVisibility{show_ghost:false,show_travel:false,..Default::default()};
                vp.sync_fab_beads(cx,beads,"",0,&job.job_id,Some(&report),&job.file_label,
                    "",false,layers,layer,beads.moves_in_layer(layer),BeadColorMode::Role,
                    self.state.cam_yaw,self.state.cam_pitch,self.state.cam_distance,
                    self.state.cam_pan_x,self.state.cam_pan_y);
                return;
            }
        }
        let mut need_anim_frame = false;
        match self.state.top_stage {
            TopStage::Adapt if self.state.inspecting().is_some() || self.state.print_model_only() => {
                // Reuse the section renderer, but fit just this mesh and avoid uploading
                // the rest of a large assembly when diagnosing a single failed preview.
                if let Some(part) = self.state.active_part() {
                    let view = self.state.inspecting();
                    let graph = crate::model::AssemblyGraph {
                        source_path: part.meshbin_path.clone(),
                        // Keep a peeled member at its own origin for sectioning.
                        view_mode: PeelViewMode::Full,
                        color_mode: ColorCodeMode::Material,
                        bbox_min_mm: part.metrics.bbox_min_mm,
                        bbox_max_mm: part.metrics.bbox_max_mm,
                        parts: vec![part.clone()],
                        ..Default::default()
                    };
                    vp.sync_comparison(Default::default());
                    vp.sync_assembly(cx, &graph, &Default::default(), &part.part_id, false,
                        self.state.cam_yaw, self.state.cam_pitch, self.state.cam_distance,
                        self.state.cam_pan_x, self.state.cam_pan_y, view.map(|v| v.plane).unwrap_or_default(), true);
                    vp.set_assembly_projection(Some(self.state.orthographic));
                    vp.sync_zoom(None, false, &self.state.datum_lock);
                    vp.inspect_source(&part.part_id, view.is_some_and(|v| v.section));
                    need_anim_frame = true;
                }
            }
            TopStage::Import | TopStage::Allocate | TopStage::Ship => {
                if let Some(g) = &self.state.graph {
                    let alloc_mode = self.state.top_stage == TopStage::Allocate;
                    let preview=self.state.plan_preview();
                    let g=preview.as_ref().map_or(g,|(_,candidate,_)|candidate);
                    let stress=self.state.review_stress();
                    let unknown=crate::model::FeaAssemblySummary::default();
                    let fea=if preview.is_some(){stress.as_ref().unwrap_or(&unknown)}else{&self.state.fea_cache};
                    vp.sync_comparison(self.state.trade_trace());
                    let empty_hits = std::collections::BTreeSet::new();
                    let active_hits = if self.state.top_stage == TopStage::Import && !self.state.subsystem_selecting() {
                        &self.state.last_interference_parts
                    } else {
                        &empty_hits
                    };
                    vp.set_interference_parts(active_hits);
                    let (kmats, kbadge) = if self.state.top_stage == TopStage::Import {
                        self.state.compute_live_part_transforms()
                    } else {
                        (std::collections::HashMap::new(), None)
                    };
                    vp.set_kinematic_transforms(kmats, kbadge);
                    let (ruler_3d, pfea_badge, hw_badge) = if self.state.top_stage == TopStage::Import {
                        (
                            self.state.compute_ruler_3d_overlay(),
                            self.state.phase8.pose_fea_badge.clone(),
                            self.state.phase9.hardware_stream_badge.clone(),
                        )
                    } else {
                        (Default::default(), None, None)
                    };
                    vp.set_phase8_overlays(ruler_3d, pfea_badge, hw_badge);
                    vp.sync_assembly(
                        cx,
                        g,
                        fea,
                        &self.state.selected_part_id,
                        alloc_mode,
                        self.state.cam_yaw,
                        self.state.cam_pitch,
                        self.state.cam_distance,
                        self.state.cam_pan_x,
                        self.state.cam_pan_y,
                        self.state.current_section().unwrap_or_default(),
                        self.state.snap_peel_once,
                    );
                    vp.set_assembly_projection(matches!(self.state.top_stage, TopStage::Import | TopStage::Allocate)
                        .then_some(self.state.orthographic));
                    vp.sync_zoom((self.state.top_stage!=TopStage::Ship).then(||self.state.viewport_context()),
                        self.state.top_stage==TopStage::Import && self.state.brief.view.panel==crate::state::brief::Panel::Zones,
                        &self.state.datum_lock);
                    if let Some(d)=self.state.inspecting(){vp.inspect_part(&d.part,d.section);}
                    need_anim_frame = true;
                    self.state.snap_peel_once = false;
                    if let Some(focus_pid) = self.state.pending_camera_focus_part.take() {
                        vp.focus_on_part(cx, &focus_pid);
                        need_anim_frame = true;
                    }
                    if self.state.top_stage == TopStage::Ship && self.state.printer_job.active {
                        need_anim_frame = true;
                    }
                }
            }
            TopStage::Adapt => {
                // v3.0 Engineering Analysis Sub-Tabs (`WallSizing` / `DatumLock` / `PhysicalFit`)
                match self.state.adapt_sub_tab {
                    AdaptSubTab::WallSizing => {
                        if let Some(part) = self.state.active_part().cloned() {
                            vp.sync_wall_sizing_stage(
                                cx,
                                &part.meshbin_path,
                                &part.display_name,
                                &self.state.wall_sizing,
                                self.state.wall_picking(),
                                self.state.load_case(&part.part_id),
                                self.state.cam_yaw,
                                self.state.cam_pitch,
                                self.state.cam_distance,
                                self.state.cam_pan_x,
                                self.state.cam_pan_y,
                            );
                        }
                        drop(vp);
                        return;
                    }
                    AdaptSubTab::DatumLock => {
                        if let Some(g) = &self.state.graph {
                            vp.sync_datum_lock_stage(
                                cx,
                                g,
                                &self.state.fea_cache,
                                &self.state.selected_part_id,
                                &self.state.datum_lock,
                                self.state.cam_yaw,
                                self.state.cam_pitch,
                                self.state.cam_distance,
                                self.state.cam_pan_x,
                                self.state.cam_pan_y,
                            );
                        }
                        drop(vp);
                        return;
                    }
                    AdaptSubTab::PhysicalFit => {
                        if let Some(g) = &self.state.graph {
                            vp.sync_physical_fit_stage(
                                cx,
                                g,
                                &self.state.fea_cache,
                                &self.state.selected_part_id,
                                &self.state.physical_fit,
                                self.state.cam_yaw,
                                self.state.cam_pitch,
                                self.state.cam_distance,
                                self.state.cam_pan_x,
                                self.state.cam_pan_y,
                            );
                        }
                        if self.state.is_any_sim_playing() {
                            need_anim_frame = true;
                        }
                        drop(vp);
                        if need_anim_frame {
                            self.next_frame = cx.new_next_frame();
                        }
                        return;
                    }
                    AdaptSubTab::ProcessSim => {}
                }
                if self.state.adapt_scope == AdaptScopeMode::IndivisibleUnit {
                    if let Some(u) = self.state.active_unit_for_selected_part().cloned() {
                        let members = self.state.active_unit_parts();
                        let total_vol: f64 = members.iter().map(|p| p.metrics.volume_cm3).sum();
                        let lead = match u.process {
                            crate::model::ProcessKind::Mold => "周期 28s/模 · 交期 18 天",
                            crate::model::ProcessKind::Cnc => "5 轴联加工 · 交期 5 天",
                            crate::model::ProcessKind::Sla => "光固化联排 · 交期 3 天",
                            _ => "同盘 3D 打印 · 交期 2 天",
                        };
                        let incomplete = members.iter().any(|p| !p.metrics.printable_solid());
                        let sum_line = if incomplete {format!("{} 件同组 · 体积待复核", members.len())} else {format!(
                            "{} 件同组 · 总体积 {:.0} cm³ · {lead}",
                            members.len(),
                            total_vol
                        )};
                        let cost_line = if incomplete {"待修复后核价".into()} else {format!(
                            "整组单台 ¥{} · 模费 {} · 交付不可拆分",
                            format_cny(u.unit_cost_cny),
                            format_wan(u.tooling_cost_cny)
                        )};
                        vp.sync_adapt_unit_group(
                            cx,
                            &u.unit_id,
                            &u.display_name,
                            u.process.display_label(),
                            &sum_line,
                            &cost_line,
                            &self.state.selected_part_id,
                            &members,
                            self.state.cam_yaw,
                            self.state.cam_pitch,
                            self.state.cam_distance,
                            self.state.cam_pan_x,
                            self.state.cam_pan_y,
                        );
                        drop(vp);
                        return;
                    }
                }
                let Some(part) = self.state.active_part().cloned() else {
                    return;
                };
                match self.state.adapt_process {
                    AdaptProcess::Fdm => {
                        vp.set_preview_overlay(None);
                        if let Some(beads) = self.state.active_beads.as_ref().filter(|_| self.state.current_fdm_slice()) {
                            let infill_lbl = self
                                .state
                                .active_slice_summary
                                .as_ref()
                                .map(|s| format!("{:.0}% {}", s.infill_pct, s.infill_pattern))
                                .unwrap_or_else(|| "20% gyroid".to_string());
                            let has_sup = self.state.slice_params.support_enabled;
                            vp.sync_fab_beads(
                                cx,
                                beads,
                                &part.meshbin_path,
                                self.state.active_fdm_key.as_ref().map_or(0, |k| k.orientation_deg),
                                self.state.active_slice_summary.as_ref().map_or("",|r|r.beads_sha256.as_str()),
                                None,
                                &part.display_name,
                                &infill_lbl,
                                has_sup,
                                self.state.fdm_layers,
                                self.state.active_layer,
                                self.state.active_move,
                                self.state.bead_color_mode,
                                self.state.cam_yaw,
                                self.state.cam_pitch,
                                self.state.cam_distance,
                                self.state.cam_pan_x,
                                self.state.cam_pan_y,
                            );
                        } else {
                            vp.sync_part_preview(
                                cx,
                                &part.meshbin_path,
                                &part.display_name,
                                part.rgba_process,
                                self.state.slicing_in_progress(),
                                self.state.cam_yaw,
                                self.state.cam_pitch,
                                self.state.cam_distance,
                                self.state.cam_pan_x,
                                self.state.cam_pan_y,
                            );
                        }
                    }
                    AdaptProcess::Mold => {
                        if self.state.phase4.last_mold_parting_part_id == part.part_id {
                            vp.set_mold_parting_segments(
                                &self.state.phase4.last_mold_parting_segments,
                                self.state.phase4.last_mold_parting_step_mm,
                            );
                        } else {
                            vp.set_mold_parting_segments(&[], 0.0);
                        }
                        vp.sync_mold_stage(
                            cx,
                            &part,
                            &self.state.mold,
                            self.state.fill_preview(),self.state.fill_field(),
                            self.state.cooling_report(),
                            self.state.original_mesh_path(),
                            &self.state.adaptation_status(),
                            self.state.cam_yaw,
                            self.state.cam_pitch,
                            self.state.cam_distance,
                            self.state.cam_pan_x,
                            self.state.cam_pan_y,
                        );
                    }
                    AdaptProcess::Cnc => {
                        let met = self
                            .state
                            .cnc
                            .compute_metrics(&part, self.state.batch_qty);
                        vp.sync_cnc_stage(
                            cx,
                            &part,
                            &self.state.cnc,
                            met.a_tilt_deg,
                            met.c_rot_deg,
                            self.state.cam_yaw,
                            self.state.cam_pitch,
                            self.state.cam_distance,
                            self.state.cam_pan_x,
                            self.state.cam_pan_y,
                        );
                    }
                    AdaptProcess::Sla => {
                        let met = self
                            .state
                            .sla
                            .compute_metrics(self.state.active_sla_stack.as_ref());
                        let rd = vp.sync_sla_stage(
                            cx,
                            &part,
                            &self.state.sla,
                            self.state.active_sla_stack.as_ref(),
                            met.tilt_deg,
                            met.total_layers,
                            met.layer_mm,
                            self.state.cam_yaw,
                            self.state.cam_pitch,
                            self.state.cam_distance,
                            self.state.cam_pan_x,
                            self.state.cam_pan_y,
                        );
                        self.state.sla.active_area_cm2 = rd.active_area_cm2;
                        self.state.sla.peak_area_cm2 = rd.peak_area_cm2;
                        self.state.sla.peel_force_n = rd.peel_force_n;
                        self.state.sla.live_support_count = rd.support_count;
                        self.state.sla.active_laser_move = rd.active_move;
                        self.state.sla.total_laser_moves = rd.total_moves;
                    }
                    AdaptProcess::Sls => {
                        vp.sync_sls_stage(
                            cx,
                            &part.display_name,
                            &self.state.sls,
                            self.state.cam_yaw,
                            self.state.cam_pitch,
                            self.state.cam_distance,
                            self.state.cam_pan_x,
                            self.state.cam_pan_y,
                        );
                    }
                    AdaptProcess::SheetMetal => {
                        let sub = if !self.state.phase4.sheet_summary.is_empty() {
                            self.state.phase4.sheet_summary.clone()
                        } else {
                            "支持 K 因子折弯展开、PEM 压铆映射与激光 DXF 导出".into()
                        };
                        vp.set_preview_overlay(Some((
                            format!("● 钣金折弯 · {}", self.state.phase4.sheet_material.label()),
                            sub,
                            0x66bdff,
                        )));
                        vp.sync_part_preview(
                            cx,
                            &part.meshbin_path,
                            &format!("{} · 钣金折弯", part.display_name),
                            [0.64, 0.78, 0.90, 1.0],
                            false,
                            self.state.cam_yaw,
                            self.state.cam_pitch,
                            self.state.cam_distance,
                            self.state.cam_pan_x,
                            self.state.cam_pan_y,
                        );
                    }
                    AdaptProcess::VacuumCast => {
                        let sub = if !self.state.phase4.vacuum_summary.is_empty() {
                            self.state.phase4.vacuum_summary.clone()
                        } else {
                            "小批量聚氨酯硅胶复模成本、模数与注塑拐点评估".into()
                        };
                        vp.set_preview_overlay(Some((
                            format!("● 硅胶复模 · {}", self.state.phase4.vacuum_resin.label()),
                            sub,
                            0xf4b644,
                        )));
                        vp.sync_part_preview(
                            cx,
                            &part.meshbin_path,
                            &format!("{} · 硅胶复模", part.display_name),
                            [0.92, 0.72, 0.34, 1.0],
                            false,
                            self.state.cam_yaw,
                            self.state.cam_pitch,
                            self.state.cam_distance,
                            self.state.cam_pan_x,
                            self.state.cam_pan_y,
                        );
                    }
                }
                if self.state.is_any_sim_playing() {
                    need_anim_frame = true;
                }
            }
        }
        drop(vp);
        if need_anim_frame {
            self.next_frame = cx.new_next_frame();
        }
    }
}
