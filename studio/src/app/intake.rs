//! Import and allocation workbenches.
use super::*;

impl App {
    fn sync_selection_panel(&self, cx: &mut Cx) {
        use crate::state::{brief::PROCESSES, subsystems::EditorTab};
        let s = &self.state;
        let e = &s.sub_editor;
        let library = &s.subsystems;
        let actions = s.selection_actions();
        let cost = &actions.cost;
        let n = cost.total;
        let failed = actions.failures.len();
        let idle = !s.phase7.job_active;
        let owner = s.selection_unit();
        let unit = owner.filter(|u| u.part_ids.len() == n);
        let expand = owner.filter(|u| u.part_ids.len() > n && (n == 1 || u.locked_indivisible));
        let visible = |cx: &mut Cx, id: &[LiveId], show: bool| self.ui.widget(cx, id).set_visible(cx, show);
        let title = if n == 0 {
            "选择要一起处理的零件".to_owned()
        } else {
            let process = actions.current.map_or("多种工艺", |k| k.short_tag());
            format!("已选 {n} 件 · {process}")
        };
        self.ui.label(cx, ids!(sub_status)).set_text(cx, &title);
        visible(cx, ids!(sub_clear), n > 0);
        visible(cx, ids!(sub_cost), n > 0);
        self.ui.label(cx, ids!(sub_cost)).set_text(cx, &cost.compact_label());

        let mut hints = Vec::new();
        visible(cx, ids!(sub_whole), expand.is_some());
        if let Some(u) = expand {
            self.ui.button(cx, ids!(sub_whole)).set_text(cx,
                &format!("选中所属制造组 · {} · {} 件", abbreviate_name(&u.display_name), u.part_ids.len()));
        }
        if n == 0 {
            hints.push("点击零件加选或取消，按住 Shift 拖框多选。\n点击下方组名可选中整组。".into());
        } else if actions.partial_lock {
            hints.push("已选中锁定组的部分零件，选中整组后可改工艺。".into());
        } else if let Some(u) = unit {
            let kind = if u.locked_indivisible { "已锁定" } else { "可拆分" };
            hints.push(format!("整组 · {} · {kind}", u.display_name));
        } else if cost.purchased > 0 && cost.manufactured > 0 {
            hints.push("外购件和自制件需分开编组。".into());
        } else if n == 1 {
            hints.push("再选一件即可编组。".into());
        } else if actions.can_group {
            hints.push("创建制造组后，点击组名可重新选中这批零件。".into());
        }
        if idle && cost.repair_needed > 0 {
            hints.push(if failed == cost.repair_needed {
                format!("{failed} 件修复未通过，请先查看原因。")
            } else if failed > 0 {
                format!("{} 件待修复，其中 {failed} 件上次未通过。", cost.repair_needed)
            } else {
                format!("{} 件待修复，修复后再核价和交付。", cost.repair_needed)
            });
        }
        visible(cx, ids!(sub_hint), !hints.is_empty());
        self.ui.label(cx, ids!(sub_hint)).set_text(cx, &hints.join("\n"));
        visible(cx, ids!(sub_job), !idle);
        if let Some(progress) = s.async_job_progress_label() {
            self.ui.label(cx, ids!(sub_progress)).set_text(cx, &progress);
        }
        visible(cx, ids!(sub_repairs), actions.can_repair || failed > 0);
        visible(cx, ids!(sub_repair), actions.can_repair);
        let retry = if failed == cost.repair_needed { "重试修复" } else { "按工艺修复" };
        self.ui.button(cx, ids!(sub_repair)).set_text(cx, &format!("{retry} {} 件", cost.repair_needed));
        visible(cx, ids!(sub_failures), failed > 0);
        self.ui.button(cx, ids!(sub_failures)).set_text(cx,
            if e.show_failures { "收起原因" } else { "查看失败原因" });
        visible(cx, ids!(sub_errors), e.show_failures && failed > 0);
        if e.show_failures {
            self.ui.label(cx, ids!(sub_error_text)).set_text(cx, &actions.failures.join("\n\n"));
        }

        visible(cx, ids!(sub_group), actions.can_group);
        self.ui.button(cx, ids!(sub_group)).set_text(cx,
            if unit.is_some() { "编辑制造组" } else { "创建制造组" });
        visible(cx, ids!(sub_routes), !actions.alternatives.is_empty());
        for (id, kind) in crate::ui_dsl::intake::ROUTE_BUTTONS.into_iter().zip(PROCESSES) {
            visible(cx, id, actions.alternatives.contains(&kind));
            Self::style_layer_toggle(cx, &self.ui.widget(cx, id), e.process == Some(kind));
        }
        let target = e.process.filter(|k| actions.alternatives.contains(k));
        visible(cx, ids!(sub_assign), target.is_some());
        if let Some(k) = target {
            self.ui.button(cx, ids!(sub_assign)).set_text(cx, &format!("为 {n} 件试选 {}", k.short_tag()));
        }
        visible(cx, ids!(sub_accept), e.proposal.is_some());
        if let Some((path, ids)) = &e.proposal {
            self.ui.button(cx, ids!(sub_accept)).set_text(cx,
                &format!("采纳建议选区 · {} · {} 件", truncate_label(path, 12), ids.len()));
        }
        visible(cx, ids!(sub_feedback), !e.message.is_empty());
        self.ui.label(cx, ids!(sub_feedback)).set_text(cx, &e.message);

        let plans = n > 0 || !library.empty();
        visible(cx, ids!(sub_tabs), idle && plans);
        for (tab, tid, pane, allowed) in [
            (EditorTab::Members, ids!(sub_tab_members), ids!(sub_pane_members), n > 0),
            (EditorTab::Versions, ids!(sub_tab_versions), ids!(sub_pane_versions), plans),
            (EditorTab::Analyze, ids!(sub_tab_analyze), ids!(sub_pane_analyze), n > 0),
        ] {
            visible(cx, tid, allowed);
            Self::style_layer_toggle(cx, &self.ui.widget(cx, tid), e.tab == tab);
            visible(cx, pane, idle && allowed && e.tab == tab);
        }
        let path = self.ui.text_input(cx, ids!(sub_path)).text();
        visible(cx, ids!(sub_move), library.can_move(&e.selected, &path));
        visible(cx, ids!(sub_release), actions.grouped);
        visible(cx, ids!(sub_suggest), n == 1);
        self.ui.label(cx, ids!(sub_cost_detail)).set_text(cx, &cost.detail_label());
        visible(cx, ids!(sub_study), actions.can_study);
        visible(cx, ids!(sub_factory), actions.can_issue);

        let name = self.ui.text_input(cx, ids!(sub_name)).text();
        let versions = library.count();
        let routes = library.route_count();
        let index = e.version.min(versions.saturating_sub(1));
        self.ui.label(cx, ids!(sub_plan)).set_text(cx, &library.current());
        visible(cx, ids!(sub_save), library.can_save_version(&name));
        visible(cx, ids!(sub_route_save), library.can_save_route(&name));
        visible(cx, ids!(sub_new), !library.dirty() && library.has_groups());
        visible(cx, ids!(sub_version_row), versions > 0);
        self.ui.label(cx, ids!(sub_version)).set_text(cx, &library.title(index));
        visible(cx, ids!(sub_vprev), versions > 1);
        visible(cx, ids!(sub_vnext), versions > 1);
        visible(cx, ids!(sub_switch), library.can_switch(index));
        visible(cx, ids!(sub_route_row), routes > 0);
        self.ui.label(cx, ids!(sub_route)).set_text(cx, &library.route_title(e.route));
        visible(cx, ids!(sub_route_next), routes > 1);
        visible(cx, ids!(sub_apply), routes > 0 && s.can_apply_route());
    }

