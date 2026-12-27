//! Dispatch filament and resin work and apply only results for the current request.
use super::*;

impl StudioState {
    pub fn dispatch_fdm_slice_for_active_part(&mut self) {
        self.start_fdm_preview(true);
    }

    pub(super) fn refresh_edited_slice(&mut self) {
        self.cancel_in_flight_slice();
        self.clear_fdm_preview();
        self.active_sla_stack=None;
        if self.top_stage!=TopStage::Adapt {return;}
        match self.adapt_process {
            AdaptProcess::Fdm => self.start_fdm_preview(false),
            AdaptProcess::Sla => self.dispatch_sla_slice_for_active_part(),
            _=>{}
        }
    }

    // Keep open shells available for inspection. A slicer can close holes
    // heuristically, so never cache or show that result as the selected part.
    pub(super) fn require_printable_mesh(&mut self)->bool{
        let Some(p)=self.active_part() else{return false;};
        if p.metrics.printable_solid(){return true;}
        let error=format!("{} · 实体未闭合或体积无效，暂停切片",p.display_name);
        self.cancel_in_flight_slice();
        self.clear_fdm_preview();
        self.active_sla_stack=None;
        self.status_toast=error.clone();
        self.push_receipt(error);
        false
    }

    pub(super) fn start_fdm_preview(&mut self,reset_view:bool) {
        if !self.require_printable_mesh() {
            if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
                eprintln!("[studio-failed] fdm {}", self.status_toast);
            }
            return;
        }
        let (resolved_id, mesh_path, part_name, purchased) = {
            let Some(p) = self.active_part() else {
                return;
            };
            (
                p.part_id.clone(),
                p.meshbin_path.clone(),
                p.display_name.clone(),
                p.is_purchased(),
            )
        };
        if reset_view {
            self.cam_yaw = -0.62;
            self.cam_pitch = 0.46;
            self.cam_distance = 4.95;
            self.cam_pan_x = 0.0;
            self.cam_pan_y = 0.44;
        }

        let cache_key=match SliceCacheKey::new(&resolved_id,Path::new(&mesh_path),&self.workspace.source_sha256,
            &self.slice_params,&self.material_for(ProcessKind::Fdm),self.printer_profile.id(),self.load_case(&resolved_id).fdm_orientation_deg){
            Ok(key)=>key,
            Err(e) => { self.fail_fdm_preview(format!("网格无法校验 · {e}")); return; }
        };
        if self.slicing_in_progress() && self.active_fdm_key.as_ref() == Some(&cache_key) {
            return;
        }
        self.clear_fdm_preview();
        self.active_fdm_key=Some(cache_key.clone());
        if let Some((beads, summary)) = self.slice_cache.recall(&cache_key) {
            self.cancel_in_flight_slice();
            self.apply_completed_slice(&resolved_id, &part_name, purchased, beads, summary, false);
            return;
        }

