//! Import controls share the optimizer, spatial editor and load-study state.
use super::*;
use crate::state::brief::{Panel, PROCESSES};
use solid_geometry::Region;

impl App {
    pub(super) fn sync_brief(&mut self, cx: &mut Cx) {
        let s = &mut self.state;
        let import = s.top_stage == TopStage::Import;
        let show_context = import || s.top_stage == TopStage::Allocate;
        let panel = s.brief.view.panel;
        self.ui.view(cx, ids!(imp_tabs)).set_visible(cx, import);
        self.ui
            .view(cx, ids!(imp_intake))
            .set_visible(cx, import && panel == Panel::Goals);
        self.ui
            .view(cx, ids!(imp_paint))
            .set_visible(cx, import && panel == Panel::Zones);
        self.ui
            .view(cx, ids!(wb_import))
            .set_visible(cx, import && panel == Panel::Assets);
        let lock = self.ui.button(cx, ids!(btn_wb_lock));
        let unit = s.import_lock_target();
        lock.set_visible(cx, import && panel == Panel::Assets && !s.phase7.job_active && unit.is_some());
        if let Some(u) = unit {
            let action = if u.locked_indivisible { "解锁" } else { "锁定" };
            lock.set_text(cx, &format!("{action}整组 · {} 件", u.part_ids.len()));
        }
        self.ui.view(cx, ids!(zoom_rail)).set_visible(cx, show_context);
        if !show_context {
            return;
        }
        let Some(g) = s.graph.as_ref() else {
            return;
        };
        let ctx = s.context();
        let level = ctx.level;
        let total = g.rollup.total_unit_cost_cny;
        let is_stress = g.color_mode == ColorCodeMode::StressHeatmap;
        for (i, id) in [ids!(zoom_0), ids!(zoom_1), ids!(zoom_2), ids!(zoom_3)]
            .into_iter()
            .enumerate()
        {
            Self::style_layer_toggle(cx, &self.ui.widget(cx, id), i == level as usize);
        }
        let cost = if ctx.ids.iter().any(|id|g.part_by_id(id).is_none_or(|p| !p.metrics.printable_solid())) {
            format!("{} 件 · 待修复后核价",ctx.ids.len())
        } else if g.invalid_solids()>0 {
            format!("{} 件  ¥{:.2} / 全机待估", ctx.ids.len(), ctx.total)
        } else {format!("{} 件  ¥{:.2} / 全机 ¥{total:.2}", ctx.ids.len(), ctx.total)};
        let sib = s.zoom_sibling_status();
        let show_sib = sib.as_ref().is_some_and(|&(_, total)| total > 1);
        self.ui.widget(cx, ids!(zoom_prev)).set_visible(cx, show_sib);
        self.ui.widget(cx, ids!(zoom_sib)).set_visible(cx, show_sib);
        self.ui.widget(cx, ids!(zoom_next)).set_visible(cx, show_sib);
        if let Some((idx, total)) = sib.filter(|&(_, total)| total > 1) {
            self.ui
                .label(cx, ids!(zoom_sib))
                .set_text(cx, &format!("{idx}/{total}"));
        }
        self.ui.label(cx, ids!(zoom_sum)).set_text(
            cx,
            &if s.brief.busy() {
                "核对接口…".into()
            } else if s.subsystem_selecting() {
                format!("已选 {} 件 · Shift 拖框", s.sub_editor.selected.len())
            } else if level == 0 {
                "双击下钻  ·  Esc 返回".into()
            } else if level == 3 || ctx.ids.len() == 1 {
                format!("{cost} · 双击进工艺")
            } else {
                cost
            },
        );
        if level > 0 && s.plan_preview().is_none() {
            self.ui.label(cx, ids!(lbl_canvas_crumb)).set_text(
                cx,
                &format!(
                    "L{level} › {} · 确认 {}/{}",
                    truncate_label(&ctx.title, 14),
                    ctx.approved,
                    ctx.ids.len()
                ),
            );
        }
        if !import {
            return;
        }
        self.ui
            .view(cx, ids!(import_color_bar))
            .set_visible(cx, panel != Panel::Zones);
        if panel == Panel::Zones {
            self.ui.view(cx, ids!(stage_sub_pill)).set_visible(cx, false);
        }
        self.ui.label(cx, ids!(lbl_wb_title)).set_text(
            cx,
            match panel {
                Panel::Goals => "设计目标",
                Panel::Assets => "装配与单元",
                Panel::Zones => "空间约束",
            },
        );
        for (id, selected) in [
            (ids!(imp_goals), panel == Panel::Goals),
            (ids!(imp_assets), panel == Panel::Assets && !is_stress),
            (ids!(imp_zones), panel == Panel::Zones),
            (ids!(imp_force), panel == Panel::Assets && is_stress),
        ] {
            Self::style_layer_toggle(cx, &self.ui.widget(cx, id), selected);
        }
        let goal = &s.advisor_goal;
        let values = [
            s.brief.intent.purpose.clone(),
            s.fea_load_kg.to_string(),
            goal.target_safety.to_string(),
            s.batch_qty.to_string(),
            goal.scale_batch.to_string(),
            if goal.budget_cap_cny > 0. {
                goal.budget_cap_cny.to_string()
            } else {
                String::new()
            },
        ];
        for (i, id) in [
            ids!(imp_purpose),
            ids!(imp_kg),
            ids!(imp_fos),
            ids!(imp_batch),
            ids!(imp_scale),
            ids!(imp_price),
        ]
        .into_iter()
        .enumerate()
        {
            let input = self.ui.text_input(cx, id);
            let changed = s
                .brief
                .previous
                .get(i)
                .is_none_or(|old| old != &values[i] && *old == input.text());
            if s.brief.reset_fields || changed {
                input.set_text(cx, &values[i]);
            }
        }
        if s.brief.reset_fields {
            for id in [ids!(zone_note), ids!(zone_delta), ids!(zone_radius)] {
                self.ui.text_input(cx, id).set_text(cx, "");
            }
        }
        s.brief.reset_fields = false;
        s.brief.previous = values.into_iter().collect();
        for (i, id) in [
            ids!(pool_fdm),
            ids!(pool_sls),
            ids!(pool_sla),
            ids!(pool_cnc),
            ids!(pool_mold),
        ]
        .into_iter()
        .enumerate()
        {
            Self::style_layer_toggle(
                cx,
                &self.ui.widget(cx, id),
                s.brief.pool().contains(&PROCESSES[i]),
            );
        }
        self.ui
            .label(cx, ids!(imp_hint))
            .set_text(cx, &s.brief.draft_hint());
        let (shape, process) = s.brief.draft_locks();
        let locked = goal.locked_part_ids.contains(&s.selected_part_id);
        let frozen = s.form_locked();
        self.ui.button(cx, ids!(imp_form)).set_text(
            cx,
            if shape {
                "待锁外形 ×"
            } else if frozen {
                "解锁外形"
            } else {
                "锁定外形"
            },
        );
        self.ui.button(cx, ids!(imp_lock)).set_text(
            cx,
            if process {
                "待锁工艺 ×"
            } else if locked {
                "解锁工艺"
            } else {
                "锁定工艺"
            },
        );
        Self::style_layer_toggle(cx, &self.ui.widget(cx, ids!(imp_form)), frozen);
        Self::style_layer_toggle(cx, &self.ui.widget(cx, ids!(imp_lock)), locked);
        let candidate=s.active_part().filter(|p|p.metrics.is_tiny_hardware && p.metrics.printable_solid())
            .map(|p|(p.part_id.clone(),p.is_purchased(),s.purchase_spec(&p.part_id).to_owned()));
        self.ui.view(cx,ids!(imp_sourcing)).set_visible(cx,candidate.is_some());
        if let Some((id,purchased,label))=candidate{
            let pending=purchased && label.is_empty();
            self.ui.button(cx,ids!(imp_make)).set_enabled(cx,purchased);
            self.ui.button(cx,ids!(imp_make)).set_text(cx,if purchased{"改为自制"}else{"当前自制"});
            self.ui.label(cx,ids!(imp_sourcing_hint)).set_text(cx,
                if pending {"小件候选 · 请选择自制，或填写规格并确认外购"}
                else if purchased {"采购规格已确认 · 单价为估算"}
                else {"按自制件核算 · 如需外购，请确认规格"});
            let key=(id,label);
            if s.brief.purchase_view.as_ref()!=Some(&key) {
                self.ui.text_input(cx,ids!(imp_sku)).set_text(cx,&key.1);
                s.brief.purchase_view=Some(key);
            }
        }else{s.brief.purchase_view=None;}
        if let Some(p) = s.active_part() {
            let [x, y, z] = p.metrics.bbox_size_mm;
            self.ui.label(cx, ids!(imp_selection)).set_text(
                cx,
                &format!(
                    "{} · {} · {:.2} × {:.2} × {:.2} mm",
                    truncate_label(&p.display_name, 20),
                    p.assigned_process.short_tag(),
                    x,
                    y,
                    z
                ),
            );
        }
        let n = s.brief.intent.references.len();
        let caption = if n == 0 {
            "比对旧版装配与 BOM".to_owned()
        } else {
            format!("参考资料  ·  {n} 份  ·  查看比对")
        };
        self.ui.button(cx, ids!(imp_references)).set_text(cx, &caption);
        let dl = &s.datum_lock;
        let locks = dl
            .pins
            .iter()
            .filter(|p| p.region.as_ref().is_some_and(|z| z.kind == Region::Interface))
            .count();
        self.ui.label(cx, ids!(imp_pins)).set_text(
            cx,
            &format!(
                "{} 个冻结面  ·  {} 个标注  ·  {} 件锁定工艺",
                locks,
                dl.pins.len(),
                goal.locked_part_ids.len()
            ),
        );
        self.ui
            .button(cx, ids!(imp_criteria))
            .set_visible(cx, s.robot_source());
        if s.robot_source() {
            let caption = s.criteria_caption();
            self.ui.button(cx, ids!(imp_criteria)).set_text(
                cx,
                &format!(
                    "验收 · {}",
                    truncate_label(caption.lines().next().unwrap_or_default(), 25)
                ),
            );
        }
        self.ui
            .label(cx, ids!(imp_warning))
            .set_text(cx, &s.brief.message);
        self.ui
            .widget(cx, ids!(imp_warning))
            .set_visible(cx, !s.brief.message.is_empty());
        self.ui
            .label(cx, ids!(zone_result))
            .set_text(cx, &s.brief.message);
        for (id, kind) in [
            (ids!(zone_keep), Region::Preserve),
            (ids!(zone_avoid), Region::Avoid),
            (ids!(zone_grow), Region::Grow),
            (ids!(zone_freeze), Region::Interface),
            (ids!(zone_mark), Region::Note),
        ] {
            Self::style_layer_toggle(
                cx,
                &self.ui.widget(cx, id),
                dl.pin_mode_active && dl.brush == kind,
            );
        }
        let last = dl
            .pins
            .last()
            .map(|p| {
                format!(
                    "#{} · {} · F{} · {}\n[{:.3}, {:.3}, {:.3}] mm",
                    p.pin_num,
                    truncate_label(&p.part_name, 15),
                    p.face_id.unwrap_or(0),
                    truncate_label(&p.note, 22),
                    p.world_pos[0],
                    p.world_pos[1],
                    p.world_pos[2]
                )
            })
            .unwrap_or_else(|| "当前工程没有标注".into());
        self.ui.label(cx, ids!(zone_last)).set_text(cx, &last);
    }

