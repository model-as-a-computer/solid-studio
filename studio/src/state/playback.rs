//! View controls and process playback.
use super::*;

impl StudioState {
    pub fn change_camera(&mut self, view: crate::model::CameraView) {
        use crate::model::CameraView;
        if !matches!(self.top_stage, TopStage::Import | TopStage::Allocate)
            && !self.print_model_only() && self.inspecting().is_none() {
            return;
        }
        self.pending_camera_focus_part = None;
        if let Some((yaw, pitch)) = view.angles() {
            self.cam_yaw = yaw;
            self.cam_pitch = pitch;
            self.cam_pan_x = 0.;
            self.cam_pan_y = 0.;
            if view == CameraView::Home {
                self.cam_distance = 6.35;
                self.cam_pan_y = 0.05;
                self.orthographic = false;
            }
        } else {
            self.orthographic = view == CameraView::Orthographic;
        }
        if self.inspecting().is_none() && !self.print_model_only() {
            self.save_ui_prefs_only();
        }
    }

    pub fn current_section(&self) -> Option<crate::model::Section> {
        if let Some(overlay) = self.inspecting() {
            return overlay.section.then_some(overlay.plane);
        }
        if !matches!(self.top_stage, TopStage::Import | TopStage::Allocate) {
            return None;
        }
        (self.graph.as_ref()?.view_mode == PeelViewMode::Section).then_some(self.section)
    }

    pub fn move_section(&mut self, axis: SectionAxis, ratio:f32, reverse:bool, save:bool) {
        if (!matches!(self.top_stage,TopStage::Import|TopStage::Allocate) && self.inspecting().is_none()) || !ratio.is_finite() {
            return;
        }
        let plane = crate::model::Section{axis,ratio:ratio.clamp(0.01,0.99),reverse};
        if self.inspecting().is_some() {
            if let Some(overlay)=self.brief.inspection.as_mut() {
                overlay.section=true;
                overlay.plane=plane;
            }
        } else if let Some(g)=self.graph.as_mut() {
            self.section=plane;
            g.view_mode=PeelViewMode::Section;
            if save {self.save_ui_prefs_only();}
        }
    }

    pub fn hide_section(&mut self) {
        if self.inspecting().is_some() {
            if let Some(overlay)=self.brief.inspection.as_mut(){overlay.section=false;}
        } else if self.current_section().is_some() {
            self.set_view_mode(PeelViewMode::Full);
        }
    }

    pub fn set_view_mode(&mut self, mode: PeelViewMode) {
        if let Some(g) = &mut self.graph {
            let mode = g.available_view(mode);
            g.view_mode = mode;
            if mode == PeelViewMode::Peel && g.peel_factor < 0.15 {
                g.peel_factor = 0.45;
            }
            if mode == PeelViewMode::Full {
                g.peel_factor = 0.0;
            }
            self.snap_peel_once = false;
        }
        self.save_ui_prefs_only();
    }

    pub fn set_peel_factor(&mut self, factor: f32) {
        let clamped = factor.clamp(0.0, 1.0);
        if let Some(g) = &mut self.graph {
            let clamped = if g.parts.len() > 1 {clamped} else {0.};
            g.peel_factor = clamped;
            g.view_mode = if clamped <= 0.02 {
                PeelViewMode::Full
            } else {
                PeelViewMode::Peel
            };
            self.snap_peel_once = false;
        }
        self.save_ui_prefs_only();
    }

    pub fn set_color_mode(&mut self, mode: ColorCodeMode) {
        if let Some(g) = &mut self.graph {
            g.color_mode = mode;
        }
        self.save_ui_prefs_only();
    }

    pub fn select_unit(&mut self, unit_id: &str) {
        self.stop_all_playback();
        self.expanded_unit_id = unit_id.to_string();
        self.part_page = 0;
        self.part_show_all_units = false;
        if let Some((pid, _)) = self.hero_part_for_unit(unit_id) {
            self.selected_part_id = pid;
        }
    }

    pub fn set_part_filter_query(&mut self, query: &str) {
        self.part_filter_query = query.to_string();
        self.part_page = 0;
    }

    pub fn toggle_part_scope(&mut self) {
        self.part_show_all_units = !self.part_show_all_units;
        self.part_page = 0;
    }

    /// Filterable part list for `1 Import` workbench — supports 28-part to 131+-part assemblies cleanly!
    pub fn filtered_import_parts(&self) -> Vec<&PartNode> {
        let Some(g) = &self.graph else {
            return Vec::new();
        };
        let q = self.part_filter_query.trim().to_ascii_lowercase();
        let search_all = self.part_show_all_units || !q.is_empty();
        g.parts
            .iter()
            .filter(|p| {
                if !search_all && p.unit_id != self.expanded_unit_id {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    p.display_name.to_ascii_lowercase().contains(&q)
                        || p.part_id.to_ascii_lowercase().contains(&q)
                        || p.assigned_process.short_tag().to_ascii_lowercase().contains(&q)
                }
            })
            .collect()
    }