        self.slice_gen = self.slice_gen.wrapping_add(1);
        let gen = self.slice_gen;
        match self.fab_worker.request_slice(
            gen, cache_key, resolved_id, part_name, PathBuf::from(&mesh_path), self.slice_params.clone(),
        ) {
            Ok(()) => self.fdm_job = FdmJob::Running {
                part: self.selected_part_id.clone(), started: std::time::Instant::now(), seconds: 0, stage: None,
            },
            Err(reason) => self.fail_fdm_preview(reason),
        }
    }

    pub(super) fn apply_completed_slice(
        &mut self,
        _part_id: &str,
        part_name: &str,
        purchased: bool,
        beads: BeadsFile,
        summary: FabSliceSummary,
        emit_chat: bool,
    ) {
        let target_layer = ((beads.layer_count as f32 * 0.66).round() as u32)
            .clamp(1, beads.layer_count.max(1));
        let moves_l = beads.moves_in_layer(target_layer);
        let target_move = ((moves_l as f32 * 0.78).round() as u32).max(1).min(moves_l);

        self.active_layer = target_layer;
        self.active_move = target_move;
        self.fdm_job = FdmJob::Idle;
        // Previewing a slice must not silently replace a procurement quote.
        self.active_beads = Some(beads);
        self.push_receipt(format!(
            "✓ 已完成 {} 层真实切片，定位第 {} 层",
            summary.layer_count, target_layer
        ));
        if emit_chat && !self.comparing_processes() {
            let note = if purchased {
                format!(
                    "「{part_name}」已选外购。FDM 试切共 {} 层，未改变采购规格和分配。",
                    summary.layer_count
                )
            } else {
                format!(
                    "「{part_name}」已完成 {:.2} mm 层高 · {:.0}% {} 真切片（{} 层 · 耗材 {:.1} g · 约 {:.0} min）。左侧可切至注塑、五轴 CNC 或光敏 SLA 独立演练。",
                    summary.layer_height_mm,
                    summary.infill_pct,
                    summary.infill_pattern,
                    summary.layer_count,
                    summary.filament_g,
                    summary.print_time_min
                )
            };
            self.push_chat(false, note);
        }
        self.active_slice_summary = Some(summary);
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some(){eprintln!("[studio-ready] fdm");}
    }


    pub fn reslice_active_node(&mut self, infill_pct: f32, pattern: &str) {
        if !infill_pct.is_finite(){return;}
        let percent=infill_pct.clamp(5.,95.);
        let pattern=pattern.to_ascii_lowercase();
        if self.slice_params.infill_pct==percent && self.slice_params.infill_pattern==pattern{return}
        self.push_undo_snapshot();
        self.stop_all_playback();
        self.slice_params.infill_pct=percent;
        self.slice_params.infill_pattern=pattern;
        self.process_settings_changed(ProcessKind::Fdm);
        self.enter_adapt_process(AdaptProcess::Fdm, None);
    }

    /// Pure FDM 3-Variant selection (`F-A 结构强化`, `F-B 快速验证`, `F-C 精细外观`):
    /// Stops all animations, updates filament/layer/infill/walls, preserves selected part, and re-slices asynchronously!
    pub fn select_fdm_variant(&mut self, variant: FdmVariant) {
        self.push_undo_snapshot();
        self.stop_all_playback();
        let previous=(self.fdm_filament,self.slice_params.clone());
        self.fdm_variant = variant;
        (self.fdm_filament,self.slice_params)=variant.profile(self.slice_params.nozzle_mm);
        self.push_receipt(format!("已切换 {} · {:.2} mm · {:.0}% · {} 壁",self.fdm_filament.label(),
            self.slice_params.layer_height_mm,self.slice_params.infill_pct,self.slice_params.wall_loops));
        if previous.0!=self.fdm_filament || previous.1!=self.slice_params{
            self.process_settings_changed(ProcessKind::Fdm);
        }else{self.recompute_dirty_and_stale();}
        self.dispatch_fdm_slice_for_active_part();
    }

    pub fn toggle_fdm_support(&mut self) {
        self.push_undo_snapshot();
        self.stop_all_playback();
        self.slice_params.support_enabled = !self.slice_params.support_enabled;
        self.process_settings_changed(ProcessKind::Fdm);
        self.dispatch_fdm_slice_for_active_part();
    }

    pub fn set_fdm_nozzle(&mut self, nozzle_mm: f32) {
        if !nozzle_mm.is_finite() || self.slice_params.nozzle_mm==nozzle_mm.clamp(0.25,0.8){return}
        self.push_undo_snapshot();
        self.stop_all_playback();
        self.slice_params.nozzle_mm = nozzle_mm.clamp(0.25, 0.80);
        self.process_settings_changed(ProcessKind::Fdm);
        self.push_receipt(format!("✓ FDM 喷嘴切换：{:.1} mm（后台重切中）", self.slice_params.nozzle_mm));
        self.dispatch_fdm_slice_for_active_part();
    }

    pub fn set_fdm_filament(&mut self, fil: FdmFilament) {
        if self.fdm_filament==fil{return}
        self.push_undo_snapshot();
        self.stop_all_playback();
        self.fdm_filament = fil;
        self.process_settings_changed(ProcessKind::Fdm);
        self.dispatch_fdm_slice_for_active_part();
        self.push_receipt(format!("✓ FDM 耗材切换：{}（¥{:.0}/kg）", fil.label(), fil.cny_per_kg()));
    }

    /// Non-blocking 0ms `SLD1` SLA tile & laser hatch slice dispatch (cached in memory!).
    pub fn dispatch_sla_slice_for_active_part(&mut self) {
        if self.print_model_only() && self.inspecting().is_some() {
            self.return_from_inspection();
        }
        self.sla.playing = false;
        self.sla.sla_move_playing = false;
        self.sla_slice_gen=self.sla_slice_gen.wrapping_add(1);
        let gen=self.sla_slice_gen;
        self.sla_worker.cancel_pending(gen);
        self.active_sla_stack=None;
        self.sla_slicing_in_progress=false;
        self.sla.slice_error.clear();
        self.sla.active_area_cm2=0.;
        self.sla.peak_area_cm2=0.;
        self.sla.peel_force_n=0.;
        self.sla.detected_islands=0;
        self.sla.suction_cups_active=0;
        self.sla.suction_cups_raw=0;
        self.sla.live_support_count=0;
        self.sla.active_laser_move=0;
        self.sla.total_laser_moves=0;
        self.sla.active_slab_idx=0;
        self.sla.peak_layer_idx=0;
        self.sla.peak_physical_layer=0;
        let Some(p) = self.active_part().cloned() else { return; };
        if !self.require_printable_mesh(){
            self.sla.slice_error=self.status_toast.clone();
            self.print_preview_failed("sla", &self.sla.slice_error.clone());
            return;
        }
        let Ok(cache_key)=self.sla_key(&p) else{
            self.sla.slice_error="无法读取 SLA 零件网格".into();
            self.print_preview_failed("sla", "无法读取 SLA 零件网格");
            self.push_receipt(self.sla.slice_error.clone());return;
        };
        let tilt_deg=cache_key.tilt_deg_x10 as f32/10.;
        let hollow=cache_key.hollow_enabled;
        let drains=cache_key.drain_holes_enabled;
        let layer_mm=cache_key.layer_um as f32/1000.;
        if let Some(cached)=self.sla_slice_cache.get(&cache_key).cloned(){
            self.apply_completed_sla_stack(cached);
            return;
        }
        self.sla_slicing_in_progress = true;
        if let Err(error) = self.sla_worker.request_slice(
            gen,
            cache_key,
            p.part_id.clone(),
            PathBuf::from(&p.meshbin_path),
            tilt_deg,
            hollow,
            drains,
            layer_mm,
        ) { self.fail_sla_preview(&error); }
    }

    pub(super) fn apply_completed_sla_stack(&mut self, stack: SlaSliceStack) {
        self.sla_slicing_in_progress = false;
        let slab_idx = stack.layer_index_for_phase(self.sla.phase_t);
        self.sla.active_slab_idx = slab_idx;
        self.sla.detected_islands = stack.islands.len();
        self.sla.suction_cups_raw = stack.suction_cups_raw;
        self.sla.suction_cups_active = stack.suction_cups_active;
        self.sla.peak_layer_idx = stack.peak_layer_idx;
        self.sla.peak_physical_layer = stack.physical_layer_for_slab(stack.peak_layer_idx);
        self.sla.peak_area_cm2 = stack.peak_area_cm2;
        if let Some(ld) = stack.active_layer_data(slab_idx) {
            self.sla.active_area_cm2 = ld.area_cm2;
            self.sla.peel_force_n = ld.peel_force_n;
            let mv_n = ld.laser_moves.len().max(1);
            let mv_frac = ((self.sla.sub_beat_t - 0.18) / 0.82).clamp(0.0, 1.0);
            self.sla.active_laser_move = ((mv_n as f32 * mv_frac).round() as usize).min(mv_n);
        }
        self.active_sla_stack = Some(stack);
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_some(){eprintln!("[studio-ready] sla");}
    }

    pub fn set_sla_variant(&mut self, variant: SlaVariant) {
        self.stop_all_playback();
        let hollow=variant!=SlaVariant::Flat0Solid;
        if self.sla.variant==variant && self.sla.show_hollow_cavity==hollow{return;}
        self.push_undo_snapshot();
        self.sla.variant=variant;
        self.sla.show_hollow_cavity=hollow;
        self.process_settings_changed(ProcessKind::Sla);
        self.dispatch_sla_slice_for_active_part();
    }

    pub fn set_sla_sub_mode(&mut self, sub: SlaSubMode) {
        self.stop_all_playback();
        self.sla.sub_mode = sub;
        if sub == SlaSubMode::HollowSection {
            // Section view never changes the manufacturing parameters.
            self.cam_yaw = -0.24;
            self.cam_pitch = 0.25;
            self.cam_distance = 5.45;
            self.cam_pan_x = 0.0;
            self.cam_pan_y = 0.56;
            self.dispatch_sla_slice_for_active_part();
        }
    }

    pub fn sla_adjacent_phase(&self,direction:isize)->f32{
        let Some(s)=self.active_sla_stack.as_ref()else{return self.sla.phase_t;};
        let curr=s.layer_index_for_phase(self.sla.phase_t);
        s.phase_for_slab(curr.saturating_add_signed(direction).min(s.layers.len()-1))
    }
    pub fn set_sla_layer_phase(&mut self, t: f32) {
        self.stop_all_playback();
        if self.active_sla_stack.is_none() { return; }
        self.sla.phase_t = t.clamp(0., 1.0);
        if let Some(stack) = &self.active_sla_stack {
            let idx = stack.layer_index_for_phase(self.sla.phase_t);
            self.sla.active_slab_idx = idx;
            if let Some(ld) = stack.active_layer_data(idx) {
                self.sla.active_area_cm2 = ld.area_cm2;
                self.sla.peel_force_n = ld.peel_force_n;
                let mv_n = ld.laser_moves.len().max(1);
                let mv_frac = ((self.sla.sub_beat_t - 0.18) / 0.82).clamp(0.0, 1.0);
                self.sla.active_laser_move = ((mv_n as f32 * mv_frac).round() as usize).min(mv_n);
            }
        }
    }

    pub fn jump_sla_to_peak_peel_layer(&mut self) {
        self.stop_all_playback();
        if let Some(stack) = &self.active_sla_stack {
            let pk = stack.peak_layer_idx;
            let t = stack.phase_for_slab(pk);
            let phys = stack.physical_layer_for_slab(pk);
            let area = stack.peak_area_cm2;
            let force = stack.layers[pk].peel_force_n;
            self.sla.phase_t = t;
            self.sla.active_slab_idx = pk;
            self.sla.sub_beat_t = 0.64; // Land on dramatic peel-lift beat / laser mid-scan!
            self.sla.active_area_cm2 = area;
            self.sla.peel_force_n = force;
            self.push_receipt(format!(
                "⚠ 已跳至最大截面层：第 {phys} 层（截面 {area:.2} cm² · 估算 {force:.1} N）"
            ));
        }
    }

    pub fn toggle_sla_drain_holes(&mut self) {
        self.stop_all_playback();
        self.push_undo_snapshot();
        self.sla.show_drain_holes = !self.sla.show_drain_holes;
        if self.sla.show_hollow_cavity{self.process_settings_changed(ProcessKind::Sla);}
        else{self.recompute_dirty_and_stale();}
        self.dispatch_sla_slice_for_active_part();
    }

    pub fn toggle_sla_lattice(&mut self) {
        self.stop_all_playback();
        self.push_undo_snapshot();
        self.sla.show_honeycomb = !self.sla.show_honeycomb;
        if self.sla.show_hollow_cavity{self.process_settings_changed(ProcessKind::Sla);}
        else{self.recompute_dirty_and_stale();}
        self.dispatch_sla_slice_for_active_part();
    }

    pub fn toggle_sla_hollow(&mut self) {
        self.stop_all_playback();
        self.push_undo_snapshot();
        if self.sla.variant==SlaVariant::Flat0Solid{self.sla.variant=SlaVariant::Tilt35Hollow;self.sla.show_hollow_cavity=true;}
        else{self.sla.show_hollow_cavity = !self.sla.show_hollow_cavity;}
        self.process_settings_changed(ProcessKind::Sla);
        self.dispatch_sla_slice_for_active_part();
    }

    pub(super) fn handle_fab_event(&mut self, ev: FabWorkEvent) -> bool {
        match ev {
            FabWorkEvent::Stage { gen, stage } if gen == self.slice_gen => {
                let FdmJob::Running { stage: current, .. } = &mut self.fdm_job else {
                    return false;
                };
                *current = Some(stage);
                true
            }
            FabWorkEvent::SliceDone {
                gen,
                cache_key,
                part_id,
                result,
            } if gen == self.slice_gen && self.active_fdm_key.as_ref() == Some(&cache_key)
                && self.slicing_in_progress() => match result {
                Ok(boxed) => {
                    let (beads, summary) = *boxed;
                    self.fdm_job = FdmJob::Idle;
                    self.slice_cache.insert(cache_key, (beads.clone(), summary.clone()));
                    if gen == self.slice_gen
                        && matches!(self.top_stage,TopStage::Adapt|TopStage::Ship)
                        && self.adapt_process == AdaptProcess::Fdm
                        && self.selected_part_id == part_id
                    {
                        let (pname, purchased) = self
                            .graph
                            .as_ref()
                            .and_then(|g| g.part_by_id(&part_id))
                            .map(|p| (p.display_name.clone(), p.is_purchased()))
                            .unwrap_or_else(|| (part_id.clone(), false));
                        self.apply_completed_slice(
                            &part_id, &pname, purchased, beads, summary, true,
                        );
                        return true;
                    }
                    false
                }
                Err(e) => {
                    if !self.comparing_processes() {
                        self.push_chat(false, format!("切片未完成：{e}"));
                    }
                    self.fail_fdm_preview(e);
                    true
                }
            },
            _ => false,
        }
    }

    pub(super) fn poll_sla_preview(&mut self) -> bool {
        let mut changed = false;
        loop {
            match self.sla_worker.try_recv() {
                Ok(ev) => changed |= self.handle_sla_event(ev),
                Err(mpsc::TryRecvError::Disconnected) if self.sla_slicing_in_progress => {
                    self.fail_sla_preview("SLA 切片线程已退出，请重试");
                    return true;
                }
                Err(_) => return changed,
            }
        }
    }

    fn fail_sla_preview(&mut self, error: &str) {
        self.sla_slicing_in_progress = false;
        self.active_sla_stack = None;
        self.sla.slice_error = if error.contains("exceeds the selected profile") {
            "超出打印范围 · 请更改朝向或工艺".into()
        } else if error.contains("线程") {
            error.into()
        } else {
            "切片失败 · 请检查网格".into()
        };
        self.print_preview_failed("sla", error);
        self.push_receipt(format!("SLA 切片失败 · {error}"));
    }

    pub(super) fn handle_sla_event(&mut self, ev: SlaWorkEvent) -> bool {
        match ev {
            SlaWorkEvent::SliceDone {
                gen,
                cache_key,
                part_id,
                result,
            } => match result {
                Ok(boxed) => {
                    let stack = *boxed;
                    if gen!=self.sla_slice_gen{return false;}
                    self.sla_slicing_in_progress=false;
                    if self.sla_slice_cache.len()>=2{self.sla_slice_cache.clear();}
                    self.sla_slice_cache.insert(cache_key, stack.clone());
                    if gen == self.sla_slice_gen
                        && self.top_stage == TopStage::Adapt
                        && self.adapt_process == AdaptProcess::Sla
                        && self.selected_part_id == part_id
                    {
                        self.apply_completed_sla_stack(stack);
                        return true;
                    }
                    false
                }
                Err(e) => {
                    if gen == self.sla_slice_gen {
                        self.fail_sla_preview(&e);
                        return true;
                    }
                    false
                }
            },
        }
    }

    pub fn wait_for_pending_fab_jobs(&mut self) {
        while self.slicing_in_progress() {
            if let Some(ev) = self.fab_worker.recv_blocking() {
                self.handle_fab_event(ev);
            } else {
                self.fail_fdm_preview("切片线程已退出，请重试".into());
                break;
            }
        }
        while self.sla_slicing_in_progress {
            if let Some(ev) = self.sla_worker.recv_blocking() {
                self.handle_sla_event(ev);
            } else {
                self.fail_sla_preview("SLA 切片线程已退出，请重试");
                break;
            }
        }
        let start=std::time::Instant::now();
        while self.exporting_in_progress || self.delivery.busy() || self.adapting() || self.reviewing_prints() {
            self.poll_live_bridges();
            if start.elapsed()>std::time::Duration::from_secs(300) {
                self.delivery_interrupted();
                self.status_toast="交付服务超时，尚未验证".into();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
}
