//! Process settings and engineering tool actions.
use super::*;

impl App {
    pub(super) fn powder_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_sls_mat_gf)).clicked(actions) {
            self.state.set_sls_material_gf(true);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sls_mat_pa12)).clicked(actions) {
            self.state.set_sls_material_gf(false);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sls_nest)).clicked(actions) {
            self.state.toggle_sls_nesting();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sls_laser)).clicked(actions) {
            self.state.toggle_sls_laser();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sls_commit)).clicked(actions)
            && self.state.adapt_process == AdaptProcess::Sls
            && self.state.powder_ready() && self.state.process_review_enabled() {
            self.state.commit_active_node();
            dirty = true;
        }
        dirty
    }

    pub(super) fn wall_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx,ids!(btn_wall_solve)).clicked(actions){self.wall_command(cx,true);dirty=true;}
        for (i,id) in [ids!(btn_wall_case),ids!(btn_wall_axis),ids!(btn_wall_angle),ids!(btn_wall_auto)].into_iter().enumerate(){
            if self.ui.button(cx,id).clicked(actions){self.state.cycle_case(i);dirty=true;}
        }
        for (id,fixed) in [(ids!(btn_wall_fixed),true),(ids!(btn_wall_loaded),false)]{
            if self.ui.button(cx,id).clicked(actions){self.state.pick_wall_face(fixed);dirty=true;}
        }
        for (idx, id) in [
            ids!(btn_wall_opt_0),
            ids!(btn_wall_opt_1),
            ids!(btn_wall_opt_2),
            ids!(btn_wall_opt_3),
            ids!(btn_wall_opt_4),
        ]
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                self.state.select_wall_sizing_option(idx);
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_wall_apply)).clicked(actions) {
            self.wall_command(cx,false);
            dirty = true;
        }
        dirty
    }

    pub(super) fn datum_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_datum_pin_mode)).clicked(actions) {
            self.state.toggle_datum_pin_mode();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_datum_explode)).clicked(actions) {
            self.state.toggle_datum_explode();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_datum_drop_pin)).clicked(actions) {
            let note = self.ui.text_input(cx, ids!(datum_pin_input)).text();
            let pid = self.state.selected_part_id.clone();
            self.state.pin_largest_face(&pid,Some(note.as_str()));
            self.ui.text_input(cx, ids!(datum_pin_input)).set_text(cx, "");
            dirty = true;
        }
        for (id,kind) in [(ids!(pin_note),solid_geometry::Region::Note),(ids!(pin_keep),solid_geometry::Region::Preserve),
            (ids!(pin_avoid),solid_geometry::Region::Avoid),(ids!(pin_grow),solid_geometry::Region::Grow),
            (ids!(pin_freeze),solid_geometry::Region::Interface)] {
            if self.ui.button(cx,id).clicked(actions){
                let val=self.ui.text_input(cx,ids!(pin_radius)).text();
                let radius=if val.trim().is_empty(){Some(2.)}else{val.trim().parse::<f32>().ok()};
                if let Some(r)=radius.filter(|r|(0.01..=10000.).contains(r)){
                    self.state.spatial_radius_mm=r;
                    self.state.select_brush(kind);
                }else{self.state.push_receipt("半径必须为 0.01 至 10000 mm");}
                dirty=true;
            }
        }
        if self.ui.button(cx,ids!(pin_apply)).clicked(actions){
            let val=self.ui.text_input(cx,ids!(pin_delta)).text();
            match self.state.apply_pin_offset(&val){
                Ok(msg)=>self.state.push_receipt(msg),
                Err(e)=>self.state.push_receipt(format!("未修改 · {e}")),
            }
            dirty=true;
        }
        if self.ui.button(cx,ids!(btn_allowance)).clicked(actions){
            match self.state.toggle_allowance(){
                Ok(msg)=>self.state.push_receipt(msg),
                Err(e)=>self.state.push_receipt(format!("未修改 · {e}")),
            }
            dirty=true;
        }
        dirty
    }

    pub(super) fn fit_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        use crate::v3_engine::FitDisplay;
        for (id,view) in [(ids!(btn_fit_nominal),FitDisplay::Nominal),(ids!(btn_fit_predicted),FitDisplay::Predicted),(ids!(btn_fit_5x),FitDisplay::Magnified)]{
            if self.ui.button(cx,id).clicked(actions){
                self.state.set_fit_display(view);
                dirty=true;
            }
        }
        if self.ui.button(cx,ids!(btn_fit_apply)).clicked(actions){
            if let Err(reason)=self.state.apply_fit_plan(){self.state.push_receipt(reason);}
            dirty=true;
        }
        if self.ui.button(cx, ids!(btn_fit_fix)).clicked(actions) {
            self.state.fix_fit_interference_and_rerun();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fit_try_snap)).clicked(actions) {
            self.state.trigger_try_snap();
            dirty = true;
        }
        for (id,delta) in [(ids!(btn_fit_previous),-1),(ids!(btn_fit_next),1)]{
            if self.ui.button(cx,id).clicked(actions){
                self.state.change_joint(delta);
                dirty=true;
            }
        }
        if self.ui.button(cx, ids!(btn_fit_try_sweep)).clicked(actions) {
            if self.state.physical_fit.try_sweep_active {
                self.state.scrub_fit(self.state.physical_fit.phase_t);
            }else{self.state.trigger_try_sweep();}
            dirty = true;
        }
        dirty
    }

    pub(super) fn fdm_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_fdm_alternative)).clicked(actions) {
            if let Some(id) = self.state.fdm_alternative().map(|p| p.part_id.clone()) {
                self.state.select_part_in_adapt(&id);
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_fdm_fa)).clicked(actions) {
            self.state.select_fdm_variant(FdmVariant::StrengthPetgCf);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_fb)).clicked(actions) {
            self.state.select_fdm_variant(FdmVariant::FastDraftPla);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_fc)).clicked(actions) {
            self.state.select_fdm_variant(FdmVariant::FineDetail);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_noz_04)).clicked(actions) {
            self.state.set_fdm_nozzle(0.4);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_noz_06)).clicked(actions) {
            self.state.set_fdm_nozzle(0.6);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_fil_petg)).clicked(actions) {
            self.state.set_fdm_filament(FdmFilament::PetgCf);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_fil_pla)).clicked(actions) {
            self.state.set_fdm_filament(FdmFilament::PlaPlus);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_infill_20)).clicked(actions) {
            self.state.reslice_active_node(20.0, "gyroid");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_infill_30)).clicked(actions) {
            self.state.reslice_active_node(30.0, "gyroid");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_grid)).clicked(actions) {
            let pct = self.state.slice_params.infill_pct;
            self.state.reslice_active_node(pct, "grid");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_sup)).clicked(actions) {
            self.state.toggle_fdm_support();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_tree_sup)).clicked(actions) {
            self.state.toggle_fdm_tree_support();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_auto_orient)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.auto_orient_fdm_part(
                &pid,
                solid_geometry::additive_prep::FdmOrientGoal::MinSupport,
                true,
            ) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fdm_auto_nest)).clicked(actions) {
            if let Err(e) = self
                .state
                .nest_fdm_assembly_plates(&[], [256.0; 3], 5.0, None, None)
            {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_flay_outer)).clicked(actions) {
            self.state.fdm_layers.show_outer_wall = !self.state.fdm_layers.show_outer_wall;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_flay_inner)).clicked(actions) {
            self.state.fdm_layers.show_inner_wall = !self.state.fdm_layers.show_inner_wall;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_flay_infill)).clicked(actions) {
            self.state.fdm_layers.show_infill = !self.state.fdm_layers.show_infill;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_flay_sup)).clicked(actions) {
            self.state.fdm_layers.show_supports = !self.state.fdm_layers.show_supports;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_flay_travel)).clicked(actions) {
            self.state.fdm_layers.show_travel = !self.state.fdm_layers.show_travel;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_flay_ghost)).clicked(actions) {
            self.state.fdm_layers.show_ghost = !self.state.fdm_layers.show_ghost;
            dirty = true;
        }
        dirty
    }

    pub(super) fn mold_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_mat_prev)).clicked(actions) {
            self.state.step_mold_material(-1);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mat_next)).clicked(actions) {
            self.state.step_mold_material(1);
            dirty = true;
        }
        for (mid, id) in [
            ("pc_abs", ids!(btn_mat_pcabs)),
            ("abs_pa757", ids!(btn_mat_abs)),
            ("pa66_gf30", ids!(btn_mat_pa66gf)),
            ("pc_2407", ids!(btn_mat_pc)),
            ("pom_500p", ids!(btn_mat_pom)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.set_mold_material(mid);
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_cool_conformal)).clicked(actions) {
            self.state.set_mold_cooling_type(CoolingChannelKind::Conformal);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cool_straight)).clicked(actions) {
            self.state.set_mold_cooling_type(CoolingChannelKind::StraightDrilled);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_warp_1x)).clicked(actions) {
            self.state.set_mold_warpage_scale(WarpageDisplayMode::Actual1x);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_warp_5x)).clicked(actions) {
            self.state.set_mold_warpage_scale(WarpageDisplayMode::Amplified5x);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_warp_comp)).clicked(actions) {
            self.state.set_mold_warpage_scale(WarpageDisplayMode::Compensated);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cool_fix_pins)).clicked(actions) {
            self.state.fix_ejector_pin_whitening();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cl_pipes)).clicked(actions) {
            self.state.mold.show_cooling_channels = !self.state.mold.show_cooling_channels;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cl_heat)).clicked(actions) {
            self.state.mold.show_warpage_heatmap = !self.state.mold.show_warpage_heatmap;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cl_ghost)).clicked(actions) {
            self.state.mold.show_warpage_ghost = !self.state.mold.show_warpage_ghost;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cl_pins)).clicked(actions) {
            self.state.mold.show_ejector_stress = !self.state.mold.show_ejector_stress;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cl_housing)).clicked(actions) {
            self.state.mold.show_cavity_core = !self.state.mold.show_cavity_core;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mold_ma)).clicked(actions) {
            self.state.stop_all_playback();
            self.state.select_mold_method(MoldVariant::WithSliders);
            self.state.push_receipt("M-A · 双滑块方案示意，侧抽芯需求需复测");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mold_mb)).clicked(actions) {
            self.state.stop_all_playback();
            self.state.select_mold_method(MoldVariant::PassThrough);
            self.state.push_receipt("M-B · 请在改模仿真复测插穿，不自动取消侧抽芯");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mold_mc)).clicked(actions) {
            self.state.stop_all_playback();
            self.state.select_mold_method(MoldVariant::Lifter);
            self.state.push_receipt("M-C · 阶梯分型与斜顶方案示意");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_steel_alu)).clicked(actions) {
            self.state.set_tooling(MoldSteel::Alu7075,self.state.mold.cavities);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_steel_p20)).clicked(actions) {
            self.state.set_tooling(MoldSteel::P20,self.state.mold.cavities);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_steel_718h)).clicked(actions) {
            self.state.set_tooling(MoldSteel::Steel718H,self.state.mold.cavities);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cav_1)).clicked(actions) {
            self.state.set_tooling(self.state.mold.steel,1);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cav_2)).clicked(actions) {
            self.state.set_tooling(self.state.mold.steel,2);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mlay_cav)).clicked(actions) {
            self.state.mold.show_cavity_core = !self.state.mold.show_cavity_core;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mlay_parting)).clicked(actions) {
            self.state.mold.show_parting_line = !self.state.mold.show_parting_line;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mlay_sliders)).clicked(actions) {
            self.state.mold.show_sliders = !self.state.mold.show_sliders;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mlay_ejectors)).clicked(actions) {
            self.state.mold.show_ejectors = !self.state.mold.show_ejectors;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mlay_draft)).clicked(actions) {
            self.state.mold.show_draft_heatmap = !self.state.mold.show_draft_heatmap;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_morph_fillet)).clicked(actions) {
            self.state.toggle_morph(0);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_morph_draft)).clicked(actions) {
            self.state.toggle_morph(1);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_morph_pass)).clicked(actions) {
            self.state.toggle_morph(2);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_morph_shell)).clicked(actions) {
            self.state.toggle_morph(3);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_morph_ghost)).clicked(actions) {
            self.state.mold.show_orig_ghost = !self.state.mold.show_orig_ghost;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mold_dfm_audit)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.run_mold_dfm_audit(&pid, None, 1.0) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_mold_add_ribs)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.add_mold_ribs(&pid, 2, None, None) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        dirty
    }

    pub(super) fn cnc_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_cnc_ca)).clicked(actions) {
            self.state.stop_all_playback();
            self.state.select_cnc_method(CncVariant::FiveAxisOneSetup);
            self.state.push_receipt("✓ CNC 方案切至 C-A (5 轴联动一次成型)");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cnc_cb)).clicked(actions) {
            self.state.stop_all_playback();
            self.state.select_cnc_method(CncVariant::ThreeAxisRelaxR3);
            self.state.push_receipt("✓ CNC 方案切至 C-B (3 轴 2 次装夹 + 扩角 R3.0 ★)");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cnc_cc)).clicked(actions) {
            self.state.stop_all_playback();
            self.state.select_cnc_method(CncVariant::ThreeAxisSharp);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cnc_feature)).clicked(actions) {
            self.state.cnc.locate_feature();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_clay_trunnion)).clicked(actions) {
            self.state.cnc.show_trunnion = !self.state.cnc.show_trunnion;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_clay_billet)).clicked(actions) {
            self.state.cnc.show_billet_ghost = !self.state.cnc.show_billet_ghost;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_clay_tp)).clicked(actions) {
            self.state.cnc.show_toolpath = !self.state.cnc.show_toolpath;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_clay_coolant)).clicked(actions) {
            self.state.cnc.show_coolant = !self.state.cnc.show_coolant;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_clay_sharp)).clicked(actions) {
            self.state.cnc.show_sharp_corners = !self.state.cnc.show_sharp_corners;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cnc_afr)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.run_cnc_afr(&pid, None, 6.0) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_cnc_gcode)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.run_cnc_gcode(&pid, None, None, None, None) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        dirty
    }

    pub(super) fn sla_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        if self.ui.button(cx, ids!(btn_sla_arch_msla)).clicked(actions) {
            self.state.set_sla_printer_arch(SlaPrinterArch::BottomUpMsla);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sla_arch_laser)).clicked(actions) {
            self.state.set_sla_printer_arch(SlaPrinterArch::TopDownLaser);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sla_sa)).clicked(actions)
            && self.state.process_availability().allows_sla(SlaVariant::Tilt35Hollow) {
            self.state.set_sla_variant(SlaVariant::Tilt35Hollow);
            self.state.push_receipt("✓ SLA 方案切至 S-A (35° 倾斜 + 抽壳)");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sla_sb)).clicked(actions)
            && self.state.process_availability().allows_sla(SlaVariant::Tilt45Cosmetic) {
            self.state.set_sla_variant(SlaVariant::Tilt45Cosmetic);
            self.state.push_receipt("✓ SLA 方案切至 S-B (45° 倾斜)");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sla_sc)).clicked(actions)
            && self.state.process_availability().allows_sla(SlaVariant::Flat0Solid) {
            self.state.set_sla_variant(SlaVariant::Flat0Solid);
            self.state.push_receipt("✓ SLA 方案切至 S-C (0° 贴底实心 · 高剥离面积对比)");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sla_jump_peak)).clicked(actions) {
            self.state.jump_sla_to_peak_peel_layer();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_slay_plat)).clicked(actions) {
            self.state.sla.show_platform = !self.state.sla.show_platform;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_slay_vat)).clicked(actions) {
            self.state.sla.show_resin_vat = !self.state.sla.show_resin_vat;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_slay_sup)).clicked(actions) {
            self.state.sla.show_supports = !self.state.sla.show_supports;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_slay_drain)).clicked(actions) {
            self.state.toggle_sla_drain_holes();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_slay_hollow)).clicked(actions) {
            self.state.toggle_sla_hollow();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_slay_honey)).clicked(actions) {
            self.state.toggle_sla_lattice();
            dirty = true;
        }
        dirty
    }

    pub(super) fn sheet_metal_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        use solid_geometry::sheet_metal::SheetMaterial;
        let mut dirty = false;
        for (mat, id) in [
            (SheetMaterial::Al5052H32, ids!(btn_sm_al5052)),
            (SheetMaterial::Al6061T6, ids!(btn_sm_al6061)),
            (SheetMaterial::Spcc, ids!(btn_sm_spcc)),
            (SheetMaterial::Sus304, ids!(btn_sm_sus304)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.phase4.sheet_material = mat;
                dirty = true;
            }
        }
        for (t, id) in [
            (1.0_f32, ids!(btn_sm_t10)),
            (1.5_f32, ids!(btn_sm_t15)),
            (2.0_f32, ids!(btn_sm_t20)),
            (3.0_f32, ids!(btn_sm_t30)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.phase4.sheet_thickness_mm = Some(t);
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_sm_unfold)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.run_sheet_metal_unfold(&pid, None, None, None, false, false) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sm_export_dxf)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.run_sheet_metal_unfold(&pid, None, None, None, true, false) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sm_make_bracket)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            let t = self.state.phase4.sheet_thickness_mm.unwrap_or(2.0);
            if let Err(e) = self.state.convert_part_to_bent_sheet_metal(&pid, None, t, 16.0, true, true) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_sm_assign)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.run_sheet_metal_unfold(&pid, None, None, None, true, true) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        dirty
    }

    pub(super) fn vacuum_cast_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        use solid_geometry::vacuum_casting::VacuumResin;
        let mut dirty = false;
        for (res, id) in [
            (VacuumResin::PuAbs8400, ids!(btn_vc_abs)),
            (VacuumResin::PuPcClear, ids!(btn_vc_pc)),
            (VacuumResin::PuPaTough, ids!(btn_vc_pa)),
            (VacuumResin::PuElastomer60A, ids!(btn_vc_60a)),
            (VacuumResin::PuFlameV0, ids!(btn_vc_v0)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.phase4.vacuum_resin = res;
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_vc_analyze)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.run_vacuum_casting_analysis(&pid, None, None, false) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_vc_assign)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Err(e) = self.state.run_vacuum_casting_analysis(&pid, None, None, true) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        dirty
    }
}