    pub fn step_part_page(&mut self, delta: isize, page_size: usize) {
        let total = self.filtered_import_parts().len();
        let pages = total.div_ceil(page_size.max(1)).max(1);
        let cur = self.part_page.min(pages - 1) as isize;
        let next = (cur + delta).clamp(0, (pages - 1) as isize) as usize;
        self.part_page = next;
    }

    /// Advance 60fps animation on active stage (FDM playhead, Mold Demold/DFM Morph, CNC 5-Axis, SLA Layer-by-Layer, Ship printer progress).
    pub fn step_active_animation(&mut self) -> bool {
        if self.top_stage != TopStage::Adapt {
            return false;
        }
        if self.adapt_sub_tab == AdaptSubTab::PhysicalFit
            && (self.physical_fit.playing
                || self.physical_fit.try_snap_active
                || self.physical_fit.try_sweep_active)
        {
            let before=self.physical_fit.phase_t;
            self.physical_fit.phase_t += if self.physical_fit.try_snap_active{
                1./self.physical_fit.snap.as_ref().map_or(100,|s|s.trace.len().max(2)-1)as f32
            }else if self.physical_fit.selected_joint.is_some(){0.008}else{0.018};
            if self.physical_fit.try_sweep_active {
                // Include an interference at t=0 once, even if the deepest
                // penetration is later. Resuming from that pose must advance.
                let f=&self.physical_fit;
                let initial=f.trace.first().filter(|w| !f.scrubbed && before==0.
                    && w.progress_ratio==0. && w.penetration_count>0);
                let critical=f.critical_pose().filter(|w| {
                    let hit=w.progress_ratio as f32;
                    hit>before && hit<=f.phase_t
                });
                if let Some(w)=initial.or(critical) {
                    let hit=w.progress_ratio as f32;
                    let when=if hit==0. {"起点".into()}else{format!("行程 {:.2}%",w.progress_ratio*100.)};
                    let text=format!("{} · {when}检出穿透 {:+.3} mm",w.worst_pair,w.min_clearance_mm);
                    self.scrub_fit(hit);
                    self.push_receipt(text);
                    return true;
                }
            }
            if self.physical_fit.phase_t >= 1.0 {
                self.physical_fit.phase_t = 1.;
                self.physical_fit.scrubbed = true;
                self.physical_fit.try_snap_active = false;
                self.physical_fit.try_sweep_active = false;
                self.physical_fit.playing = false;
            }
            return true;
        }
        match self.adapt_process {
            AdaptProcess::Fdm => self.step_move_playback(),
            AdaptProcess::Mold if self.mold.playing => {
                self.mold.phase_t = (self.mold.phase_t + 0.012) % 1.0;
                true
            }
            AdaptProcess::Cnc if self.cnc.playing => {
                let count=self.cnc.survey().map_or(1,|q|q.preview.len().max(1));
                self.cnc.phase_t = (self.cnc.phase_t + 1./(count as f32*25.)) % 1.0;
                true
            }
            AdaptProcess::Sls if self.sls.playing => {
                if self.sls.preview.is_none() {
                    self.sls.playing = false;
                    return true;
                }
                self.sls.phase_t = (self.sls.phase_t + 0.012) % 1.0;
                true
            }
            AdaptProcess::Sla if self.sla.playing || self.sla.sla_move_playing => {
                if self.active_sla_stack.is_none() {
                    self.sla.playing = false;
                    self.sla.sla_move_playing = false;
                    return true;
                }
                let step = match self.sla.printer_arch {
                    SlaPrinterArch::BottomUpMsla => 0.022f32, // 4-beat press -> UV flash -> peel-lift -> dip
                    SlaPrinterArch::TopDownLaser => 0.015f32, // Recoater sweep -> 355nm move-by-move hatch scan
                };
                self.sla.sub_beat_t += step;
                if self.sla.sub_beat_t >= 1.0 {
                    self.sla.sub_beat_t = 0.0;
                    if let Some(stack) = &self.active_sla_stack {
                        let n = stack.slab_count();
                        let mut next_idx = self.sla.active_slab_idx + 1;
                        if next_idx >= n {
                            next_idx = 2.min(n.saturating_sub(1));
                        }
                        self.sla.active_slab_idx = next_idx;
                        self.sla.phase_t = stack.phase_for_slab(next_idx);
                    }
                }
                if let Some(stack) = &self.active_sla_stack {
                    if let Some(ld) = stack.active_layer_data(self.sla.active_slab_idx) {
                        self.sla.active_area_cm2 = ld.area_cm2;
                        self.sla.peel_force_n = ld.peel_force_n;
                        let mv_n = ld.laser_moves.len().max(1);
                        let mv_frac = ((self.sla.sub_beat_t - 0.18) / 0.82).clamp(0.0, 1.0);
                        self.sla.active_laser_move = ((mv_n as f32 * mv_frac).round() as usize).min(mv_n);
                    }
                }
                true
            }
            _ => false,
        }
    }

