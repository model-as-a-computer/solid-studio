//! Stage toolbar, timeline, review and chat actions.
use super::*;

impl App {
    pub(super) fn canvas_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_adapt_scope_part)).clicked(actions) {
            self.state.set_adapt_scope(AdaptScopeMode::SinglePart);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_adapt_scope_unit)).clicked(actions) {
            self.state.set_adapt_scope(AdaptScopeMode::IndivisibleUnit);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_col_process)).clicked(actions) {
            self.state.set_color_mode(ColorCodeMode::Process);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_col_progress)).clicked(actions) {
            self.state.set_color_mode(ColorCodeMode::Progress);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_col_stress)).clicked(actions) {
            self.state.set_panel(crate::state::brief::Panel::Assets);
            self.state.set_fea_load_kg(self.state.fea_load_kg);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_col_material)).clicked(actions) {
            self.state.set_color_mode(ColorCodeMode::Material);
            dirty = true;
        }
        if self.ui.button(cx,ids!(btn_acol_trace)).clicked(actions){
            self.state.cycle_trade_trace();
            dirty=true;
        }
        if self.ui.button(cx, ids!(btn_acol_process)).clicked(actions) {
            self.state.set_color_mode(ColorCodeMode::Process);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_acol_fea)).clicked(actions) {
            self.state.set_color_mode(ColorCodeMode::StressHeatmap);
            if !self.state.fea_cache.complete {self.state.request_stress();}
            dirty=true;
        }
        if self.ui.button(cx, ids!(btn_acol_heat)).clicked(actions) {
            self.state.set_color_mode(ColorCodeMode::CostHeatmap);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_bcol_role)).clicked(actions) {
            self.state.bead_color_mode = BeadColorMode::Role;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_bcol_speed)).clicked(actions) {
            self.state.bead_color_mode = BeadColorMode::Speed;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_bcol_flow)).clicked(actions) {
            self.state.bead_color_mode = BeadColorMode::Flow;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mold_sub_demold)).clicked(actions) {
            self.state.set_mold_sub_mode(MoldSubMode::Demold);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mold_sub_morph)).clicked(actions) {
            self.state.set_mold_sub_mode(MoldSubMode::DfmMorph);
            dirty = true;
        }
        for (i,id) in [ids!(btn_fill_0),ids!(btn_fill_1),ids!(btn_fill_2),ids!(btn_fill_3)].into_iter().enumerate(){
            if self.ui.button(cx,id).clicked(actions){self.state.select_fill_layout(i);dirty=true;}
        }
        for (field,id) in [(FillField::Arrival,ids!(btn_fill_t)),(FillField::Temperature,ids!(btn_fill_c)),(FillField::Pressure,ids!(btn_fill_p)),
                (FillField::Meetings,ids!(btn_fill_w)),(FillField::VentReview,ids!(btn_fill_v))]{
            if self.ui.button(cx,id).clicked(actions){self.state.set_fill_field(field);dirty=true;}
        }
        if self.ui.button(cx, ids!(btn_mold_sub_flow)).clicked(actions) {
            self.state.set_mold_sub_mode(MoldSubMode::Moldflow);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mold_sub_cool)).clicked(actions) {
            self.state.set_mold_sub_mode(MoldSubMode::CoolingWarpage);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cnc_sub_5ax)).clicked(actions) {
            self.state.stop_all_playback();
            self.state.select_cnc_method(CncVariant::FiveAxisOneSetup);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cnc_sub_3ax)).clicked(actions) {
            self.state.stop_all_playback();
            let method=if self.state.cnc.variant==CncVariant::ThreeAxisRelaxR3{
                CncVariant::ThreeAxisRelaxR3
            }else{CncVariant::ThreeAxisSharp};
            self.state.select_cnc_method(method);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cnc_sub_col)).clicked(actions) {
            self.state.stop_all_playback();
            self.state.check_cnc();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sla_sub_vat)).clicked(actions) {
            self.state.set_sla_sub_mode(SlaSubMode::VatPullUp);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sla_sub_hollow)).clicked(actions) {
            self.state.set_sla_sub_mode(SlaSubMode::HollowSection);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sla_sub_sup)).clicked(actions) {
            self.state.set_sla_sub_mode(SlaSubMode::SupportContacts);
            dirty = true;
        }
        dirty
    }

    pub(super) fn view_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if let Some(plane)=self.state.current_section() {
            for (axis,id) in [(SectionAxis::X,ids!(section_x)),(SectionAxis::Y,ids!(section_y)),(SectionAxis::Z,ids!(section_z))] {
                if self.ui.button(cx,id).clicked(actions) {
                    self.state.move_section(axis,plane.ratio,plane.reverse,true);
                    dirty=true;
                }
            }
            if self.ui.button(cx,ids!(section_flip)).clicked(actions) {
                self.state.move_section(plane.axis,plane.ratio,!plane.reverse,true);
                dirty=true;
            }
            if self.ui.button(cx,ids!(section_close)).clicked(actions) {
                self.state.hide_section();
                dirty=true;
            }
        }
        if self.ui.button(cx, ids!(btn_view_full)).clicked(actions) {
            self.state.set_view_mode(PeelViewMode::Full);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_view_peel)).clicked(actions) {
            self.state.set_view_mode(PeelViewMode::Peel);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_view_interior)).clicked(actions) {
            self.state.set_view_mode(PeelViewMode::Interior);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_view_section)).clicked(actions) {
            self.state.set_view_mode(PeelViewMode::Section);
            dirty = true;
        }
        for (pct, id) in [
            (0.0f32, ids!(btn_peel_0)),
            (0.45, ids!(btn_peel_45)),
            (0.75, ids!(btn_peel_75)),
            (1.00, ids!(btn_peel_100)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.set_peel_factor(pct);
                dirty = true;
            }
        }
        dirty
    }

    pub(super) fn move_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_beads_play)).clicked(actions) {
            self.state.toggle_sim_play();
            dirty = true;
        }
        for (i, id) in crate::ui_dsl::stage::SEGMENTS
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                self.state.move_playing = false;
                self.state.set_active_move_ratio((i as f32 + 1.0) / 8.0);
                dirty = true;
            }
        }
        dirty
    }

    pub(super) fn timeline_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_sim_play)).clicked(actions) {
            self.state.toggle_sim_play();
            dirty = true;
        }
        for (i,(t, id)) in [
            (0.15f32, ids!(btn_sim_p1)),
            (0.42, ids!(btn_sim_p2)),
            (0.72, ids!(btn_sim_p3)),
            (0.95, ids!(btn_sim_p4)),
        ].into_iter().enumerate() {
            if self.ui.button(cx, id).clicked(actions) {
                let t=self.state.active_cooling_cycle().map_or(t,|r|r.midpoint(i));
                self.state.set_sim_phase(t);
                dirty = true;
            }
        }
        for (i, id) in [
            ids!(btn_sim_s1),
            ids!(btn_sim_s2),
            ids!(btn_sim_s3),
            ids!(btn_sim_s4),
            ids!(btn_sim_s5),
            ids!(btn_sim_s6),
        ]
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                self.state.set_sim_phase((i as f32 + 1.0) / 6.0);
                dirty = true;
            }
        }
        dirty
    }

    pub(super) fn review_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_review_sec)).clicked(actions) {
            match self.state.top_stage {
                TopStage::Import => {
                    let is_risky_fea = self
                        .state
                        .graph
                        .as_ref()
                        .is_some_and(|g| g.color_mode == ColorCodeMode::StressHeatmap)
                        && !self.state.fea_cache.all_safe;
                    if is_risky_fea {
                        self.state.strengthen_risky_parts_to_cnc();
                    } else {
                        self.state.focus_small_part();
                    }
                }
                TopStage::Allocate if self.state.review_candidate().is_some()=>self.state.resolve_plan(false),
                TopStage::Allocate | TopStage::Ship => self.state.enter_import_stage(),
                TopStage::Adapt if self.state.adapt_sub_tab!=AdaptSubTab::ProcessSim =>
                    self.state.review_engineering(false),
                TopStage::Adapt if self.state.comparing_processes() ||
                    (!self.state.process_availability().allows(self.state.adapt_process)
                      && !self.state.print_model_only() && !self.state.process_review_enabled()) => {
                    if self.state.study_member().is_some_and(|p|p.is_purchased()) {
                        let id=self.state.selected_part_id.clone();
                        self.state.inspect_hardware(&id);
                    } else { self.state.enter_allocate_stage(); }
                }
                TopStage::Adapt if self.state.print_model_only() && self.state.adapt_process != AdaptProcess::Sls =>
                    self.state.enter_allocate_stage(),
                TopStage::Adapt => match self.state.adapt_process {
                    AdaptProcess::Fdm => { self.state.select_process_tab(AdaptProcess::Mold); }
                    AdaptProcess::Mold => {
                        let next = match self.state.mold.sub_mode {
                            MoldSubMode::CoolingWarpage => MoldSubMode::Demold,
                            MoldSubMode::DfmMorph => MoldSubMode::CoolingWarpage,
                            _ => MoldSubMode::CoolingWarpage,
                        };
                        self.state.set_mold_sub_mode(next);
                    }
                    AdaptProcess::Cnc => { self.state.select_process_tab(AdaptProcess::Sla); }
                    AdaptProcess::Sla => self.state.enter_allocate_stage(),
                    AdaptProcess::Sls => self.state.enter_adapt_sub_tab(AdaptSubTab::WallSizing),
                    AdaptProcess::SheetMetal => { self.state.select_process_tab(AdaptProcess::VacuumCast); }
                    AdaptProcess::VacuumCast => self.state.enter_allocate_stage(),
                },
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_stop)).clicked(actions) {
            self.state.stop_fdm_preview();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_review_cta)).clicked(actions) {
            if self.state.comparing_processes() {
                if self.state.tooling_study_only() {
                    self.state.inspect_print_source();
                } else {
                    self.state.toggle_process_comparison();
                }
                return true;
            }
            if self.state.top_stage == TopStage::Adapt
                && self.state.adapt_sub_tab == AdaptSubTab::ProcessSim
                && !self.state.process_review_enabled()
            {
                return dirty;
            }
            match self.state.top_stage {
                TopStage::Import => self.state.enter_allocate_stage(),
                TopStage::Allocate if self.state.review_candidate().is_some()=>{
                    if !self.panes().1{self.toggle_pane(true);}
                    else if self.state.review_candidate().is_some_and(|(p,_,_)|p.meets_cost_target && p.meets_fos_target){
                        self.state.resolve_plan(true);
                    }else{self.state.push_receipt("方案未通过当前约束 · 详见右侧差异");}
                }
                TopStage::Allocate => self.state.adapt_assigned_part(),
                TopStage::Adapt if self.state.adapt_sub_tab==AdaptSubTab::WallSizing=>self.wall_command(cx,false),
                TopStage::Adapt if self.state.adapt_sub_tab!=AdaptSubTab::ProcessSim =>
                    self.state.review_engineering(true),
                TopStage::Adapt if self.state.print_model_only() => self.state.inspect_print_source(),
                TopStage::Adapt if self.state.adapt_process == AdaptProcess::Fdm => self.state.fdm_review_action(),
                TopStage::Adapt => {
                    if self.state.adapt_process == AdaptProcess::Mold {
                        if self.state.mold.sub_mode == MoldSubMode::CoolingWarpage {
                            self.state.apply_cooling_warpage_optimization();
                        } else {
                            self.state.commit_active_node();
                        }
                    } else if self.state.adapt_process == AdaptProcess::SheetMetal {
                        let pid = self.state.selected_part_id.clone();
                        if let Err(e) = self.state.run_sheet_metal_unfold(&pid, None, None, None, true, true) {
                            self.state.push_receipt(e);
                        }
                    } else if self.state.adapt_process == AdaptProcess::VacuumCast {
                        let pid = self.state.selected_part_id.clone();
                        if let Err(e) = self.state.run_vacuum_casting_analysis(&pid, None, None, true) {
                            self.state.push_receipt(e);
                        }
                    } else {
                        self.state.commit_active_node();
                    }
                }
                TopStage::Ship => self.state.export_atomic_units(),
            }
            dirty = true;
        }
        dirty
    }

    pub(super) fn chat_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        for (idx, id) in [ids!(btn_opt_plan_0), ids!(btn_opt_plan_1), ids!(btn_opt_plan_2)]
            .iter()
            .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                self.state.review_optimizer_plan(idx);
                dirty = true;
            }
        }
        if self.ui.button(cx,ids!(btn_accept_plan)).clicked(actions){self.state.resolve_plan(true);dirty=true;}
        if self.ui.button(cx,ids!(btn_decline_plan)).clicked(actions){self.state.resolve_plan(false);dirty=true;}
        if self.ui.button(cx,ids!(btn_mcp_retry)).clicked(actions){self.state.retry_engine();dirty=true;}
        if self.ui.button(cx, ids!(btn_ai_follow)).clicked(actions) {
            self.state.ai_follow = !self.state.ai_follow;
            self.state.save_ui_prefs_only();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_agent_setup)).clicked(actions) {
            self.open_agent_setup(cx);
            return false;
        }
        if self.ui.button(cx, ids!(btn_codex_mode)).clicked(actions) {
            let mode = self.state.codex_bridge.toggle_mode();
            self.state.agent_profile.set_mode(mode);
            let _ = self.state.agent_profile.save();
            let rt_name = self.state.codex_bridge.active_runtime_name();
            self.state.push_receipt(format!(
                "已切换 {rt_name} 权限为「{}」（新会话生效）",
                mode.badge_label()
            ));
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_ai_stop)).clicked(actions) {
            if let Some(prev) = self.pending_codex_capture.take() {
                cx.cancel_frame_capture(prev.capture_id);
            }
            self.cancel_pending_tool_capture(cx, "interrupted by user");
            self.state.codex_bridge.interrupt();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_codex_approve)).clicked(actions) {
            self.state.codex_bridge.respond_approval(true);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_codex_approve_all)).clicked(actions) {
            self.state.codex_bridge.respond_all_approvals(true);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_codex_deny)).clicked(actions) {
            self.state.codex_bridge.respond_approval(false);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_ai_pick)).clicked(actions) {
            self.toggle_screen_picker(cx);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_ai_screen)).clicked(actions) {
            self.state.codex_bridge.screen_sync = !self.state.codex_bridge.screen_sync;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_clear_picks)).clicked(actions) {
            self.screen_selections.clear();
            dirty = true;
        }
        for (i, (_, _, copy_id, _)) in crate::ui_dsl::conversation::MESSAGES.iter().enumerate() {
            if self.ui.button(cx, *copy_id).clicked(actions) {
                if let Some(&msg_idx) = self.visible_chat_indices.get(i) {
                    if let Some(msg) = self.state.chat.get(msg_idx) {
                        let text = msg.text.clone();
                        match file_menu::copy_text(cx, &text) {
                            Ok(()) => {
                                self.copied_chat_feedback = Some((msg_idx, Cx::monotonic_now()));
                                self.state.push_receipt("✓ 已复制对话文本到剪贴板");
                            }
                            Err(err) => {
                                self.state.push_receipt(err);
                            }
                        }
                        dirty = true;
                    }
                }
            }
        }
        if self.ui.button(cx, ids!(btn_ai_clear)).clicked(actions) {
            if let Some(prev) = self.pending_codex_capture.take() {
                cx.cancel_frame_capture(prev.capture_id);
            }
            self.cancel_pending_tool_capture(cx, "thread reset by user");
            self.screen_selections.clear();
            self.copied_chat_feedback = None;
            self.state.clear_chat();
            dirty = true;
        }
        if self.ui.button(cx,ids!(btn_accept_proposal)).clicked(actions){
            self.state.resolve_prompt(true);dirty=true;
        }
        if self.ui.button(cx,ids!(btn_reject_proposal)).clicked(actions){
            self.state.resolve_prompt(false);dirty=true;
        }
        for (idx, id) in [ids!(btn_chip_0), ids!(btn_chip_1), ids!(btn_chip_2)]
            .iter()
            .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                let (_,prompt)=self.state.stage_shortcuts()[idx];
                self.state.run_quick_action(prompt);
                dirty = true;
            }
        }

        if let Some((submitted, _)) = self.ui.text_input(cx, ids!(ai_input)).returned(actions) {
            if !submitted.trim().is_empty() {
                self.submit_composer_text(cx, &submitted);
                self.ui.text_input(cx, ids!(ai_input)).set_text(cx, "");
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_ai_send)).clicked(actions) {
            let txt = self.ui.text_input(cx, ids!(ai_input)).text();
            if !txt.trim().is_empty() {
                self.submit_composer_text(cx, &txt);
                self.ui.text_input(cx, ids!(ai_input)).set_text(cx, "");
                dirty = true;
            }
        }
        dirty
    }
}
