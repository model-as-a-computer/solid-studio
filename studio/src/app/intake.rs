//! Import and allocation workbenches.
use super::*;

impl App {
    pub(super) fn sync_wb_import(&mut self, cx: &mut Cx) {
        let Some(g) = &self.state.graph else {
            return;
        };
        let active_uid = self.state.expanded_unit_id.as_str();
        let has_hardware=self.state.find_tiny_hardware_part().is_some();
        let jump=self.ui.button(cx,ids!(btn_jump_tiny));
        jump.set_enabled(cx,has_hardware);
        jump.set_text(cx,if has_hardware{"查看最小外购件"}else{"未识别到外购件"});
        let active_locked = g
            .units
            .iter()
            .find(|u| u.unit_id == active_uid)
            .is_some_and(|u| u.locked_indivisible);
        self.ui.button(cx, ids!(btn_wb_lock)).set_text(
            cx,
            if active_locked { "🔓 解锁单元" } else { "🔒 锁定单元" },
        );

        self.ui.label(cx, ids!(lbl_imp_prog)).set_text(
            cx,
            &format!(
                "{}/{} ({}%)",
                g.rollup.committed_parts, g.rollup.total_parts, g.rollup.progress_pct
            ),
        );
        self.ui.label(cx, ids!(lbl_imp_meta)).set_text(
            cx,
            &format!(
                "{} 组制造单元 · {} 组不可分 · 单台 ¥{}",
                g.rollup.unit_count,
                g.rollup.locked_atomic_count,
                format_cny(self.state.tco_cache.active_unit_tco_cny)
            ),
        );

        let unit_ids = [
            ids!(unit_btn_0),
            ids!(unit_btn_1),
            ids!(unit_btn_2),
            ids!(unit_btn_3),
            ids!(unit_btn_4),
        ];
        let pages=g.units.len().div_ceil(unit_ids.len()).max(1);
        let page=self.state.unit_page.min(pages-1);
        self.state.unit_page=page;
        self.ui.view(cx,ids!(unit_pages)).set_visible(cx,pages>1);
        self.ui.label(cx,ids!(unit_hint)).set_visible(cx,pages==1);
        self.ui.label(cx,ids!(unit_number)).set_text(cx,&format!("{} / {pages}",page+1));
        self.ui.button(cx,ids!(unit_prev)).set_enabled(cx,page>0);
        self.ui.button(cx,ids!(unit_next)).set_enabled(cx,page+1<pages);
        self.import_ids.clear();
        for (i, id) in unit_ids.iter().enumerate() {
            let pos=page*unit_ids.len()+i;
            if let Some(u) = g.units.get(pos) {
                self.import_ids.push(u.unit_id.clone());
                let lock = if u.locked_indivisible { "🔒 " } else { "▸ " };
                let txt = format!(
                    "{}{} · {} {}/{} · ¥{}",
                    lock,
                    unit_label(pos,&u.display_name),
                    u.process.short_tag(),
                    u.committed_count,
                    u.total_count,
                    format_cny(u.unit_cost_cny)
                );
                self.ui.button(cx, *id).set_visible(cx, true);
                self.ui.button(cx, *id).set_text(cx, &txt);
                let w = self.ui.widget(cx, *id);
                let c = u.process.rgba();
                Self::style_variant_card(
                    cx,
                    &w,
                    u.unit_id == active_uid,
                    vec4(c[0], c[1], c[2], 1.0),
                );
            } else {
                self.ui.button(cx, *id).set_visible(cx, false);
            }
        }

        let filtered = self.state.filtered_import_parts();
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

        let part_ids = [
            ids!(part_btn_0),
            ids!(part_btn_1),
            ids!(part_btn_2),
            ids!(part_btn_3),
            ids!(part_btn_4),
            ids!(part_btn_5),
            ids!(part_btn_6),
            ids!(part_btn_7),
        ];
        for (i, id) in part_ids.iter().enumerate() {
            if let Some(p) = filtered.get(start + i) {
                let badge = if p.is_purchased() {
                    if self.state.purchase_spec(&p.part_id).is_empty() {"规格待核"} else {"已核规格"}
                } else {
                    p.decision_state.short_label()
                };
                let txt = format!(
                    "  · {}  ({})",
                    truncate_label(self.state.member_caption(p), 16),
                    badge
                );
                self.ui.button(cx, *id).set_visible(cx, true);
                self.ui.button(cx, *id).set_text(cx, &txt);
                let w = self.ui.widget(cx, *id);
                Self::style_variant_card(
                    cx,
                    &w,
                    p.part_id == self.state.selected_part_id,
                    vec4(0.32, 0.80, 0.54, 1.0),
                );
            } else {
                self.ui.button(cx, *id).set_visible(cx, false);
            }
        }

        let is_stress = g.color_mode == ColorCodeMode::StressHeatmap;
        self.ui
            .view(cx, ids!(sel_unit_card))
            .set_visible(cx, !is_stress);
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
                &if !fea.complete{"逐件静载 · 未验证".into()}else if safe {"逐件静载 · 达标".into()}
                    else{format!("逐件静载 · {} 件未达标",fea.risk_count)},
            );
            self.ui.label(cx, ids!(lbl_fea_fos)).set_text(cx, &fea.label());
            self.ui.label(cx, ids!(lbl_fea_weakest)).set_text(cx,&truncate_label(&fea.note,31));
            for (kg, id) in [
                (0.5f32, ids!(btn_fea_05)),
                (1.0, ids!(btn_fea_10)),
                (2.0, ids!(btn_fea_20)),
            ] {
                let w = self.ui.widget(cx, id);
                Self::style_layer_toggle(cx, &w, (self.state.fea_load_kg - kg).abs() < 0.0001);
            }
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
                &format!(
                    "{} 件组成 · 工艺 {} · 单台预估 ¥{} · 交付时整组统一输出。",
                    u.total_count,
                    u.process.display_label(),
                    format_cny(u.unit_cost_cny)
                ),
            );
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
        let over=price>0. && tco.active_unit_tco_cny>price;
        let label=if price==0. {"未设置预算".into()}else{
            let status=if over {"当前超支"}else if issue.is_some() {"待复核"}else {"当前未超支"};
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
            .set_text(cx, &format!("当前 {} 件 · ¥{}", g.rollup.total_parts, format_cny(tco.active_unit_tco_cny)));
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
        let cards = [
            (ids!(alloc_card_0), ids!(alloc_name_0), ids!(btn_alloc_proc_0), ids!(alloc_cost_0), ids!(alloc_sub_0)),
            (ids!(alloc_card_1), ids!(alloc_name_1), ids!(btn_alloc_proc_1), ids!(alloc_cost_1), ids!(alloc_sub_1)),
            (ids!(alloc_card_2), ids!(alloc_name_2), ids!(btn_alloc_proc_2), ids!(alloc_cost_2), ids!(alloc_sub_2)),
            (ids!(alloc_card_3), ids!(alloc_name_3), ids!(btn_alloc_proc_3), ids!(alloc_cost_3), ids!(alloc_sub_3)),
            (ids!(alloc_card_4), ids!(alloc_name_4), ids!(btn_alloc_proc_4), ids!(alloc_cost_4), ids!(alloc_sub_4)),
            (ids!(alloc_card_5), ids!(alloc_name_5), ids!(btn_alloc_proc_5), ids!(alloc_cost_5), ids!(alloc_sub_5)),
        ];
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
                    .set_text(cx, &format!("¥{}", format_cny(b.unit_cost_cny)));
                let tool_note = if b.tooling_cost_cny > 0.0 {
                    format!(" · 模费 {}", format_wan(b.tooling_cost_cny))
                } else {
                    " · 0 模费".to_string()
                };
                self.ui.label(cx, *subid).set_text(
                    cx,
                    &format!("{} 件 · 占 {}%{tool_note}", b.total_count, share),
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
