//! Adapt scope, active members and process navigation.
use super::*;

impl StudioState {
    pub fn set_adapt_scope(&mut self, scope: AdaptScopeMode) {
        self.brief.inspection = None;
        self.stop_all_playback();
        self.adapt_scope = scope;
        match scope {
            AdaptScopeMode::SinglePart => {
                if let Some(p) = self.active_part().cloned() {
                    self.enter_adapt_process(self.adapt_process, Some(&p.part_id));
                    let message=if let Some(u)=self.active_unit_for_selected_part().filter(|u|u.locked_indivisible && u.part_ids.len()>1){
                        format!("单件视图 · 确认工艺将应用至锁定的 {} 件",u.part_ids.len())
                    }else{format!("单件视图 · {}",p.display_name)};
                    self.push_receipt(message);
                }
            }
            AdaptScopeMode::IndivisibleUnit => {
                self.cam_yaw = -0.58;
                self.cam_pitch = 0.56;
                self.cam_distance = 6.55;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.06;
                if let Some(u) = self.active_unit_for_selected_part() {
                    let uname = u.display_name.clone();
                    let n = u.part_ids.len();
                    self.push_receipt(format!("✓ 切换不可分整组视角：{uname}（{n} 件联动）"));
                }
            }
        }
    }

    /// Select a component inside `3 Adapt` (used by 3D single-click on `不可分整组` build plate & `◀/▶` stepper).
    /// Stops all playback immediately; stays in `IndivisibleUnit` if currently viewing the group plate,
    /// OR refreshes active FDM/SLA/Mold/CNC simulator immediately when in `SinglePart` mode!
    pub fn select_part_in_adapt(&mut self, part_id: &str) {
        self.brief.inspection = None;
        self.stop_all_playback();
        let Some((uid, pname)) = self
            .graph
            .as_ref()
            .and_then(|g| g.part_by_id(part_id))
            .map(|p| (p.unit_id.clone(), p.display_name.clone()))
        else {
            return;
        };
        self.selected_part_id = part_id.to_string();
        self.restore_controls();
        self.expanded_unit_id = uid;
        if self.top_stage == TopStage::Adapt && self.adapt_scope == AdaptScopeMode::SinglePart {
            match self.adapt_process {
                AdaptProcess::Mold | AdaptProcess::Cnc if !self.can_simulate_tooling() => {
                    self.cancel_in_flight_slice();
                    self.cam_pan_x = 0.;
                    self.cam_pan_y = 0.;
                    self.cam_distance = 5.8;
                }
                AdaptProcess::Fdm => self.dispatch_fdm_slice_for_active_part(),
                AdaptProcess::Sla => self.dispatch_sla_slice_for_active_part(),
                AdaptProcess::Mold => {
                    if self.mold.sub_mode == MoldSubMode::CoolingWarpage {
                        self.dispatch_mold_v22_mcp_sync();
                    }
                }
                AdaptProcess::Cnc => self.request_cnc_reach(),
                AdaptProcess::Sls => { self.poll_powder(); }
                AdaptProcess::SheetMetal | AdaptProcess::VacuumCast => {
                    self.cancel_in_flight_slice();
                }
            }
            self.refresh_v3_analyses();
            self.push_receipt(format!("✓ 已切换精调部件：{pname}"));
        } else {
            if self.adapt_sub_tab==AdaptSubTab::PhysicalFit {self.refresh_v3_analyses();}
            self.push_receipt(format!("✓ 已聚焦同组部件：{pname}（双击直接进入单件精调）"));
        }
    }

    /// Drill directly from `不可分整组` into `单件精调` for the exact clicked/focused component
    /// (preserving the active `adapt_process` and stopping any running animation!).
    pub fn drill_into_single_part_from_group(&mut self, part_id: &str) {
        self.stop_all_playback();
        let resolved = if !part_id.is_empty()
            && self
                .graph
                .as_ref()
                .is_some_and(|g| g.part_by_id(part_id).is_some())
        {
            part_id.to_string()
        } else {
            self.selected_part_id.clone()
        };
        if resolved.is_empty() {
            return;
        }
        if !self.open_part_process(&resolved, Some(self.adapt_process)) {return;}
        if let Some(p) = self.active_part() {
            let pname = p.display_name.clone();
            self.push_receipt(format!("✓ 已进入单件精调：{pname}"));
        }
    }