    pub(super) fn sync_wb_import(&mut self, cx: &mut Cx) {
        self.sync_recovery(cx);
        let Some(g) = &self.state.graph else {
            return;
        };
        let active_uid = self.state.expanded_unit_id.as_str();
        let multi = self.state.subsystem_selecting();
        let editor = &self.state.sub_editor;
        let library = &self.state.subsystems;
        let browse = !multi || editor.browse_parts;
        let is_stress = g.color_mode == ColorCodeMode::StressHeatmap;
        self.ui.view(cx, ids!(assembly_summary)).set_visible(cx, !multi);
        self.ui.view(cx, ids!(direct_cad_card)).set_visible(cx, !multi);
        self.ui.view(cx, ids!(part_filters)).set_visible(cx, browse);
        self.ui.widget(cx, ids!(btn_jump_tiny)).set_visible(cx, !multi);
        self.ui.widget(cx, ids!(sub_toggle)).set_visible(cx, !is_stress && !self.state.phase8.ruler_pick_mode);
        self.ui.label(cx, ids!(selection_title)).set_text(cx,
            if multi { "3D 选区" } else if is_stress { "受力分析" } else { "零件与制造组" });
        let jump=self.ui.button(cx,ids!(btn_jump_tiny));
        jump.set_enabled(cx,!g.parts.is_empty());
        jump.set_text(cx,self.state.small_part_label());

        self.ui.label(cx, ids!(lbl_imp_prog)).set_text(
            cx,
            &format!(
                "{}/{} ({}%)",
                g.rollup.committed_parts, g.rollup.total_parts, g.rollup.progress_pct
            ),
        );
        let invalid = g.invalid_solids();
        self.ui.label(cx, ids!(lbl_imp_meta)).set_text(
            cx,
            &if invalid > 0 {
                format!("{} 组制造单元 · {invalid} 件需修复 · 整机待估", g.rollup.unit_count)
            } else {format!(
                "{} 组制造单元 · {} 组不可分 · 单台 ¥{}",
                g.rollup.unit_count,
                g.rollup.locked_atomic_count,
                format_cny(self.state.tco_cache.active_unit_tco_cny)
            )},
        );
        let updates = self.state.repair_updates_enabled();
        self.ui.view(cx, ids!(repair_kernel_row)).set_visible(cx, updates);
        if updates {
            let checking = self.state.phase7.job_active && self.state.phase7.job_label == "内核自检";
            let status = if checking {
                "正在检查 · 不改动模型"
            } else if self.state.repair_kernel_status.is_empty() {
                "修复前自动检查更新"
            } else {
                &self.state.repair_kernel_status
            };
            self.ui.label(cx, ids!(lbl_repair_kernel)).set_text(cx, status);
            self.ui.button(cx, ids!(btn_check_repair_kernel)).set_enabled(cx, !self.state.phase7.job_active);
        }
        for btn_id in [ids!(btn_repair_solids), ids!(btn_goals_repair_solids)] {
            let rep_btn = self.ui.button(cx, btn_id);
            rep_btn.set_visible(cx, invalid > 0);
            if invalid > 0 {
                if let Some(prog) = self
                    .state
                    .async_job_progress_label()
                    .filter(|_| self.state.phase7.job_label.contains("修复"))
                {
                    rep_btn.set_text(cx, &format!("⏳ {prog}"));
                    rep_btn.set_enabled(cx, false);
                } else {
                    let limit = solid_geometry::repair::DEFAULT_PRECISION_MM;
                    rep_btn.set_text(cx, &format!("按工艺精密修复 {invalid} 件 · ≤ {limit} mm"));
                    rep_btn.set_enabled(cx, !self.state.phase7.job_active);
                }
            }
        }

        let pid = &self.state.selected_part_id;
        let current = self.ui.button(cx, ids!(btn_repair_current));
        let route = g.part_by_id(pid).filter(|p| !p.metrics.printable_solid())
            .and_then(|p| self.state.repair_process(p));
        current.set_visible(cx, route.is_some());
        if let Some(process) = route {
            current.set_enabled(cx, !self.state.phase7.job_active);
            current.set_text(cx, &format!("按{}工艺修复选中件", process.label()));
        }
        let retry = invalid > 0 && g.parts.iter().any(|p| {
            !p.metrics.printable_solid() && self.state.repair_note(&p.part_id).is_some()
        });
        let sheets = self.state.reconstructed_sheet_count();
        let mut note = self.state.repair_note(pid).map(|s| format!("{pid} · {s}"))
            .or_else(|| retry.then(|| "选择未通过的零件可查看具体原因".to_owned()));
        if let Some(p) = g.part_by_id(pid) {
            if p.is_purchased() {
                note = Some("外购件 · 跳过制造修复，保留原网格".into());
            } else if !p.metrics.printable_solid() {
                if let Some(route) = self.state.repair_process(p) {
                    let mut message = format!("{} · {}", route.label(), route.guidance());
                    if let Some(reason) = self.state.repair_note(pid) {
                        message.push_str(&format!("\n{pid} · {reason}"));
                    }
                    note = Some(message);
                }
            }
        }
        if sheets > 0 {
            let warning = format!("整机含 {sheets} 件薄片重建，需复核壁厚及连接");
            note = Some(match note {
                Some(msg) => format!("{warning}\n{msg}"),
                None => warning,
            });
        }
        for id in [ids!(repair_part_note), ids!(goals_repair_note)] {
            let label = self.ui.label(cx, id);
            label.set_visible(cx, note.is_some());
            label.set_text(cx, note.as_deref().unwrap_or(""));
        }
        self.ui.view(cx, ids!(repair_diagnostics)).set_visible(cx, retry);
        let show = retry && self.state.show_repair_errors;
        self.ui.view(cx, ids!(sheet_repair_options)).set_visible(cx, show && !self.state.phase7.job_active);
        self.ui.view(cx, ids!(repair_list_scroll)).set_visible(cx, show);
        if retry {
            let failures: Vec<_> = g.parts.iter()
                .filter(|p| !p.is_purchased() && !p.metrics.printable_solid())
                .filter_map(|p| self.state.repair_note(&p.part_id).map(|msg| (&p.part_id, msg)))
                .collect();
            let action = if show { "收起清单" } else { "失败与重建" };
            self.ui.button(cx, ids!(btn_repair_list)).set_text(cx, &format!("{action} ({})", failures.len()));
            if show {
                let lines = failures.iter().enumerate().map(|(i, (id, reason))|
                    format!("{}. {id}\n{reason}", i + 1)).collect::<Vec<_>>();
                self.ui.label(cx, ids!(repair_list_text)).set_text(cx, &lines.join("\n\n"));
            }
            let marks = self.ui.button(cx, ids!(btn_repair_marks));
            marks.set_visible(cx, route.is_some());
            if let Some(points) = self.state.selected_repair_markers() {
                marks.set_text(cx, &format!("隐藏异常边采样 ({})", points.len()));
            } else {
                marks.set_text(cx, "标记原网格异常边");
            }
        }
        let available = retry && !self.state.phase7.job_active;
        let selected = g.part_by_id(pid).is_some_and(|p| !p.is_purchased() && !p.metrics.printable_solid());
        self.ui.button(cx, ids!(btn_rebuild_selected)).set_visible(cx, available && selected);
        let rebuild = self.ui.button(cx, ids!(btn_rebuild_sheets));
        rebuild.set_enabled(cx, available);
        if retry {
            rebuild.set_text(cx, &format!("重建剩余 {invalid} 件"));
        }

        let unit_ids = crate::ui_dsl::intake::UNITS;
        let pages=g.units.len().div_ceil(unit_ids.len()).max(1);
        let page=self.state.unit_page.min(pages-1);
        self.state.unit_page=page;
        self.ui.view(cx,ids!(unit_pages)).set_visible(cx,pages>1);
        self.ui.label(cx,ids!(unit_hint)).set_text(cx, if multi { "点击组名选中整组" } else { "点击查看零件" });
        self.ui.label(cx,ids!(unit_number)).set_text(cx,&format!("{} / {pages}",page+1));
        self.ui.button(cx,ids!(unit_prev)).set_visible(cx,page>0);
        self.ui.button(cx,ids!(unit_next)).set_visible(cx,page+1<pages);
        self.import_ids.clear();
        for (i, id) in unit_ids.iter().enumerate() {
            let pos=page*unit_ids.len()+i;
            if let Some(u) = g.units.get(pos) {
                self.import_ids.push(u.unit_id.clone());
                let lock = if u.locked_indivisible { "🔒 " } else { "▸ " };
                let count = u.part_ids.iter().filter(|pid| editor.selected.contains(*pid)).count();
                let all = count > 0 && count == u.part_ids.len();
                let process = if g.mixed(u) { "混合" } else { u.process.short_tag() };
                let txt = if multi {
                    let mark = if all { "☑" } else if count > 0 { "◩" } else { "☐" };
                    let locked = if u.locked_indivisible { " · 已锁" } else { "" };
                    format!("{mark} {} · {process} · {count}/{} 件{locked}", abbreviate_name(&u.display_name), u.part_ids.len())
                } else { format!(
                    "{}{} · {} {}/{} · {}",
                    lock,
                    unit_label(pos,&u.display_name),
                    process,
                    u.committed_count,
                    u.total_count,
                    if g.unit_priced(u) {format!("¥{}",format_cny(u.unit_cost_cny))} else {"待估".to_owned()}
                ) };
                self.ui.button(cx, *id).set_visible(cx, true);
                self.ui.button(cx, *id).set_text(cx, &txt);
                let w = self.ui.widget(cx, *id);
                let c = u.process.rgba();
                Self::style_variant_card(
                    cx,
                    &w,
                    if multi { all } else { u.unit_id == active_uid },
                    vec4(c[0], c[1], c[2], 1.0),
                );
            } else {
                self.ui.button(cx, *id).set_visible(cx, false);
            }
        }

        let filtered = self.state.filtered_import_parts();
        self.ui.view(cx, ids!(sub_editor)).set_visible(cx, multi);
        self.ui.view(cx, ids!(sub_tree)).set_visible(cx, multi && library.has_groups());
        self.ui.widget(cx, ids!(sub_browse)).set_visible(cx, multi);
        self.ui.button(cx, ids!(sub_browse)).set_text(cx, if browse { "收起零件列表" } else { "查找零件 ▸" });
        self.ui.widget(cx, ids!(sub_filter)).set_visible(cx, multi && browse && !filtered.is_empty());
        self.ui.button(cx, ids!(sub_filter)).set_text(cx, &format!("选中列表全部 {} 件", filtered.len()));
        self.ui.button(cx, ids!(sub_toggle)).set_text(
            cx,
            if multi { "退出多选" } else { "3D 多选与编组" },
        );
        let sub_toggle_w = self.ui.widget(cx, ids!(sub_toggle));
        Self::style_layer_toggle(cx, &sub_toggle_w, multi);
        if multi {
            let nodes = library.nodes();
            let active_node = editor.node.min(nodes.len().saturating_sub(1));
            let active_path = nodes.get(active_node).map(String::as_str).unwrap_or("");
            let rows = library.rows(g, editor);
            let buttons = crate::ui_dsl::intake::TREE;
            let pages = rows.len().div_ceil(buttons.len()).max(1);
            let page = editor.page.min(pages - 1);
            for (offset, id) in buttons.iter().enumerate() {
                let row = rows.get(page * buttons.len() + offset);
                self.ui.button(cx, *id).set_visible(cx, row.is_some());
                if let Some((node_idx, name)) = row {
                    self.ui.button(cx, *id).set_text(cx, name);
                    let w = self.ui.widget(cx, *id);
                    Self::style_variant_card(
                        cx,
                        &w,
                        library.matches_selection(g, &nodes[*node_idx], &editor.selected),
                        vec4(0.24, 0.80, 0.62, 1.0),
                    );
                }
            }
            let active_is_branch = !active_path.is_empty()
                && nodes.iter().any(|p| {
                    p.len() > active_path.len()
                        && p.starts_with(active_path)
                        && p.as_bytes().get(active_path.len()) == Some(&b'/')
                });
            let active_folded = editor.folded.contains(active_path);
            self.ui
                .button(cx, ids!(sub_fold))
                .set_text(cx, if active_folded { "展开" } else { "折叠" });
            self.ui
                .button(cx, ids!(sub_fold))
                .set_visible(cx, active_is_branch);
            self.ui
                .button(cx, ids!(sub_page))
                .set_text(cx, &format!("{}/{}", page + 1, pages));
            self.ui.button(cx, ids!(sub_page)).set_visible(cx, pages > 1);
            self.sync_selection_panel(cx);
        }
        let total_filtered = filtered.len();
        const PAGE_SIZE: usize = 8;
        let max_page = total_filtered.div_ceil(PAGE_SIZE).saturating_sub(1);
        let page = self.state.part_page.min(max_page);
        let start = page * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(total_filtered);
        let page_txt = if total_filtered == 0 {
            "0/0".to_string()
        } else {
            format!("{}-{}/{}", start + 1, end, total_filtered)
        };
        self.ui.label(cx, ids!(lbl_parts_page)).set_text(cx, &page_txt);
        self.ui.widget(cx, ids!(btn_parts_prev)).set_visible(cx, page > 0);
        self.ui.widget(cx, ids!(btn_parts_next)).set_visible(cx, page < max_page);
        self.ui.widget(cx, ids!(btn_parts_scope)).set_visible(cx,
            g.units.len() > 1 && self.state.part_filter_query.trim().is_empty());
        self.ui.button(cx, ids!(btn_parts_scope)).set_text(
            cx,
            if self.state.part_show_all_units || !self.state.part_filter_query.trim().is_empty() {
                "全机"
            } else {
                "本组"
            },
        );
        let sw_scope = self.ui.widget(cx, ids!(btn_parts_scope));
        Self::style_layer_toggle(
            cx,
            &sw_scope,
            self.state.part_show_all_units || !self.state.part_filter_query.trim().is_empty(),
        );

        let part_ids = crate::ui_dsl::intake::PARTS;
        for (i, id) in part_ids.iter().enumerate() {
            if let Some(p) = filtered.get(start + i).filter(|_| browse) {
                let badge = if is_stress {
                    if let Some(fs) = self.state.fea_cache.parts.get(&p.part_id) {
                        if fs.at_risk {
                            if fs.tip_deflection_mm > fs.deflection_limit_mm {
                                format!("🔴 {:.1}mm", fs.tip_deflection_mm)
                            } else {
                                format!("🔴 {:.2}×", fs.min_fos)
                            }
                        } else {
                            format!("🟢 {:.1}×", fs.min_fos)
                        }
                    } else if self.state.fea_cache.part_errors.contains_key(&p.part_id) {
                        "⚪ 受阻".into()
                    } else if p.is_purchased() {
                        "外购".into()
                    } else {
                        "⚪ 待算".into()
                    }
                } else if p.is_purchased() {
                    if self.state.purchase_spec(&p.part_id).is_empty() {"规格待核".into()} else {"已核规格".into()}
                } else {
                    p.decision_state.short_label().into()
                };
                let txt = if multi {
                    let path = library.path(&p.part_id);
                    let short_path = if path.is_empty() {
                        "无子系统".to_owned()
                    } else if path.chars().count() <= 12 {
                        path.to_owned()
                    } else {
                        let leaf = path.rsplit('/').next().unwrap_or(path);
                        format!("…/{}", truncate_label(leaf, 10))
                    };
                    format!(
                        "{} {} · {} {}",
                        if editor.selected.contains(&p.part_id) { "☑" } else { "☐" },
                        truncate_label(self.state.member_caption(p), 13),
                        p.assigned_process.short_tag(),
                        short_path
                    )
                } else {format!(
                    "  · {}  ({})",
                    truncate_label(self.state.member_caption(p), 14),
                    badge
                )};
                self.ui.button(cx, *id).set_visible(cx, true);
                self.ui.button(cx, *id).set_text(cx, &txt);
                let w = self.ui.widget(cx, *id);
                Self::style_variant_card(
                    cx,
                    &w,
                    if multi {editor.selected.contains(&p.part_id)}else{p.part_id == self.state.selected_part_id},
                    vec4(0.32, 0.80, 0.54, 1.0),
                );
            } else {
                self.ui.button(cx, *id).set_visible(cx, false);
            }
        }

        self.ui
            .view(cx, ids!(sel_unit_card))
            .set_visible(cx, !multi && !is_stress);
        self.ui.view(cx, ids!(fea_card)).set_visible(cx, is_stress);

        if is_stress {
            let fea = &self.state.fea_cache;
            let safe = fea.all_safe;
            let fc = self.ui.widget(cx, ids!(fea_card));
            if safe {
                Self::style_box(
                    cx,
                    &fc,
                    vec4(0.11, 0.17, 0.14, 1.0),
                    vec4(0.24, 0.52, 0.36, 0.90),
                );
            } else {
                Self::style_box(
                    cx,
                    &fc,
                    vec4(0.20, 0.12, 0.13, 1.0),
                    vec4(0.68, 0.24, 0.26, 0.92),
                );
            }
            let accent_txt = if safe {
                vec4(0.45, 0.90, 0.63, 1.0)
            } else {
                vec4(0.98, 0.48, 0.46, 1.0)
            };
            let tw = self.ui.widget(cx, ids!(lbl_fea_title));
            let fw = self.ui.widget(cx, ids!(lbl_fea_fos));
            Self::style_text_color(cx, &tw, accent_txt);
            Self::style_text_color(cx, &fw, accent_txt);
            self.ui.label(cx, ids!(lbl_fea_title)).set_text(
                cx,
                &if !fea.complete && !fea.parts.is_empty() {
                    format!("局部 {} 件 · {} 风险", fea.parts.len(), fea.risk_count)
                } else if !fea.complete {
                    "逐件静载 · 未验证".into()
                } else if safe {
                    "逐件静载 · 达标".into()
                } else {
                    format!("逐件静载 · {} 件未达标", fea.risk_count)
                },
            );
            self.ui.label(cx, ids!(lbl_fea_fos)).set_text(cx, &fea.label());
            self.ui.label(cx, ids!(lbl_fea_weakest)).set_text(cx,&truncate_label(&fea.note,34));
            let mut rows_sorted: Vec<&crate::model::FeaPartStress> = fea.parts.values().collect();
            rows_sorted.sort_by(|a, b| {
                b.stress_ratio
                    .partial_cmp(&a.stress_ratio)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let show_breakdown = !rows_sorted.is_empty() || !fea.part_errors.is_empty();
            self.ui
                .label(cx, ids!(lbl_fea_breakdown))
                .set_visible(cx, show_breakdown);
            if show_breakdown {
                let mut lines: Vec<String> = rows_sorted
                    .iter()
                    .take(4)
                    .map(|p| {
                        let icon = if p.at_risk { "🔴" } else { "🟢" };
                        format!(
                            "{icon} {} · {:.2}× · {:.1}MPa · {:.2}mm",
                            truncate_label(&p.part_id, 13),
                            p.min_fos,
                            p.governing_stress_mpa,
                            p.tip_deflection_mm
                        )
                    })
                    .collect();
                if rows_sorted.len() > 4 {
                    lines.push(format!("… 其余 {} 件已求解", rows_sorted.len() - 4));
                }
                if !fea.part_errors.is_empty() {
                    lines.push(format!("⚪ {} 件几何/网格受阻（灰显）", fea.part_errors.len()));
                }
                self.ui
                    .label(cx, ids!(lbl_fea_breakdown))
                    .set_text(cx, &lines.join("\n"));
            }
            for (kg, id) in [
                (0.5f32, ids!(btn_fea_05)),
                (1.0, ids!(btn_fea_10)),
                (2.0, ids!(btn_fea_20)),
            ] {
                let w = self.ui.widget(cx, id);
                Self::style_layer_toggle(cx, &w, (self.state.fea_load_kg - kg).abs() < 0.0001);
            }
            let active_case = self.state.load_case(&self.state.selected_part_id);
            for (sc, id) in [
                ("cantilever_load", ids!(btn_fea_sc_cantilever)),
                ("torque", ids!(btn_fea_sc_torque)),
                ("fastener_clamp", ids!(btn_fea_sc_clamp)),
                ("drop_enclosure", ids!(btn_fea_sc_drop)),
            ] {
                let w = self.ui.widget(cx, id);
                Self::style_layer_toggle(cx, &w, active_case.scenario == sc);
            }
            self.ui.button(cx, ids!(btn_fea_fixed_cycle)).set_text(
                cx,
                &format!(
                    "固定: {}",
                    crate::state::cad_edit::face_label_zh(&active_case.fixed)
                ),
            );
            self.ui.button(cx, ids!(btn_fea_axis_cycle)).set_text(
                cx,
                &format!("方向: {}", active_case.force_axis.to_uppercase()),
            );
            self.ui.button(cx, ids!(btn_fea_upgrade_cnc)).set_text(
                cx,
                if !fea.complete{"重新求解"}else if safe {"满足当前载荷和变形限值"}else{"未达标件改为 CNC 并复核"},
            );
            let ub = self.ui.widget(cx, ids!(btn_fea_upgrade_cnc));
            if safe {
                Self::style_layer_toggle(cx, &ub, true);
            } else {
                Self::style_pill(
                    cx,
                    &ub,
                    vec4(0.12, 0.21, 0.34, 1.0),
                    vec4(0.32, 0.60, 0.96, 0.95),
                    vec4(0.70, 0.86, 1.0, 1.0),
                );
            }
        } else if let Some(u) = self.state.active_unit() {
            let lock_lbl = if u.locked_indivisible {
                "不可分整体 🔒"
            } else {
                "可拆分编组"
            };
            self.ui.label(cx, ids!(lbl_sel_unit_title)).set_text(
                cx,
                &format!("{} · {}", truncate_label(&u.display_name, 14), lock_lbl),
            );
            self.ui.label(cx, ids!(lbl_sel_unit_desc)).set_text(
                cx,
                &if !g.unit_priced(u) {
                    format!("{} 件组成 · 含无效实体，请先修复后再核价。",u.total_count)
                } else {format!(
                    "{} 件组成 · 工艺 {} · 单台预估 ¥{} · 交付时整组统一输出。",
                    u.total_count,
                    u.process.display_label(),
                    format_cny(u.unit_cost_cny)
                )},
            );
        }

        // Phase 6 & 7: Direct CAD, Parametric Feature Tree & 3D Measurement card sync
        let feat_cnt = self
            .state
            .phase7
            .feature_trees
            .get(&self.state.selected_part_id)
            .map_or(0, |t| t.nodes.iter().filter(|n| !n.suppressed).count());
        let dcad_hdr = if feat_cnt > 0 {
            format!("直接建模与 3D 测量 · {feat_cnt} 特征")
        } else {
            "直接建模与 3D 测量".to_string()
        };
        self.ui.label(cx, ids!(lbl_dcad_hdr)).set_text(cx, &dcad_hdr);
        let dcad_txt = if self.state.last_dcad_summary.is_empty() {
            format!(
                "已选 {} · 可直接测量尺寸/壁厚、碰撞高亮、纯 Rust 建模或导出解析 B-Rep STEP。",
                truncate_label(&self.state.selected_part_id, 18)
            )
        } else {
            self.state.last_dcad_summary.clone()
        };
        self.ui
            .label(cx, ids!(lbl_dcad_summary))
            .set_text(cx, &dcad_txt);
        let kin_running =
            self.state.phase7.job_active && self.state.phase7.job_label.contains("运动学");
        self.ui
            .button(cx, ids!(btn_dcad_cancel))
            .set_visible(cx, self.state.phase7.job_active && !kin_running);
        self.ui
            .button(cx, ids!(btn_dcad_undo))
            .set_enabled(cx, !self.state.undo_stack.is_empty() && !self.state.phase7.job_active);
        let hit_active = !self.state.last_interference_parts.is_empty();
        self.ui.button(cx, ids!(btn_dcad_interference)).set_text(
            cx,
            if hit_active { "💥 清除红显" } else { "💥 碰撞" },
        );
        let iw = self.ui.widget(cx, ids!(btn_dcad_interference));
        Self::style_layer_toggle(cx, &iw, hit_active);

        let ruler_on = self.state.phase8.ruler_pick_mode;
        let ruler_has_pins = self.state.phase8.ruler_pin_a.is_some();
        self.ui.button(cx, ids!(btn_dcad_ruler)).set_text(
            cx,
            if ruler_on && !ruler_has_pins {
                "📐 测距中…"
            } else if ruler_has_pins {
                "📐 清除标尺"
            } else {
                "📐 3D标尺"
            },
        );
        let rw_btn = self.ui.widget(cx, ids!(btn_dcad_ruler));
        Self::style_layer_toggle(cx, &rw_btn, ruler_on || ruler_has_pins);

        // Phase 8: Visual Interactive Parametric Feature Tree sync
        let feats = self.state.active_part_features();
        let has_feats = !feats.is_empty();
        self.ui
            .view(cx, ids!(feat_tree_box))
            .set_visible(cx, has_feats);
        if has_feats {
            let sel_idx = self
                .state
                .phase8
                .selected_feature_idx
                .min(feats.len() - 1);
            let sel_sup = feats[sel_idx].suppressed;
            self.ui
                .button(cx, ids!(btn_feat_toggle))
                .set_text(cx, if sel_sup { "👁 恢复" } else { "👁 抑制" });
            let feat_row_ids = [
                ids!(btn_feat_0),
                ids!(btn_feat_1),
                ids!(btn_feat_2),
                ids!(btn_feat_3),
            ];
            for (idx, rid) in feat_row_ids.iter().enumerate() {
                if let Some(node) = feats.get(idx) {
                    let chk = if node.suppressed { "☐ [抑制]" } else { "☑" };
                    let txt = format!(
                        "{chk} #{} {}",
                        node.id,
                        truncate_label(&node.summary, 20)
                    );
                    self.ui.button(cx, *rid).set_visible(cx, true);
                    self.ui.button(cx, *rid).set_text(cx, &txt);
                    let w = self.ui.widget(cx, *rid);
                    let accent = if node.suppressed {
                        vec4(0.55, 0.58, 0.65, 1.0)
                    } else {
                        vec4(0.36, 0.72, 1.0, 1.0)
                    };
                    Self::style_variant_card(cx, &w, idx == sel_idx, accent);
                } else {
                    self.ui.button(cx, *rid).set_visible(cx, false);
                }
            }
        }

        // Phase 7: URDF Multi-Joint Kinematics & Dynamic Collision Sweep Card
        let is_urdf = self
            .state
            .graph
            .as_ref()
            .is_some_and(|g| {
                let s = g.source_path.to_ascii_lowercase();
                s.ends_with(".urdf") || s.ends_with(".xml")
            });
        if is_urdf && self.state.phase7.kinematics.is_none() {
            let _ = self.state.ensure_urdf_kinematics();
        }
        let has_joints = self
            .state
            .phase7
            .kinematics
            .as_ref()
            .is_some_and(|m| !m.movable_joints().is_empty());
        self.ui
            .view(cx, ids!(kinematics_card))
            .set_visible(cx, has_joints && !multi);
        if has_joints {
            if let Some(j) = self.state.active_kinematics_joint() {
                let total_j = self
                    .state
                    .phase7
                    .kinematics
                    .as_ref()
                    .map_or(1, |m| m.movable_joints().len());
                let q = self
                    .state
                    .phase7
                    .joint_angles
                    .get(&j.name)
                    .copied()
                    .unwrap_or(0.0);
                self.ui.label(cx, ids!(lbl_kin_joint)).set_text(
                    cx,
                    &format!(
                        "{}/{total_j} {} · {}",
                        self.state.phase7.selected_joint_idx + 1,
                        truncate_label(&j.name, 14),
                        j.display_value(q)
                    ),
                );
                let ratio_approx = if q.abs() < 1e-5 {
                    0.0
                } else if q < 0.0 && j.lower.abs() > 1e-6 {
                    -(q / j.lower).clamp(0.0, 1.0)
                } else if q > 0.0 && j.upper.abs() > 1e-6 {
                    (q / j.upper).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                for (target_r, bid) in [
                    (-1.0f64, ids!(btn_kin_m100)),
                    (-0.5, ids!(btn_kin_m50)),
                    (0.0, ids!(btn_kin_0)),
                    (0.5, ids!(btn_kin_p50)),
                    (1.0, ids!(btn_kin_p100)),
                ] {
                    let w = self.ui.widget(cx, bid);
                    Self::style_layer_toggle(cx, &w, (ratio_approx - target_r).abs() < 0.12);
                }
            }
            let running = self.state.phase7.job_active;
            self.ui
                .button(cx, ids!(btn_kin_sweep))
                .set_enabled(cx, !running);
            self.ui.button(cx, ids!(btn_kin_sweep)).set_text(
                cx,
                &if kin_running {
                    let sec = self.state.async_job_elapsed_secs().unwrap_or(0);
                    format!("⏳ 扫描 ({sec}s)…")
                } else {
                    "🤖 碰撞扫描".to_string()
                },
            );
            let pfea_on = self.state.phase8.pose_fea_badge.is_some();
            let kfw = self.ui.widget(cx, ids!(btn_kin_fea));
            Self::style_layer_toggle(cx, &kfw, pfea_on);
            self.ui
                .button(cx, ids!(btn_kin_cancel))
                .set_visible(cx, kin_running);
            let has_worst = self
                .state
                .phase7
                .last_sweep
                .as_ref()
                .is_some_and(|s| !s.worst_colliding_parts.is_empty());
            let show_worst = has_worst && !running;
            self.ui
                .button(cx, ids!(btn_kin_worst))
                .set_visible(cx, show_worst);
            self.ui
                .button(cx, ids!(btn_kin_worst))
                .set_enabled(cx, show_worst);
            if show_worst {
                let ww = self.ui.widget(cx, ids!(btn_kin_worst));
                Self::style_pill(
                    cx,
                    &ww,
                    vec4(0.32, 0.11, 0.14, 1.0),
                    vec4(0.86, 0.28, 0.34, 0.95),
                    vec4(1.0, 0.78, 0.80, 1.0),
                );
            }
            let ksum = if self.state.phase7.kinematics_summary.is_empty() {
                format!(
                    "已加载 {} 个活动关节 · 点击下方百分比实时驱动 3D 机械臂或扫描碰撞。",
                    self.state
                        .phase7
                        .kinematics
                        .as_ref()
                        .map_or(0, |m| m.movable_joints().len())
                )
            } else {
                self.state.phase7.kinematics_summary.clone()
            };
            self.ui.label(cx, ids!(lbl_kin_summary)).set_text(cx, &ksum);
        }
    }

    pub(super) fn sync_wb_allocate(&mut self, cx: &mut Cx) {
        let Some(g) = &self.state.graph else {
            return;
        };
        let tco = &self.state.tco_cache;
        self.ui.label(cx, ids!(lbl_alloc_batch)).set_text(
            cx,
            &format!("{} → {} 台", self.state.batch_qty, self.state.advisor_goal.scale_batch.max(self.state.batch_qty)),
        );

        let batches = [
            (50u32, ids!(btn_batch_50)),
            (200, ids!(btn_batch_200)),
            (1000, ids!(btn_batch_1000)),
            (5000, ids!(btn_batch_5000)),
        ];
        for (q, id) in batches {
            let w = self.ui.widget(cx, id);
            Self::style_variant_card(
                cx,
                &w,
                self.state.batch_qty == q,
                vec4(0.31, 0.80, 0.54, 1.0),
            );
        }

        self.ui.button(cx, ids!(btn_adv_scenario)).set_text(
            cx,
            &format!("工况：{} ▾", self.state.advisor_goal.scenario.label()),
        );
        self.ui.button(cx, ids!(btn_adv_surface)).set_text(
            cx,
            &format!("外观：{} ▾", self.state.advisor_goal.surface_grade.label()),
        );

        let excluded=self.state.advisor_goal.locked_part_ids.contains(&self.state.selected_part_id);
        self.ui.button(cx,ids!(btn_adv_lock)).set_text(cx,if excluded {"允许优化"}else{"排除当前件"});
        let price=self.state.advisor_goal.budget_cap_cny;
        let issue=self.state.allocation_issue();
        let over=tco.unpriced==0 && price>0. && tco.active_unit_tco_cny>price;
        let label=if price==0. {"未设置预算".into()}else{
            let status=if over {"当前超支"}else if issue.is_some() || tco.unpriced>0 {"待复核"}else {"当前未超支"};
            format!("上限 ¥{} · {status}",format_cny(price))
        };
        self.ui.label(cx,ids!(lbl_alloc_budget)).set_text(cx,&label);
        Self::style_text_color(cx,&self.ui.widget(cx,ids!(lbl_alloc_budget)),if issue.is_some() || over {
            vec4(1.,0.72,0.44,1.)
        } else {vec4(0.83,0.87,0.91,1.)});
        self.ui.label(cx,ids!(lbl_alloc_safety)).set_text(cx,&format!("固定 {} 件 · {}",
            self.state.advisor_goal.locked_part_ids.len(),self.state.active_part().map_or(String::new(),|p|abbreviate_name(&p.part_id))));
        let mdo=self.state.current_report("mdo_recommend_process_mix");
        let pending=self.state.engineering_pending("mdo_recommend_process_mix");
        self.ui.button(cx,ids!(btn_adv_apply_mix)).set_text(cx,if pending {"正在计算可行方案…"} else {"计算并预览可行方案"});

        let reviewed=self.state.trade_scores();
        // 6-Dim Coupled Process Matrix
        self.ui
            .label(cx, ids!(lbl_adv_score))
            .set_text(cx, &if let Some((s,_))=reviewed{format!("预览 {s:.1}/100")}else if let Some(report)=mdo {format!("推荐 {:.1}/100",report["overall_composite_score"].as_f64().unwrap_or(0.))}
                else {"预估 · 待核对".into()});
        let dim_names = ["力学强度", "细节精度", "装配兼容", "全期成本", "交付速度", "防废品率"];
        let dim_ids = [
            ids!(lbl_dim_0),
            ids!(lbl_dim_1),
            ids!(lbl_dim_2),
            ids!(lbl_dim_3),
            ids!(lbl_dim_4),
            ids!(lbl_dim_5),
        ];
        for (i, id) in dim_ids.iter().enumerate() {
            self.ui
                .label(cx, *id)
                .set_text(cx, &format!("{} {}", dim_names[i],
                    reviewed.map(|(_,v)|v[i]).or_else(||mdo.and_then(|v|v["dim_averages_6"][i].as_f64())).map_or_else(||"—".into(),|v|format!("{v:.0}"))));
        }

        let (head,low,high)=if let Some(v)=mdo {
            let chart=self.state.trade_plot();
            let front=v["frontier"].as_array().map(|a|a.as_slice()).unwrap_or_default();
            let label=|name:&str,p:Option<&serde_json::Value>|p.map(|r|
                format!("{name} · ¥{:.2} / {:.1} 分",r[0].as_f64().unwrap_or(0.),r[1].as_f64().unwrap_or(0.))).unwrap_or_default();
            let eliminated=v["parts"].as_array().map_or(0,|parts|parts.iter().map(|p|p["eliminated"].as_array().map_or(0,|a|a.len())).sum::<usize>());
            let sample=if v["sampled"]==true {"采样"}else{"可行"};
            if chart.axis==TradeAxis::Displacement{
                let disp=|name:&str,p:Option<&[f64;2]>|p.map(|r|format!("{name} · ¥{:.2} / {:.4} mm",r[0],r[1])).unwrap_or_default();
                (format!("刚度 · {sample} {} 组 · 排除 {eliminated} 项",chart.points.len()),
                    disp("最低成本",chart.points.first()),disp("最小位移",chart.points.last()))
            }else{
                (format!("综合 · {sample} {} 组 · 排除 {eliminated} 项",front.len()),
                    label("最低成本",front.first()),label("最高评分",front.last()))
            }
        }else if let Some(error)=issue{
            ("未采用建议".into(),truncate_label(error,32),"保留当前分配".into())
        }else{
            ("工艺约束".into(),"预算填 0 取消上限 · 空白保留现值".into(),"排除件保持当前工艺，锁定单元整体分配".into())
        };
        Self::style_text_color(cx,&self.ui.widget(cx,ids!(lbl_adv_elim_hdr)),if mdo.is_some(){
            vec4(0.46,0.92,0.65,1.)
        }else if issue.is_some(){vec4(1.,0.64,0.39,1.)}else{vec4(0.86,0.89,0.94,1.)});
        self.ui.label(cx,ids!(lbl_adv_elim_hdr)).set_text(cx,&head);
        self.ui.label(cx,ids!(lbl_adv_elim_0)).set_text(cx,&low);
        self.ui.label(cx,ids!(lbl_adv_elim_1)).set_text(cx,&high);
        self.ui
            .label(cx, ids!(lbl_alloc_parts_cnt))
            .set_text(cx, &if tco.unpriced>0 {format!("当前 {} 件 · {} 件待估",g.rollup.total_parts,tco.unpriced)}
                else {format!("当前 {} 件 · ¥{}", g.rollup.total_parts, format_cny(tco.active_unit_tco_cny))});
        self.ui.label(cx, ids!(lbl_alloc_top2)).set_text(cx, "");

        let strats = [
            (GlobalStrategy::ZeroMold, ids!(btn_strat_zero), vec4(0.92, 0.62, 0.24, 1.0)),
            (GlobalStrategy::HybridOptimal, ids!(btn_strat_hybrid), vec4(0.31, 0.80, 0.54, 1.0)),
            (GlobalStrategy::AllSteel, ids!(btn_strat_steel), vec4(0.34, 0.64, 0.98, 1.0)),
        ];
        for ((s,id,col),enabled) in strats.into_iter().zip(tco.available) {
            self.ui.button(cx,id).set_enabled(cx,enabled);
            let w = self.ui.widget(cx, id);
            Self::style_variant_card(cx, &w, self.state.strategy == s, col);
        }

        let rows = g.units_sorted_by_cost();
        self.ui.label(cx, ids!(lbl_alloc_top2)).set_text(cx, "");

        // Render exactly the same ranked manufacturing units the action handlers select.
        let cards = crate::ui_dsl::allocate::CARDS;
        let pages=rows.len().div_ceil(cards.len()).max(1);
        let page=self.state.allocation_page.min(pages-1);
        self.state.allocation_page=page;
        self.ui.view(cx,ids!(alloc_pages)).set_visible(cx,pages>1);
        self.ui.label(cx,ids!(alloc_number)).set_text(cx,&format!("第 {} / {pages} 页",page+1));
        self.ui.button(cx,ids!(alloc_prev)).set_enabled(cx,page>0);
        self.ui.button(cx,ids!(alloc_next)).set_enabled(cx,page+1<pages);
        self.allocation_ids.clear();
        for (i, (cid, nid, pid, costid, subid)) in cards.iter().enumerate() {
            if let Some((pos,b,share)) = rows.get(page*cards.len()+i) {
                self.allocation_ids.push(b.unit_id.clone());
                self.ui.view(cx,*cid).set_visible(cx,true);
                let lock=if b.locked_indivisible {" · 锁"} else {""};
                self.ui.button(cx,*nid).set_text(cx,&format!("{}{lock}",unit_label(*pos,&b.display_name)));
                self.ui.button(cx,*pid).set_text(cx,if g.mixed(b) {"混合"} else {b.process.short_tag()});
                self.ui.button(cx,*pid).set_enabled(cx, self.state.next_unit_process(b).is_some());
                let c = b.process.rgba();
                Self::style_text_color(cx, &self.ui.widget(cx, *costid), vec4(c[0], c[1], c[2], 1.0));
                let pw = self.ui.widget(cx, *pid);
                Self::style_pill(
                    cx,
                    &pw,
                    vec4(c[0] * 0.24, c[1] * 0.24, c[2] * 0.24, 1.0),
                    vec4(c[0], c[1], c[2], 0.85),
                    vec4(0.96, 0.98, 1.0, 1.0),
                );
                self.ui
                    .label(cx, *costid)
                    .set_text(cx, &if g.unit_priced(b) {format!("¥{}", format_cny(b.unit_cost_cny))} else {"待估".into()});
                let tool_note = if b.tooling_cost_cny > 0.0 {
                    format!(" · 模费 {}", format_wan(b.tooling_cost_cny))
                } else {
                    " · 0 模费".to_string()
                };
                self.ui.label(cx, *subid).set_text(
                    cx,
                    &if tco.unpriced>0 {format!("{} 件 · 整机需复核",b.total_count)}
                    else {format!("{} 件 · 占 {}%{tool_note}", b.total_count, share)},
                );
                let cw = self.ui.widget(cx, *cid);
                if b.process == crate::model::ProcessKind::SlsMjf {
                    Self::style_box(
                        cx,
                        &cw,
                        vec4(0.11, 0.22, 0.23, 1.0),
                        vec4(0.18, 0.72, 0.72, 0.85),
                    );
                } else {
                    Self::style_box(
                        cx,
                        &cw,
                        vec4(0.16, 0.165, 0.195, 1.0),
                        vec4(0.24, 0.25, 0.30, 1.0),
                    );
                }
            } else {
                self.ui.view(cx, *cid).set_visible(cx, false);
            }
        }
    }
}