    pub(super) fn brief_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        if self.state.graph.is_none()
            || !matches!(self.state.top_stage, TopStage::Import | TopStage::Allocate)
        {
            return false;
        }
        for (i, id) in [ids!(zoom_0), ids!(zoom_1), ids!(zoom_2), ids!(zoom_3)]
            .into_iter()
            .enumerate()
        {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.zoom_to(i as u8, &self.state.selected_part_id.clone());
                return true;
            }
        }
        if self.ui.button(cx, ids!(zoom_prev)).clicked(actions) {
            self.state.step_zoom_sibling(-1);
            return true;
        }
        if self.ui.button(cx, ids!(zoom_next)).clicked(actions) {
            self.state.step_zoom_sibling(1);
            return true;
        }
        if self.state.top_stage != TopStage::Import {
            return false;
        }
        let buy=self.ui.button(cx,ids!(imp_buy)).clicked(actions);
        if buy || self.ui.button(cx,ids!(imp_make)).clicked(actions) {
            let text=self.ui.text_input(cx,ids!(imp_sku)).text();
            if let Err(e)=self.state.choose_sourcing(buy.then_some(text.as_str())) {
                self.state.brief.message=e.clone();
                self.state.push_receipt(e);
            }
            return true;
        }
        if self.ui.button(cx, ids!(imp_criteria)).clicked(actions) {
            self.open_documents(cx, DocumentMode::Criteria);
            return true;
        }
        if self.ui.button(cx, ids!(imp_references)).clicked(actions) {
            self.open_documents(cx, DocumentMode::References);
            return true;
        }
        for (id, panel) in [
            (ids!(imp_goals), Panel::Goals),
            (ids!(imp_assets), Panel::Assets),
            (ids!(imp_zones), Panel::Zones),
            (ids!(imp_region), Panel::Zones),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                self.state.set_panel(panel);
                if panel == Panel::Assets {
                    self.state.set_color_mode(ColorCodeMode::Process);
                }
                return true;
            }
        }
        if self.ui.button(cx, ids!(imp_force)).clicked(actions) {
            self.state.set_panel(Panel::Assets);
            self.state.set_fea_load_kg(self.state.fea_load_kg);
            return true;
        }
        if self.ui.button(cx, ids!(imp_dfm)).clicked(actions)
            || self.ui.button(cx, ids!(zone_datum)).clicked(actions)
        {
            let datum = self.ui.button(cx, ids!(zone_datum)).clicked(actions);
            self.state.datum_lock.pin_mode_active = false;
            self.state.adapt_assigned_part();
            // The selected route is already open. Entering it again would
            // discard the purchase comparison and launch a second slice.
            if datum && self.state.top_stage == TopStage::Adapt {
                self.state.enter_adapt_sub_tab(AdaptSubTab::DatumLock);
            }
            return true;
        }
        if self.ui.button(cx, ids!(imp_reset)).clicked(actions) {
            self.state.brief.clear_draft();
            self.state.brief.previous.clear();
            return true;
        }
        if self.ui.button(cx, ids!(imp_parse)).clicked(actions) {
            let text = self.ui.text_input(cx, ids!(imp_purpose)).text();
            let previous = self.state.brief.previous_numbers();
            match self.state.extract_intent(&text) {
                Ok(row) => {
                    let ids = [
                        ids!(imp_kg),
                        ids!(imp_fos),
                        ids!(imp_batch),
                        ids!(imp_scale),
                        ids!(imp_price),
                    ];
                    for (i, (id, field)) in ids.into_iter().zip(row).enumerate() {
                        let fallback = self
                            .state
                            .brief
                            .previous
                            .get(i + 1)
                            .map(String::as_str)
                            .unwrap_or("");
                        let input = self.ui.text_input(cx, id);
                        if field.is_some() || previous[i].as_deref() == Some(input.text().as_str()) {
                            input.set_text(cx, field.as_deref().unwrap_or(fallback));
                        }
                    }
                }
                Err(e) => {
                    self.state.brief.message = e.clone();
                    self.state.push_receipt(e);
                }
            }
            return true;
        }
        if self.ui.button(cx, ids!(imp_form)).clicked(actions) {
            if !self.state.brief.cancel_lock(true) {
                self.state.toggle_form();
            }
            return true;
        }
        if self.ui.button(cx, ids!(imp_lock)).clicked(actions) {
            if !self.state.brief.cancel_lock(false) {
                self.state.toggle_exclusion();
            }
            return true;
        }
        for (i, id) in [
            ids!(pool_fdm),
            ids!(pool_sls),
            ids!(pool_sla),
            ids!(pool_cnc),
            ids!(pool_mold),
        ]
        .into_iter()
        .enumerate()
        {
            if self.ui.button(cx, id).clicked(actions) {
                let k = PROCESSES[i];
                let mut pool = self.state.brief.pool().to_vec();
                if pool.contains(&k) {
                    pool.retain(|item| *item != k);
                } else {
                    pool.push(k);
                }
                pool.sort_by_key(|item| PROCESSES.iter().position(|k| k == item));
                self.state.brief.draft_pool = Some(pool);
                self.state.brief.message = "请确认以应用所选求解工艺。".into();
                return true;
            }
        }
        let solve = self.ui.button(cx, ids!(imp_solve)).clicked(actions);
        if solve || self.ui.button(cx, ids!(imp_keep)).clicked(actions) {
            let [purpose, kg, fos, qty, scale, cap] = [
                ids!(imp_purpose),
                ids!(imp_kg),
                ids!(imp_fos),
                ids!(imp_batch),
                ids!(imp_scale),
                ids!(imp_price),
            ]
            .map(|id| self.ui.text_input(cx, id).text());
            match self.state.confirm_intent(&purpose, &kg, &fos, &qty, &scale, &cap) {
                Err(e) => self.state.brief.message = e,
                Ok(()) if solve => {
                    self.state.enter_allocate_stage();
                    self.state.request_advisor_mix();
                }
                Ok(()) => self.state.brief.message = "已应用本次设计目标".into(),
            }
            return true;
        }
        for (id, kind) in [
            (ids!(zone_keep), Region::Preserve),
            (ids!(zone_avoid), Region::Avoid),
            (ids!(zone_grow), Region::Grow),
            (ids!(zone_freeze), Region::Interface),
            (ids!(zone_mark), Region::Note),
        ] {
            if self.ui.button(cx, id).clicked(actions) {
                let text = self.ui.text_input(cx, ids!(zone_radius)).text();
                let radius = if text.trim().is_empty() {
                    Some(2.)
                } else {
                    text.trim().parse::<f32>().ok()
                };
                if let Some(r) = radius.filter(|n| (0.01..=10000.).contains(n)) {
                    self.state.spatial_radius_mm = r;
                    self.state.select_brush(kind);
                    self.state.brief.message = if matches!(kind, Region::Interface | Region::Note) {
                        format!("{} · 点击模型表面", kind.label())
                    } else {
                        format!("{} · 半径 {r} mm · 点击模型表面", kind.label())
                    };
                } else {
                    self.state.datum_lock.pin_mode_active = false;
                    self.state.brief.message = "半径必须为 0.01 至 10000 mm".into();
                }
                return true;
            }
        }
        if self.ui.button(cx, ids!(zone_stop)).clicked(actions) {
            self.state.datum_lock.pin_mode_active = false;
            self.state.brief.message = "已停止标注".into();
            return true;
        }
        if self.ui.button(cx, ids!(zone_apply)).clicked(actions) {
            let text = self.ui.text_input(cx, ids!(zone_delta)).text();
            self.state.brief.message = match self.state.apply_pin_offset(&text) {
                Ok(text) => text,
                Err(e) => format!("未修改 · {e}"),
            };
            self.state.push_receipt(self.state.brief.message.clone());
            return true;
        }
        if self.ui.button(cx, ids!(zone_undo)).clicked(actions) {
            self.state.brief.message = if self.state.undo_engineering_change() {
                "已撤销"
            } else {
                "没有可撤销的改动"
            }
            .into();
            return true;
        }
        if self.ui.button(cx, ids!(zone_redo)).clicked(actions) {
            self.state.brief.message = if self.state.redo_engineering_change() {
                "已重做"
            } else {
                "没有可重做的改动"
            }
            .into();
            return true;
        }
        false
    }
}