    /// Returns `(1-based index, total parts)` for the selected part within its active manufacturing unit.
    pub fn adapt_unit_part_position(&self) -> (usize, usize) {
        let parts = self.active_unit_parts();
        if parts.is_empty() {
            return (1, 1);
        }
        let idx = parts
            .iter()
            .position(|p| p.part_id == self.selected_part_id)
            .unwrap_or(0);
        (idx + 1, parts.len())
    }

    /// Cycle through EVERY component inside the active manufacturing unit (`◀` / `▶` stepper in `3 Adapt`).
    pub fn step_adapt_unit_part(&mut self, delta: isize) {
        self.stop_all_playback();
        let ids: Vec<String> = self
            .active_unit_parts()
            .into_iter()
            .map(|p| p.part_id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        let cur = ids
            .iter()
            .position(|id| id == &self.selected_part_id)
            .unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(ids.len() as isize) as usize;
        let next_pid = ids[next].clone();
        self.select_part_in_adapt(&next_pid);
    }

    pub fn active_unit_for_selected_part(&self) -> Option<&ManufacturingUnit> {
        let g = self.graph.as_ref()?;
        if let Some(p) = g.part_by_id(&self.selected_part_id) {
            if let Some(u) = g.units.iter().find(|u| u.unit_id == p.unit_id) {
                return Some(u);
            }
        }
        g.units.iter().find(|u| u.unit_id == self.expanded_unit_id).or_else(|| g.units.first())
    }

    pub fn active_unit_parts(&self) -> Vec<&PartNode> {
        let Some(g) = &self.graph else {
            return Vec::new();
        };
        let Some(u) = self.active_unit_for_selected_part() else {
            return Vec::new();
        };
        g.parts
            .iter()
            .filter(|p| u.part_ids.contains(&p.part_id))
            .collect()
    }

    pub fn stop_all_playback(&mut self) {
        self.move_playing = false;
        self.mold.playing = false;
        self.cnc.playing = false;
        self.sla.playing = false;
        self.sla.sla_move_playing = false;
        self.sls.playing = false;
        self.physical_fit.playing = false;
        self.physical_fit.scrubbed=false;
        self.physical_fit.phase_t=0.;
        self.physical_fit.snap_mode=false;
        self.physical_fit.try_snap_active = false;
        self.physical_fit.try_sweep_active = false;
    }

    pub fn is_any_sim_playing(&self) -> bool {
        self.move_playing
            || self.mold.playing
            || self.cnc.playing
            || self.sla.playing
            || self.sla.sla_move_playing
            || self.sls.playing
            || self.physical_fit.playing
            || self.physical_fit.try_snap_active
            || self.physical_fit.try_sweep_active
    }

    pub(super) fn cancel_in_flight_slice(&mut self) {
        self.cancel_fdm_job();
        if self.sla_slicing_in_progress {
            self.sla_slice_gen = self.sla_slice_gen.wrapping_add(1);
            self.sla_worker.cancel_pending(self.sla_slice_gen);
            self.sla_slicing_in_progress = false;
        }
    }

    pub fn active_part(&self) -> Option<&PartNode> {
        let g = self.graph.as_ref()?;
        g.part_by_id(&self.selected_part_id)
            .or_else(|| g.parts.first())
    }

    /// Identical STEP instances can have the same product name. Use the
    /// stable member ID where the user must identify a specific instance.
    pub fn member_caption<'a>(&self, part: &'a PartNode) -> &'a str {
        if self.graph.as_ref().is_some_and(|g| g.parts.iter().any(|other|
            other.part_id != part.part_id && other.display_name == part.display_name)) {
            &part.part_id
        } else {
            &part.display_name
        }
    }

    pub fn active_unit(&self) -> Option<&ManufacturingUnit> {
        let g = self.graph.as_ref()?;
        if let Some(p) = self.active_part() {
            if let Some(u) = g.units.iter().find(|u| u.unit_id == p.unit_id) {
                return Some(u);
            }
        }
        g.units
            .iter()
            .find(|u| u.unit_id == self.expanded_unit_id)
            .or_else(|| g.units.first())
    }

    pub fn enter_adapt_sub_tab(&mut self, tab: AdaptSubTab) {
        self.brief.inspection = None;
        self.stop_all_playback();
        self.screen = ScreenMode::Workspace;
        self.top_stage = TopStage::Adapt;
        self.adapt_sub_tab = tab;
        self.refresh_v3_analyses();
        match tab {
            AdaptSubTab::ProcessSim => {
                let pid = self.selected_part_id.clone();
                self.enter_adapt_process(self.adapt_process, Some(&pid));
            }
            AdaptSubTab::WallSizing => {
                self.cam_yaw = -0.52;
                self.cam_pitch = 0.28;
                self.cam_distance = 6.35;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.55;
                self.request_wall();
                self.push_receipt("正在逐档生成壁厚与筋，等待独立静载校核");
            }
            AdaptSubTab::DatumLock => {
                self.cam_yaw = -0.58;
                self.cam_pitch = 0.34;
                self.cam_distance = 6.20;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.06;
                self.request_datums();
                self.push_receipt("正在从当前零件识别候选基准");
            }
            AdaptSubTab::PhysicalFit => {
                self.cam_yaw = -0.55;
                self.cam_pitch = 0.35;
                self.cam_distance = 6.25;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.05;
                self.request_fit();
                self.push_receipt("等待引擎计算装配、运动与良率");
            }
        }
    }

    pub fn toggle_datum_pin_mode(&mut self) {
        self.datum_lock.pin_mode_active = !self.datum_lock.pin_mode_active;
        let msg = if self.datum_lock.pin_mode_active {
            "📍 3D 批注模式已开启：直接单击 3D 模型表面即可落针批注"
        } else {
            "已退出 3D 批注模式（恢复普通点选）"
        };
        self.push_receipt(msg);
    }

    pub fn toggle_datum_explode(&mut self) {
        self.datum_lock.explode_check = !self.datum_lock.explode_check;
        self.push_receipt(if self.datum_lock.explode_check {
            "✓ 已展开检查跨工艺双边让位间隙"
        } else {
            "✓ 已合拢恢复原位基准视图"
        });
    }

    pub fn fix_fit_interference_and_rerun(&mut self) {
        self.stop_all_playback();
        self.request_fit();
        self.push_receipt("核对当前实体与补偿候选 · 仅试算");
    }

    pub fn scrub_snap(&mut self,phase:f32){
        if !phase.is_finite() || self.physical_fit.snap.is_none(){return}
        self.stop_all_playback();
        let f=&mut self.physical_fit;
        f.phase_t=phase.clamp(0.,1.);
        f.scrubbed=true;
        f.snap_mode=true;
    }

    pub fn trigger_try_snap(&mut self) {
        let f=&self.physical_fit;
        if f.try_snap_active{
            self.scrub_snap(f.phase_t);
            return
        }
        let Some(s)=&f.snap else{
            self.push_receipt(if f.snap_issue.is_empty(){"需可识别的悬臂卡扣及配对挡块，当前无压入力结果".into()}else{f.snap_issue.clone()});
            return
        };
        let start=if f.snap_mode && f.phase_t<1.{f.phase_t}else{0.};
        let msg=format!("{} · 无摩擦估算 · 拔出 {:.2} N · 压入 {:.2} N",s.material,s.retention_force_n,s.insertion_force_n);
        self.stop_all_playback();
        self.physical_fit.snap_mode=true;
        self.physical_fit.try_snap_active=true;
        self.physical_fit.phase_t=start;
        self.push_receipt(msg);
    }

    pub fn set_fit_display(&mut self,display:FitDisplay){
        if self.engineering_pending("assembly_simulate_contact_fit"){self.push_receipt("正在核对路径，请稍后再切换视图");return}
        if self.physical_fit.snap_mode{self.stop_all_playback();}
        if display==FitDisplay::Magnified{
            self.stop_all_playback();
        }
        self.physical_fit.display=display;
        self.refresh_v3_analyses();
        let f=&self.physical_fit;
        if display!=FitDisplay::Nominal && !f.predicted(){
            self.push_receipt("缺少完整的成品变形数据 · 仅显示名义几何");
        }else if display==FitDisplay::Magnified{
            self.push_receipt("仅放大静态变形 · 读数和运动按真实比例计算");
        }
    }

    pub fn trigger_try_sweep(&mut self) {
        let resume=!self.physical_fit.snap_mode && self.physical_fit.scrubbed && self.physical_fit.phase_t<1.;
        let start=if resume{self.physical_fit.phase_t}else{0.};
        self.stop_all_playback();
        let f=&self.physical_fit;
        if f.frames<2 || (f.selected_joint.is_none() && f.translations_mm.len()!=self.workspace.part_map.len()) {
            if f.pair_count!=Some(0) { self.request_fit(); }
            self.push_receipt("无可播放的运动数据，请核对装配对与计算结果");
            return;
        }
        self.physical_fit.try_sweep_active=true;
        self.physical_fit.scrubbed=resume;
        self.physical_fit.phase_t=start;
        self.push_receipt(self.physical_fit.motion_label());
    }

    /// Enter a process study. All five tabs preserve the selected member.
    /// Priority: (1) valid `explicit_part_id`, (2) current valid `self.selected_part_id`,
    /// (3) `find_best_part_for_process(proc)` ONLY when no part is selected.
    pub fn enter_adapt_process(&mut self, proc: AdaptProcess, explicit_part_id: Option<&str>) {
        self.brief.inspection=None;
        self.stop_all_playback();
        let resolved_pid = explicit_part_id
            .filter(|id| {
                !id.is_empty()
                    && self
                        .graph
                        .as_ref()
                        .is_some_and(|g| g.part_by_id(id).is_some())
            })
            .map(str::to_string)
            .or_else(|| {
                if !self.selected_part_id.is_empty()
                    && self
                        .graph
                        .as_ref()
                        .is_some_and(|g| g.part_by_id(&self.selected_part_id).is_some())
                {
                    Some(self.selected_part_id.clone())
                } else {
                    None
                }
            })
            .or_else(|| self.find_best_part_for_process(proc))
            .unwrap_or_default();
        if resolved_pid.is_empty() {
            return;
        }
        if self.selected_part_id!=resolved_pid{self.selected_part_id=resolved_pid.clone();self.restore_controls();}
        if let Some(u_id) = self
            .graph
            .as_ref()
            .and_then(|g| g.part_by_id(&resolved_pid))
            .map(|p| p.unit_id.clone())
        {
            self.expanded_unit_id = u_id;
        }
        self.screen = ScreenMode::Workspace;
        self.top_stage = TopStage::Adapt;
        self.adapt_sub_tab = AdaptSubTab::ProcessSim;
        self.adapt_process = proc;
        self.compare_processes = false;
        self.refresh_v3_analyses();

        // Never draw tooling or dispatch a CAD edit for an invalid solid.
        if matches!(proc, AdaptProcess::Cnc | AdaptProcess::Mold) && !self.can_simulate_tooling() {
            self.cancel_in_flight_slice();
            self.cam_distance = 5.8;
            self.cam_pan_x = 0.;
            self.cam_pan_y = 0.;
            self.push_receipt("仅预览 · 检查原模型、改造建议与对比预算");
            return;
        }

        match proc {
            AdaptProcess::Fdm => {
                self.dispatch_fdm_slice_for_active_part();
            }
            AdaptProcess::Mold => {
                self.cancel_in_flight_slice();
                if self.mold.sub_mode == MoldSubMode::DfmMorph {
                    self.cam_yaw = -0.56;
                    self.cam_pitch = 0.38;
                    self.cam_distance = 6.35;
                    self.cam_pan_x = 0.0;
                    self.cam_pan_y = 0.36;
                } else if self.mold.sub_mode==MoldSubMode::Moldflow{
                    self.cam_pitch=0.92;self.cam_yaw= -0.45;self.cam_distance=4.65;
                    self.cam_pan_y=0.28;self.cam_pan_x=0.;
                } else if self.mold.sub_mode == MoldSubMode::CoolingWarpage {
                    self.cam_yaw = -0.56;
                    self.cam_pitch = 0.36;
                    self.cam_distance = 7.25;
                    self.cam_pan_x = 0.0;
                    self.cam_pan_y = 0.44;
                } else {
                    self.cam_yaw = -0.58;
                    self.cam_pitch = 0.34;
                    self.cam_distance = 7.45;
                    self.cam_pan_x = 0.0;
                    self.cam_pan_y = 0.56;
                }
                let lbl = match self.mold.sub_mode {
                    MoldSubMode::DfmMorph => "✓ 已切换开模改模仿真舞台 (倒圆角+拔模+去倒扣)",
                    MoldSubMode::Moldflow => "✓ 已切换注塑充模模流舞台",
                    MoldSubMode::CoolingWarpage => "冷却、翘曲与顶出分析 · 等待引擎",
                    MoldSubMode::Demold => "✓ 已切换注塑倒模专属舞台 (拔模热图+侧滑块)",
                };
                self.push_receipt(lbl);
                if self.mold.sub_mode == MoldSubMode::CoolingWarpage {
                    self.dispatch_mold_v22_mcp_sync();
                }
            }
            AdaptProcess::Cnc => {
                self.cancel_in_flight_slice();
                self.cam_yaw = -0.62;
                self.cam_pitch = 0.32;
                self.cam_distance = 8.15;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.78;
                self.request_cnc_reach();
                self.push_receipt("CNC · 正在复核刀具与刀柄进退路径");
            }
            AdaptProcess::Sla => {
                self.cancel_in_flight_slice();
                match self.sla.printer_arch {
                    SlaPrinterArch::BottomUpMsla => {
                        if self.sla.sub_mode == SlaSubMode::HollowSection {
                            self.cam_yaw = -0.24;
                            self.cam_pitch = 0.25;
                            self.cam_distance = 5.45;
                            self.cam_pan_x = 0.0;
                            self.cam_pan_y = 0.56;
                        } else {
                            self.cam_yaw = -0.52;
                            self.cam_pitch = 0.22;
                            self.cam_distance = 6.95;
                            self.cam_pan_x = 0.0;
                            self.cam_pan_y = 0.56;
                        }
                        self.push_receipt("✓ 已切换桌面倒挂 MSLA 逐层瓦片舞台 (405nm UV)");
                    }
                    SlaPrinterArch::TopDownLaser => {
                        self.cam_yaw = -0.58;
                        self.cam_pitch = 0.34;
                        self.cam_distance = 8.10;
                        self.cam_pan_x = 0.0;
                        self.cam_pan_y = 0.35;
                        self.push_receipt("✓ 已切换工业激光 SLA 振镜逐笔舞台 (355nm)");
                    }
                }
                self.dispatch_sla_slice_for_active_part();
            }
            AdaptProcess::Sls => {
                self.cancel_in_flight_slice();
                self.cam_yaw = -0.58;
                self.cam_pitch = 0.34;
                self.cam_distance = 6.20;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.36;
                self.poll_powder();
                self.push_receipt("SLS/MJF · 按粉材分箱并筛查抽粉通道");
            }
            AdaptProcess::SheetMetal => {
                self.cancel_in_flight_slice();
                self.cam_yaw = -0.54;
                self.cam_pitch = 0.42;
                self.cam_distance = 5.60;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.18;
                self.push_receipt("钣金折弯 · 支持折弯识别、K 因子展开、PEM 压铆与激光 DXF 导出");
            }
            AdaptProcess::VacuumCast => {
                self.cancel_in_flight_slice();
                self.cam_yaw = -0.58;
                self.cam_pitch = 0.36;
                self.cam_distance = 5.80;
                self.cam_pan_x = 0.0;
                self.cam_pan_y = 0.22;
                self.push_receipt("硅胶复模 · 适合 15–150 套小批量试产与多工艺批量交叉对比");
            }
        }
    }
}