    pub fn toggle_sim_play(&mut self) {
        if self.print_model_only() { return; }
        if self.adapt_sub_tab == AdaptSubTab::PhysicalFit {
            self.physical_fit.playing = !self.physical_fit.playing;
            return;
        }
        match self.adapt_process {
            AdaptProcess::Fdm => self.move_playing = self.current_fdm_slice() && !self.move_playing,
            AdaptProcess::Mold => self.mold.playing = !self.mold.playing,
            AdaptProcess::Cnc => {
                self.cnc.feature_focus = None;
                self.cnc.playing = !self.cnc.playing;
            }
            AdaptProcess::Sls => self.sls.playing = !self.sls.playing,
            AdaptProcess::Sla => {
                let next = !(self.sla.playing || self.sla.sla_move_playing);
                self.sla.playing = next;
                self.sla.sla_move_playing = next && self.sla.printer_arch == SlaPrinterArch::TopDownLaser;
            }
            AdaptProcess::SheetMetal | AdaptProcess::VacuumCast => {}
        }
    }

    pub fn set_sim_phase(&mut self, t: f32) {
        if self.print_model_only() { return; }
        let clamped = t.clamp(0.02, 1.0);
        if self.adapt_sub_tab == AdaptSubTab::PhysicalFit {
            self.physical_fit.playing = false;
            self.physical_fit.phase_t = clamped;
            return;
        }
        match self.adapt_process {
            AdaptProcess::Fdm => {
                self.move_playing = false;
                self.set_active_move_ratio(clamped);
            }
            AdaptProcess::Mold => {
                self.mold.playing = false;
                self.mold.phase_t = clamped;
            }
            AdaptProcess::Cnc => {
                self.cnc.playing = false;
                self.cnc.feature_focus = None;
                self.cnc.phase_t = clamped;
            }
            AdaptProcess::Sls => {
                self.sls.playing = false;
                self.sls.phase_t = clamped;
            }
            AdaptProcess::SheetMetal | AdaptProcess::VacuumCast => {}
            AdaptProcess::Sla => {
                self.sla.playing = false;
                self.sla.sla_move_playing = false;
                // Bottom timeline in SLA scrubs intra-layer 4-beat MSLA cycle OR Laser SLA scan progress!
                self.sla.sub_beat_t = clamped;
                if let Some(stack) = &self.active_sla_stack {
                    if let Some(ld) = stack.active_layer_data(self.sla.active_slab_idx) {
                        let mv_n = ld.laser_moves.len().max(1);
                        let mv_frac = ((clamped - 0.18) / 0.82).clamp(0.0, 1.0);
                        self.sla.active_laser_move = ((mv_n as f32 * mv_frac).round() as usize).min(mv_n);
                    }
                }
            }
        }
    }

    pub fn set_active_layer(&mut self, layer: u32) {
        self.move_playing = false;
        if let Some(b) = &self.active_beads {
            let l = layer.clamp(1, b.layer_count.max(1));
            self.active_layer = l;
            let max_m = b.moves_in_layer(l);
            self.active_move = self.active_move.clamp(1, max_m);
        }
    }

    pub fn set_active_move_ratio(&mut self, ratio: f32) {
        if let Some(b) = &self.active_beads {
            let max_m = b.moves_in_layer(self.active_layer);
            self.active_move =
                1 + ((max_m - 1) as f32 * ratio.clamp(0., 1.)).round() as u32;
        }
    }

    pub fn step_move_playback(&mut self) -> bool {
        if !self.move_playing {
            return false;
        }
        let Some(b) = &self.active_beads else {
            self.move_playing = false;
            return false;
        };
        let max_m = b.moves_in_layer(self.active_layer);
        let step = (max_m / 45).max(1);
        if self.active_move + step <= max_m {
            self.active_move += step;
        } else if self.active_layer < b.layer_count {
            self.active_layer += 1;
            self.active_move = 1;
        } else {
            self.active_move = max_m;
            self.move_playing = false;
        }
        true
    }
}
