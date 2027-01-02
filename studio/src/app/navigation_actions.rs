//! Viewport gestures, project intake, import and allocation actions.
use super::*;

impl App {
    pub(super) fn pick_unit(&mut self, cx: &mut Cx, uid: &str) {
        let Some(g) = &self.state.graph else { return };
        let Some(index) = g.units.iter().position(|u| u.unit_id == uid) else { return };
        self.state.unit_page = index / crate::ui_dsl::intake::UNITS.len();
        self.state.select_manufacturing_unit(uid);
        self.ui.view(cx, ids!(wb_import)).set_scroll_pos(cx, dvec2(0., 0.));
    }

    pub(super) fn viewport_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        for action in actions {
            if let Some(wa) = action.as_widget_action() {
                match wa.cast::<Viewport3DAction>() {
                    Viewport3DAction::CameraView(view) => {
                        if self.surface.is_some() { self.dismiss_surface(cx); }
                        self.state.change_camera(view);
                        dirty = true;
                    }
                    Viewport3DAction::CameraChanged {
                        yaw,
                        pitch,
                        distance,
                        pan_x,
                        pan_y,
                    } => {
                        self.state.cam_yaw = yaw;
                        self.state.cam_pitch = pitch;
                        self.state.cam_distance = distance;
                        self.state.cam_pan_x = pan_x;
                        self.state.cam_pan_y = pan_y;
                        if self.surface.is_some(){self.dismiss_surface(cx);dirty=true;}
                    }
                    Viewport3DAction::SubsystemBox(ids) => {
                        if self.state.subsystem_selecting() {
                            self.state.sub_editor.selected.extend(ids);
                            self.state.sub_editor.reset_selection_feedback();
                            dirty = true;
                        }
                    }
                    Viewport3DAction::PartClicked {
                        part_id,
                        double_click,
                        surface_mm,
                    } => {
                        if self.surface.is_some(){self.dismiss_surface(cx);}
                        if self.state.subsystem_selecting() {
                            self.state.toggle_sub_part(part_id);
                        } else if self.state.top_stage == TopStage::Import
                            && self.state.phase8.ruler_pick_mode
                            && !double_click
                        {
                            let _ = self.state.record_ruler_pick(&part_id, surface_mm);
                        } else if self.state.top_stage == TopStage::Adapt
                            && self.state.adapt_scope == AdaptScopeMode::IndivisibleUnit
                        {
                            if double_click {
                                self.state.drill_into_single_part_from_group(&part_id);
                            } else {
                                self.state.select_part_in_adapt(&part_id);
                            }
                        } else if double_click
                            && matches!(self.state.top_stage, TopStage::Import | TopStage::Allocate)
                        {
                            self.state.drill_part(&part_id);
                        } else if double_click {
                            self.state.open_part_process(&part_id,None);
                        } else if matches!(self.state.top_stage, TopStage::Import | TopStage::Allocate)
                            && self.state.brief.view.level > 0
                            && !self.state.context().ids.contains(&part_id)
                        {
                            self.state.switch_zoom_anchor(&part_id);
                        } else {
                            self.state.select_part(&part_id);
                            if self.state.top_stage==TopStage::Import && !double_click{
                                if let Some(point)=surface_mm{self.preview_surface(cx,part_id,point);}
                            }
                        }
                        dirty = true;
                    }
                    Viewport3DAction::BeadLayerChanged { layer } => {
                        if self.state.top_stage==TopStage::Adapt {
                            self.state.set_active_layer(layer);
                            dirty = true;
                        }
                    }
                    Viewport3DAction::SlaLayerChanged { t } => {
                        self.state.set_sla_layer_phase(t);
                        dirty = true;
                    }
                    Viewport3DAction::SnapFrame(phase)=>{
                        self.state.scrub_snap(phase);
                        dirty=true;
                    }
                    Viewport3DAction::MotionFrame(phase)=>{
                        self.state.scrub_fit(phase);
                        dirty=true;
                    }
                    Viewport3DAction::WallPicked{part,hit}=>{
                        if part==self.state.selected_part_id {
                            if let Some((i,p))=hit{self.state.wall_hit(i,p);}
                            else{self.state.push_receipt("请点选原实体的面");}
                            dirty=true;
                        }
                    }
                    Viewport3DAction::GateMoved{key,gate,hit,finished}=>{
                        self.state.move_fill_gate(&key,gate,hit,finished);
                        dirty=true;
                    }
                    Viewport3DAction::SpatialPinDropped { part_id, world_pos } => {
                        let target=if self.state.top_stage==TopStage::Import{ids!(zone_note)}else{ids!(datum_pin_input)};
                        let note_raw = self.ui.text_input(cx,target).text();
                        let custom = if note_raw.trim().is_empty() {
                            None
                        } else {
                            Some(note_raw.as_str())
                        };
                        self.state.drop_spatial_comment_pin(&part_id, world_pos, custom);
                        if custom.is_some() {
                            self.ui.text_input(cx,target).set_text(cx, "");
                        }
                        dirty = true;
                    }
                    Viewport3DAction::None => {}
                }
                if let SectionAction::Move(value,finished)=wa.cast::<SectionAction>() {
                    if let Some(plane)=self.state.current_section(){
                        self.state.move_section(plane.axis,value,plane.reverse,finished);
                        dirty=true;
                    }
                }
                match wa.cast::<TcoChartAction>(){
                    TcoChartAction::BatchSelected(qty)=>{self.state.set_global_batch(qty);dirty=true;}
                    TcoChartAction::MixSelected(axis,idx)=>{self.state.explore_mix(axis,Some(idx));dirty=true;}
                    _=>{}
                }
            }
        }
        dirty
    }

    pub(super) fn hub_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        let search = self.ui.text_input(cx, ids!(hub_project_search));
        if let Some(query) = search.changed(actions) {
            self.state.hub_projects.search(&query);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_hub_clear_search)).clicked(actions) {
            search.set_text(cx, "");
            self.state.hub_projects.search("");
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_hub_refresh)).clicked(actions) {
            self.state.refresh_hub_discovery();
            dirty = true;
        }
        for (id, forward) in [(ids!(btn_hub_prev), false), (ids!(btn_hub_next), true)] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.hub_projects.advance(forward);
                dirty = true;
            }
        }
        if self.ui.button(cx,ids!(btn_hub_units)).clicked(actions){
            self.state.ask_stl_units=!self.state.ask_stl_units;
            self.state.hub_status="STL 未标注源单位。默认按毫米载入，尺寸异常时自动询问。".into();
            self.state.hub_status_is_err=false;
            dirty=true;
        }
        if self.ui.button(cx, ids!(btn_hub_load)).clicked(actions) {
            let raw = self.ui.text_input(cx, ids!(hub_cad_input)).text();
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                self.state.hub_status =
                    "请输入本地 .urdf / .stl / .step / .3mf / .solidproj 路径，或点击「浏览文件...」选择模型。".to_string();
                self.state.hub_status_is_err = true;
            } else {
                let norm = normalize_user_path(trimmed);
                match self.state.load_cad_path(&norm) {
                    Ok(()) => self.ui.text_input(cx, ids!(hub_cad_input)).set_text(cx, ""),
                    Err(e) => {
                        self.state.hub_status = format!("载入失败：{e}");
                        self.state.hub_status_is_err = true;
                    }
                }
            }
            dirty = true;
        }
        if let Some((submitted, _)) = self
            .ui
            .text_input(cx, ids!(hub_cad_input))
            .returned(actions)
        {
            let trimmed = submitted.trim();
            if !trimmed.is_empty() {
                let norm = normalize_user_path(trimmed);
                match self.state.load_cad_path(&norm) {
                    Ok(()) => self.ui.text_input(cx, ids!(hub_cad_input)).set_text(cx, ""),
                    Err(e) => {
                        self.state.hub_status = format!("载入失败：{e}");
                        self.state.hub_status_is_err = true;
                    }
                }
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_hub_browse)).clicked(actions) {
            self.choose_model(cx,false);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_hub_new_proj)).clicked(actions) {
            let typed = self.ui.text_input(cx, ids!(hub_cad_input)).text();
            let hint_pb = if !typed.trim().is_empty() {
                Some(normalize_user_path(&typed))
            } else {
                None
            };
            match self.state.create_new_project_from_source(hint_pb.as_deref()) {
                Ok(_) => self.ui.text_input(cx, ids!(hub_cad_input)).set_text(cx, ""),
                Err(e) => {
                    self.state.hub_status = format!("新建工程失败：{e}");
                    self.state.hub_status_is_err = true;
                }
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_hub_browse_proj)).clicked(actions) {
            self.choose_model(cx,true);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_hub_synthetic)).clicked(actions) {
            self.state.generate_and_load_synthetic_sample();
            dirty = true;
        }
        for (i, id) in crate::ui_dsl::hub::CAD
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                if let Some(p) = self.state.discovered_cad_files.get(i).cloned() {
                    if let Err(e) = self.state.load_cad_path(&p) {
                        self.state.hub_status = format!("载入失败：{e}");
                        self.state.hub_status_is_err = true;
                    }
                    dirty = true;
                }
            }
        }
        for (i, id) in crate::ui_dsl::hub::PROJECTS
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                self.state.load_discovered_project(i);
                dirty = true;
            }
        }
        dirty
    }

    pub(super) fn import_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        if self.recovery_actions(cx, actions) {
            return true;
        }
        let mut dirty = false;
        use crate::state::subsystems::Action as Sub;
        if self.ui.button(cx,ids!(sub_toggle)).clicked(actions) {
            self.state.sub_editor.open=!self.state.sub_editor.open;
            self.last_unit_click_id.clear();
            self.ui.view(cx,ids!(wb_import)).set_scroll_pos(cx,dvec2(0.,0.));
            if self.state.sub_editor.open {
                self.state.sub_editor.tab = crate::state::subsystems::EditorTab::Overview;
                self.state.sub_editor.reset_selection_feedback();
                self.ui.text_input(cx,ids!(sub_name)).set_text(cx,"");
                self.ui.text_input(cx,ids!(sub_path)).set_text(cx,"");
                self.state.part_show_all_units=true;
                self.state.part_page=0;
            }
            dirty=true;
        }
        if self.state.subsystem_selecting() {
            use crate::state::subsystems::EditorTab;
            if self.ui.button(cx,ids!(sub_group)).clicked(actions) {
                self.open_documents(cx, DocumentMode::Group);
                return true;
            }
            if self.ui.button(cx, ids!(sub_whole)).clicked(actions) {
                if let Some(uid) = self.state.selection_unit().map(|u| u.unit_id.clone()) {
                    self.pick_unit(cx, &uid);
                    dirty = true;
                }
            }
            if self.ui.button(cx, ids!(sub_stop)).clicked(actions) {
                self.state.cancel_async_job();
                dirty = true;
            }
            if self.ui.button(cx, ids!(sub_browse)).clicked(actions) {
                self.state.sub_editor.browse_parts = !self.state.sub_editor.browse_parts;
                dirty = true;
            }
            if self.ui.button(cx, ids!(sub_failures)).clicked(actions) {
                self.state.sub_editor.show_failures = !self.state.sub_editor.show_failures;
                dirty = true;
            }
            for id in [ids!(sub_path), ids!(sub_name)] {
                if self.ui.text_input(cx, id).changed(actions).is_some() {
                    dirty = true;
                }
            }
            for (tid, tab) in [
                (ids!(sub_tab_members), EditorTab::Members),
                (ids!(sub_tab_versions), EditorTab::Versions),
                (ids!(sub_tab_analyze), EditorTab::Analyze),
            ] {
                if self.ui.button(cx, tid).clicked(actions) {
                    self.state.sub_editor.tab = if self.state.sub_editor.tab == tab { EditorTab::Overview } else { tab };
                    dirty = true;
                }
            }
            self.state.clamp_subsystem_editor();
            let buttons = crate::ui_dsl::intake::TREE;
            if self.ui.button(cx, ids!(sub_route_next)).clicked(actions) {
                let n = self.state.subsystems.route_count().max(1);
                self.state.sub_editor.route = (self.state.sub_editor.route + 1) % n;
                dirty = true;
            }
            if self.ui.button(cx, ids!(sub_fold)).clicked(actions) {
                let nodes = self.state.subsystems.nodes();
                let idx = self.state.sub_editor.node.min(nodes.len().saturating_sub(1));
                let path = nodes[idx].clone();
                if !path.is_empty() {
                    if !self.state.sub_editor.folded.remove(&path) {
                        self.state.sub_editor.folded.insert(path);
                    }
                    dirty = true;
                }
            }
            if let Some(g) = self.state.graph.as_ref() {
                let rows = self.state.subsystems.rows(g, &self.state.sub_editor);
                let pages = rows.len().div_ceil(buttons.len()).max(1);
                self.state.sub_editor.page = self.state.sub_editor.page.min(pages - 1);
                if self.ui.button(cx, ids!(sub_page)).clicked(actions) {
                    self.state.sub_editor.page = (self.state.sub_editor.page + 1) % pages;
                    dirty = true;
                }
                for (j, id) in buttons.iter().enumerate() {
                    if self.ui.button(cx, *id).clicked(actions) {
                        let page = self.state.sub_editor.page;
                        if let Some(&(idx, _)) = rows.get(page * buttons.len() + j) {
                            self.state.sub_editor.node = idx;
                            let path = self.state.subsystems.nodes()[idx].clone();
                            self.ui.text_input(cx, ids!(sub_path)).set_text(cx, &path);
                            let res = self.state.subsystem_action(Sub::Select, &path);
                            self.state.sub_editor.message = res.unwrap_or_else(|err| err);
                            dirty = true;
                        }
                        break;
                    }
                }
            }
            for (button, forward) in [(ids!(sub_vprev), false), (ids!(sub_vnext), true)] {
                if self.ui.button(cx, button).clicked(actions) {
                    let n = self.state.subsystems.count().max(1);
                    let cur = self.state.sub_editor.version.min(n - 1);
                    self.state.sub_editor.version = (cur + if forward { 1 } else { n - 1 }) % n;
                    self.state.sub_editor.message.clear();
                    dirty = true;
                }
            }
            for (button, kind) in crate::ui_dsl::intake::ROUTE_BUTTONS.into_iter().zip(crate::state::brief::PROCESSES) {
                if self.ui.button(cx, button).clicked(actions) {
                    let e = &mut self.state.sub_editor;
                    e.process = (e.process != Some(kind)).then_some(kind);
                    e.message.clear();
                    dirty = true;
                }
            }
            for (id, kind) in [
                (ids!(sub_move), Sub::Move),
                (ids!(sub_release), Sub::Release),
                (ids!(sub_save), Sub::Save),
                (ids!(sub_switch), Sub::Switch),
                (ids!(sub_new), Sub::New),
                (ids!(sub_compare), Sub::Compare),
                (ids!(sub_clear), Sub::Clear),
                (ids!(sub_study), Sub::Study),
                (ids!(sub_export), Sub::Export),
                (ids!(sub_factory), Sub::Factory),
                (ids!(sub_suggest), Sub::Suggest),
                (ids!(sub_accept), Sub::Accept),
                (ids!(sub_route_save), Sub::SaveRoute),
                (ids!(sub_apply), Sub::ApplyRoute),
                (ids!(sub_diff), Sub::DiffRoute),
                (ids!(sub_repair), Sub::Repair),
                (ids!(sub_assign), Sub::Assign),
                (ids!(sub_filter), Sub::Filter),
            ] {
                if self.ui.button(cx, id).clicked(actions) {
                    if kind == Sub::Accept {
                        if let Some((path, _)) = &self.state.sub_editor.proposal {
                            self.ui.text_input(cx, ids!(sub_path)).set_text(cx, path);
                            self.state.sub_editor.tab = EditorTab::Members;
                        }
                    }
                    let field = if matches!(kind, Sub::Save | Sub::SaveRoute) {
                        ids!(sub_name)
                    } else {
                        ids!(sub_path)
                    };
                    let text = self.ui.text_input(cx, field).text();
                    let result = self.state.subsystem_action(kind, &text);
                    if result.is_ok()
                        && matches!(kind, Sub::New | Sub::Switch | Sub::Save | Sub::SaveRoute)
                    {
                        self.ui.text_input(cx, ids!(sub_name)).set_text(cx, "");
                        if matches!(kind, Sub::New | Sub::Switch) {
                            self.ui.text_input(cx, ids!(sub_path)).set_text(cx, "");
                        }
                    }
                    self.state.sub_editor.message = result.unwrap_or_else(|err| err);
                    dirty = true;
                }
            }
        }
        if self.ui.button(cx, ids!(btn_wb_lock)).clicked(actions) {
            if let Some(u) = self.state.import_lock_target() {
                if self.state.subsystem_selecting() {
                    let uid = u.unit_id.clone();
                    self.state.select_unit(&uid);
                }
                self.state.toggle_active_unit_lock();
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_repair_current)).clicked(actions) {
            let id = self.state.selected_part_id.clone();
            if let Err(e) = self.state.start_precision_async(None, Some(&id)) {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_repair_list)).clicked(actions) {
            self.state.show_repair_errors = !self.state.show_repair_errors;
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_repair_marks)).clicked(actions) {
            if let Err(e) = self.state.toggle_repair_markers() {
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_check_repair_kernel)).clicked(actions) {
            if let Err(e) = self.state.check_repair_kernel_async() {
                self.state.last_dcad_summary = e.clone();
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_repair_solids)).clicked(actions)
            || self.ui.button(cx, ids!(btn_goals_repair_solids)).clicked(actions)
        {
            if let Err(e) = self.state.start_repair_all_async() {
                self.state.last_dcad_summary = e.clone();
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        let selected = self.ui.button(cx, ids!(btn_rebuild_selected)).clicked(actions);
        if selected || self.ui.button(cx, ids!(btn_rebuild_sheets)).clicked(actions) {
            let input = self.ui.text_input(cx, ids!(sheet_repair_mm));
            let max = 2.0 * solid_geometry::repair::DEFAULT_PRECISION_MM;
            let part = selected.then(|| self.state.selected_part_id.clone());
            let result = match input.text().trim().parse::<f64>() {
                Ok(t) if t > 0. && t <= max => self.state.start_precision_async(Some(t), part.as_deref()),
                _ => Err(format!("请输入大于 0 且不超过 {max} mm 的薄片厚度")),
            };
            if let Err(e) = result {
                self.state.last_dcad_summary = e.clone();
                self.state.push_receipt(e);
            } else {
                input.set_text(cx, "");
            }
            dirty = true;
        }
        for (button,alloc,next) in [
            (ids!(unit_prev),false,false),(ids!(unit_next),false,true),
            (ids!(alloc_prev),true,false),(ids!(alloc_next),true,true)
        ]{
            if self.ui.button(cx,button).clicked(actions){
                let page=if alloc{&mut self.state.allocation_page}else{&mut self.state.unit_page};
                *page=if next{page.saturating_add(1)}else{page.saturating_sub(1)};
                dirty=true;
            }
        }
        for (i, id) in crate::ui_dsl::intake::UNITS
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                let uid_opt=self.import_ids.get(i).cloned();
                if let Some(uid) = uid_opt {
                    if self.state.subsystem_selecting() {
                        self.pick_unit(cx, &uid);
                        dirty = true;
                        continue;
                    }
                    let hero_part = self.state.hero_part_for_unit(&uid);
                    let now = Cx::monotonic_now();
                    let is_dbl = uid == self.last_unit_click_id
                        && (now - self.last_unit_click_time) < 0.60;
                    if is_dbl {
                        self.last_unit_click_time = 0.0;
                        self.last_unit_click_id.clear();
                        if let Some((pid, proc)) = hero_part {
                            self.state.enter_adapt_process(
                                AdaptProcess::from_process_kind(proc),
                                Some(&pid),
                            );
                        }
                    } else {
                        self.last_unit_click_id = uid.clone();
                        self.last_unit_click_time = now;
                        self.state.select_unit(&uid);
                    }
                    dirty = true;
                }
            }
        }
        if let Some(txt) = self.ui.text_input(cx, ids!(part_filter_input)).changed(actions) {
            self.state.set_part_filter_query(&txt);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_parts_scope)).clicked(actions) {
            self.state.toggle_part_scope();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_parts_prev)).clicked(actions) {
            self.state.step_part_page(-1, 8);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_parts_next)).clicked(actions) {
            self.state.step_part_page(1, 8);
            dirty = true;
        }
        for (i, id) in crate::ui_dsl::intake::PARTS
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                let target = {
                    let filtered = self.state.filtered_import_parts();
                    let max_page = filtered.len().div_ceil(8).saturating_sub(1);
                    let start = self.state.part_page.min(max_page) * 8;
                    filtered
                        .get(start + i)
                        .map(|p| (p.part_id.clone(), p.assigned_process))
                };
                if let Some((pid, proc)) = target {
                    if self.state.subsystem_selecting() {
                        self.state.toggle_sub_part(pid);
                    } else if self.state.selected_part_id == pid {
                        self.state
                            .enter_adapt_process(AdaptProcess::from_process_kind(proc), Some(&pid));
                    } else {
                        self.state.switch_zoom_anchor(&pid);
                    }
                    dirty = true;
                }
            }
        }
        if self.ui.button(cx, ids!(btn_fea_05)).clicked(actions) {
            self.state.set_fea_load_kg(0.5);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fea_10)).clicked(actions) {
            self.state.set_fea_load_kg(1.0);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fea_20)).clicked(actions) {
            self.state.set_fea_load_kg(2.0);
            dirty = true;
        }
        for (sc, id) in [
            ("cantilever_load", ids!(btn_fea_sc_cantilever)),
            ("torque", ids!(btn_fea_sc_torque)),
            ("fastener_clamp", ids!(btn_fea_sc_clamp)),
            ("drop_enclosure", ids!(btn_fea_sc_drop)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                if let Err(e) = self.state.configure_fea_boundary(
                    None,
                    Some(sc),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                ) {
                    self.state.push_receipt(e);
                }
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_fea_fixed_cycle)).clicked(actions) {
            self.state.cycle_active_fea_fixed_face();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fea_axis_cycle)).clicked(actions) {
            self.state.cycle_active_fea_force_axis();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_fea_upgrade_cnc)).clicked(actions) {
            self.state.strengthen_risky_parts_to_cnc();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_jump_tiny)).clicked(actions) {
            self.state.focus_small_part();
            dirty=true;
        }
        if self.ui.button(cx, ids!(btn_dcad_measure_part)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if !pid.is_empty() {
                if let Err(e) = self.state.measure_part_with_3d_caliper(&pid) {
                    self.state.last_dcad_summary = format!("测量失败：{e}");
                    self.state.push_receipt(self.state.last_dcad_summary.clone());
                }
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_dcad_ruler)).clicked(actions) {
            if self.state.phase8.ruler_pick_mode || self.state.phase8.ruler_pin_a.is_some() {
                self.state.clear_ruler_overlay();
                self.state.last_dcad_summary = "已清除 3D 标尺与尺寸标注".into();
            } else {
                self.state.toggle_ruler_pick_mode();
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_dcad_interference)).clicked(actions) {
            if !self.state.last_interference_parts.is_empty() {
                self.state.last_interference_parts.clear();
                self.state.last_dcad_summary = "已清除 3D 碰撞高亮".into();
            } else if let Err(e) = self.state.start_interference_check_async(0.1) {
                self.state.last_dcad_summary = format!("碰撞检测失败：{e}");
                self.state.push_receipt(self.state.last_dcad_summary.clone());
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_dcad_cancel)).clicked(actions) {
            self.state.cancel_async_job();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_dcad_brep_step)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if !pid.is_empty() {
                if let Err(e) = self.state.export_analytic_brep_step_part(&pid) {
                    self.state.last_dcad_summary = format!("B-Rep STEP 导出失败：{e}");
                    self.state.push_receipt(self.state.last_dcad_summary.clone());
                }
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_dcad_undo)).clicked(actions) {
            if self.state.undo_engineering_change() {
                self.state.last_dcad_summary = "↩ 已撤销上一步直接建模/工程修改".into();
                dirty = true;
            }
        }
        for (btn, act) in [
            (ids!(btn_dcad_add_plate), "add_plate_2mm"),
            (ids!(btn_dcad_drill_hole), "drill_hole_m3"),
            (ids!(btn_dcad_hollow), "hollow_2mm"),
            (ids!(btn_dcad_split), "split_half_z"),
        ] {
            if self.ui.button(cx, btn).clicked(actions) {
                let heavy = matches!(act, "hollow_2mm" | "split_half_z")
                    || self
                        .state
                        .active_part()
                        .is_some_and(|p| p.metrics.tri_count > 12_000);
                if heavy {
                    let pid = self.state.selected_part_id.clone();
                    if !pid.is_empty() {
                        let op = match act {
                            "hollow_2mm" => solid_geometry::cad_ops::CadOp::HollowShell {
                                wall_mm: 2.0,
                                drain_hole_mm: Some(4.0),
                            },
                            "split_half_z" => solid_geometry::cad_ops::CadOp::SplitHalf {
                                axis: "z".into(),
                                coord_mm: None,
                                keep: "min".into(),
                                dowel_diameter_mm: Some(3.0),
                                dowel_length_mm: Some(5.0),
                            },
                            "drill_hole_m3" => {
                                let c = self
                                    .state
                                    .measure_part_geometry(&pid)
                                    .map(|m| m.centroid_mm)
                                    .unwrap_or([0.0, 0.0, 0.0]);
                                solid_geometry::cad_ops::CadOp::DrillHole {
                                    center_mm: Some(c),
                                    centers_mm: Vec::new(),
                                    axis: "z".into(),
                                    diameter_mm: 3.2,
                                    depth_mm: None,
                                    counterbore_diameter_mm: None,
                                    counterbore_depth_mm: None,
                                    entry_side: "max".into(),
                                    segments: 24,
                                }
                            }
                            _ => solid_geometry::cad_ops::CadOp::AddPlate {
                                face: "top".into(),
                                thickness_mm: 2.0,
                                inset_mm: 0.0,
                                span_u_mm: None,
                                span_v_mm: None,
                            },
                        };
                        if let Err(e) = self.state.start_direct_cad_async(&pid, vec![op]) {
                            self.state.last_dcad_summary = format!("异步建模失败：{e}");
                            self.state.push_receipt(self.state.last_dcad_summary.clone());
                        }
                    }
                } else if let Err(e) = self.state.run_quick_direct_cad(act) {
                    self.state.last_dcad_summary = format!("建模失败：{e}");
                    self.state.push_receipt(self.state.last_dcad_summary.clone());
                }
                dirty = true;
            }
        }
        for (idx, rid) in [
            ids!(btn_feat_0),
            ids!(btn_feat_1),
            ids!(btn_feat_2),
            ids!(btn_feat_3),
        ]
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *rid).clicked(actions) {
                self.state.select_feature_row(idx);
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_feat_toggle)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Some(node) = self.state.selected_feature_node() {
                if let Err(e) = self
                    .state
                    .toggle_feature_suppressed(&pid, node.id, !node.suppressed)
                {
                    self.state.last_dcad_summary = format!("特征重放失败：{e}");
                    self.state.push_receipt(self.state.last_dcad_summary.clone());
                }
                dirty = true;
            }
        }
        for (bid, delta) in [(ids!(btn_feat_minus), -1.0f32), (ids!(btn_feat_plus), 1.0f32)] {
            if self.ui.button(cx, bid).clicked(actions) {
                let pid = self.state.selected_part_id.clone();
                if let Some(node) = self.state.selected_feature_node() {
                    if let Err(e) = self.state.tweak_feature_param(&pid, node.id, delta) {
                        self.state.last_dcad_summary = format!("特征微调失败：{e}");
                        self.state.push_receipt(self.state.last_dcad_summary.clone());
                    }
                    dirty = true;
                }
            }
        }
        if self.ui.button(cx, ids!(btn_feat_delete)).clicked(actions) {
            let pid = self.state.selected_part_id.clone();
            if let Some(node) = self.state.selected_feature_node() {
                if let Err(e) = self.state.delete_feature_node(&pid, node.id) {
                    self.state.last_dcad_summary = format!("删除特征失败：{e}");
                    self.state.push_receipt(self.state.last_dcad_summary.clone());
                }
                dirty = true;
            }
        }
        // Phase 7 & 8: URDF Kinematics, Dynamic Collision Sweep & Pose-Coupled FEA Actions
        if self.ui.button(cx, ids!(btn_kin_prev)).clicked(actions) {
            self.state.step_selected_joint(-1);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_kin_next)).clicked(actions) {
            self.state.step_selected_joint(1);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_kin_reset)).clicked(actions) {
            self.state.reset_kinematics_pose();
            dirty = true;
        }
        for (btn, ratio) in [
            (ids!(btn_kin_m100), -1.0f64),
            (ids!(btn_kin_m50), -0.5),
            (ids!(btn_kin_0), 0.0),
            (ids!(btn_kin_p50), 0.5),
            (ids!(btn_kin_p100), 1.0),
        ] {
            if self.ui.button(cx, btn).clicked(actions) {
                self.state.set_selected_joint_ratio(ratio);
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_kin_sweep)).clicked(actions) {
            if let Err(e) = self.state.start_kinematic_sweep_async() {
                self.state.phase7.kinematics_summary = e.clone();
                self.state.push_receipt(e);
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_kin_fea)).clicked(actions) {
            let payload = self.state.fea_load_kg.clamp(0.1, 10.0);
            if let Err(e) = self.state.run_kinematic_pose_fea(payload) {
                self.state.phase7.kinematics_summary = format!("姿态受力求解失败：{e}");
                self.state.push_receipt(self.state.phase7.kinematics_summary.clone());
            }
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_kin_worst)).clicked(actions) {
            self.state.jump_to_worst_collision_pose();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_kin_cancel)).clicked(actions) {
            self.state.cancel_async_job();
            dirty = true;
        }
        dirty
    }

    pub(super) fn allocation_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let mut dirty = false;
        for (qty, id) in [
            (50u32, ids!(btn_batch_50)),
            (200, ids!(btn_batch_200)),
            (1000, ids!(btn_batch_1000)),
            (5000, ids!(btn_batch_5000)),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.set_global_batch(qty);
                dirty = true;
            }
        }
        if self.ui.button(cx, ids!(btn_strat_zero)).clicked(actions) {
            self.state.apply_global_strategy(GlobalStrategy::ZeroMold);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_strat_hybrid)).clicked(actions) {
            self.state
                .apply_global_strategy(GlobalStrategy::HybridOptimal);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_strat_steel)).clicked(actions) {
            self.state.apply_global_strategy(GlobalStrategy::AllSteel);
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_adv_scenario)).clicked(actions) {
            self.state.cycle_advisor_scenario();
            dirty = true;
        }
        if self.ui.button(cx, ids!(btn_adv_surface)).clicked(actions) {
            self.state.cycle_advisor_surface();
            dirty = true;
        }
        if self.ui.button(cx,ids!(btn_adv_lock)).clicked(actions){
            self.state.toggle_exclusion();dirty=true;
        }
        for (axis,id) in [(TradeAxis::Batch,ids!(trade_cost)),(TradeAxis::Score,ids!(trade_score)),(TradeAxis::Displacement,ids!(trade_disp))]{
            if self.ui.button(cx,id).clicked(actions){
                self.state.explore_mix(axis,None);
                dirty=true;
            }
        }
        for (forward,id) in [(true,ids!(trade_next)),(false,ids!(trade_prev))]{
            if self.ui.button(cx,id).clicked(actions){
                let p=self.state.trade_plot();
                let n=p.points.len();
                if n>0{
                    let i=p.selected.map_or(if forward{0}else{n-1},|i|if forward{(i+1)%n}else{(i+n-1)%n});
                    self.state.explore_mix(p.axis,Some(i));dirty=true;
                }
            }
        }
        if self.ui.button(cx, ids!(btn_adv_apply_mix)).clicked(actions) {
            let budget=self.ui.text_input(cx,ids!(adv_budget)).text();
            let scale=self.ui.text_input(cx,ids!(adv_scale)).text();
            match self.state.set_constraints(&budget,&scale) {
                Ok(())=>{
                    self.ui.text_input(cx,ids!(adv_budget)).set_text(cx,"");
                    self.ui.text_input(cx,ids!(adv_scale)).set_text(cx,"");
                    self.state.request_advisor_mix();
                }
                Err(e)=>{self.state.status_toast=e.clone();self.state.push_receipt(e);}
            }
            dirty = true;
        }
        for (i, id) in crate::ui_dsl::allocate::NAME
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                let uid_opt=self.allocation_ids.get(i).cloned();
                if let Some(uid) = uid_opt {
                    let hero_part = self.state.hero_part_for_unit(&uid);
                    let now = Cx::monotonic_now();
                    let is_dbl = uid == self.last_alloc_click_id
                        && (now - self.last_alloc_click_time) < 0.60;
                    if is_dbl {
                        self.last_alloc_click_time = 0.0;
                        self.last_alloc_click_id.clear();
                        if let Some((pid, proc)) = hero_part {
                            self.state.enter_adapt_process(
                                AdaptProcess::from_process_kind(proc),
                                Some(&pid),
                            );
                        }
                    } else {
                        self.last_alloc_click_id = uid.clone();
                        self.last_alloc_click_time = now;
                        self.state.select_unit(&uid);
                    }
                    dirty = true;
                }
            }
        }
        for (i, id) in crate::ui_dsl::allocate::PROCESS
        .iter()
        .enumerate()
        {
            if self.ui.button(cx, *id).clicked(actions) {
                if let Some(uid)=self.allocation_ids.get(i) {
                    self.state.cycle_unit_process(uid);
                }
                dirty = true;
            }
        }
        dirty
    }
}
