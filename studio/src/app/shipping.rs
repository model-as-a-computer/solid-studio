//! Delivery views and the shared review strip.
use super::*;

impl App {
    pub(super) fn sync_wb_ship(&self, cx: &mut Cx) {
        if self.state.graph.is_none(){return;}
        let inspection=self.state.graph.as_ref().is_some_and(|g|g.invalid_solids()>0);
        let (release_ok, release_msg) = self.state.can_release_production_pack();
        self.ui.label(cx, ids!(lbl_ship_hdr)).set_text(
            cx,
            if inspection {"仅供检查 · 禁止生产"} else if release_ok {
                "✓ 当前版本检查通过"
            } else {
                "交付草稿 · 未发布"
            },
        );
        self.ui.label(cx, ids!(lbl_ship_sub)).set_text(cx, &release_msg);
        let ready=self.state.last_delivery.as_ref().filter(|_|!self.state.delivery_stale && !self.state.exporting_in_progress);
        for (i,id) in crate::ui_dsl::ship::GATES.iter().enumerate(){
            let (caption,shade)=match ready.and_then(|d|d.gates.get(i)){
                Some((label,true))=>(format!("✓ {label}"),vec4(0.45,0.90,0.63,1.)),
                Some((label,false))=>(format!("× {label}"),vec4(0.99,0.61,0.48,1.)),
                None=>(format!("· G{} 待验",i+1),vec4(0.62,0.70,0.77,1.)),
            };
            self.ui.label(cx,*id).set_text(cx,&caption);
            Self::style_text_color(cx,&self.ui.widget(cx,*id),shade);
        }
        let robot=self.state.robot_source();
        self.ui.view(cx,ids!(ship_robot_card)).set_visible(cx,robot);
        self.ui.view(cx,ids!(ship_printer_card)).set_visible(cx,!inspection);
        if robot{
            self.ui.label(cx,ids!(lbl_ship_robot)).set_text(cx,&self.state.criteria_caption());
            self.ui.button(cx,ids!(btn_ship_criteria)).set_text(cx,
                if ready.is_some_and(|d|d.acceptance.is_some()){"查看验收明细"}else{"整机验收要求"});
            self.ui.button(cx,ids!(btn_ship_robot)).set_visible(cx,ready.is_some());
        }
        let note=ready.map_or_else(String::new,|d|d.issues.join("\n"));
        self.ui.label(cx,ids!(ship_detail)).set_text(cx,&note);
        self.ui.widget(cx,ids!(ship_detail)).set_visible(cx,!note.is_empty());
        self.ui.label(cx, ids!(lbl_ship_yield_cost)).set_text(
            cx,
            &format!(
                "{} · {}",
                ready.map(|d|d.sample_summary.clone()).unwrap_or_else(||self.state.physical_fit.yield_label()),
                if inspection {"仅供检查 · 修复后核价".to_string()}
                else {format!("单台 ¥{}",format_cny(self.state.tco_cache.active_unit_tco_cny))}
            ),
        );
        self.ui
            .button(cx, ids!(btn_ship_commit_all))
            .set_visible(cx, !inspection && self.state.needs_confirmation());
        self.ui.button(cx, ids!(btn_ship_export)).set_enabled(cx, !self.state.printer_job.active);
        self.ui.button(cx, ids!(btn_ship_export)).set_text(
            cx,
            if inspection {"生成检查报告"} else if release_ok {
                "重新生成并校验"
            } else {
                "生成交付包并检查门禁"
            },
        );

        let display_buckets = self.state.ship_display_buckets();
        let rows = crate::ui_dsl::ship::ROWS;
        for (i, id) in rows.iter().enumerate() {
            if let Some(b) = display_buckets.get(i).filter(|b| b.part_count > 0) {
                let mark = if i == self.state.selected_ship_bucket { "▸ " } else { "· " };
                self.ui.button(cx, *id).set_visible(cx, true);
                self.ui.button(cx, *id).set_text(
                    cx,
                    &format!(
                        "{}0{} {} [{}件] {}",
                        mark,
                        i + 1,
                        truncate_label(&b.label, 10),
                        b.part_count,
                        if inspection {"待估".to_string()} else {format!("¥{}",format_cny(b.unit_cost_cny))}
                    ),
                );
            } else {
                self.ui.button(cx, *id).set_visible(cx, false);
            }
        }
        for &cid in crate::ui_dsl::ship::CATEGORIES {
            self.ui.widget(cx, cid).set_visible(cx, false);
            self.ui.label(cx, cid).set_text(cx, "");
        }
        let show_deliv_card = self.state.exporting_in_progress || ready.is_some();
        self.ui.view(cx, ids!(ship_deliv_card)).set_visible(cx, show_deliv_card);
        if self.state.exporting_in_progress {
            self.ui
                .label(cx, ids!(lbl_ship_total_badge))
                .set_text(cx, "生成中…");
            self.ui
                .label(cx, ids!(lbl_ship_export_detail))
                .set_text(cx, "等待引擎生成当前版本文件并复核清单…");
        } else if let Some(d) = self.state.last_delivery.as_ref().filter(|_|!self.state.delivery_stale) {
            let kb_total = d.total_bytes as f64 / 1024.0;
            let size_lbl = if kb_total >= 1024.0 {
                format!("{} 份 · {:.2} MB", d.total_files, kb_total / 1024.0)
            } else {
                format!("{} 份 · {:.0} KB", d.total_files, kb_total)
            };
            self.ui
                .label(cx, ids!(lbl_ship_total_badge))
                .set_text(cx, &size_lbl);
            let cat_ids = crate::ui_dsl::ship::CATEGORIES;
            for (i, cid) in cat_ids.iter().enumerate() {
                if let Some(c) = d.categories.get(i) {
                    let kb = c.total_bytes as f64 / 1024.0;
                    let sz = if kb >= 1024.0 {
                        format!("{:.1} MB", kb / 1024.0)
                    } else {
                        format!("{:.1} KB", kb)
                    };
                    let mark = if c.validated { "✓" } else { "·" };
                    self.ui.widget(cx, *cid).set_visible(cx, true);
                    self.ui.label(cx, *cid).set_text(
                        cx,
                        &format!("{mark} {} ({}) · {} 份 · {sz}", c.label_zh, c.ext_tag, c.file_count),
                    );
                    let w = self.ui.widget(cx, *cid);
                    Self::style_text_color(
                        cx,
                        &w,
                        if c.validated {
                            vec4(0.45, 0.90, 0.63, 1.0)
                        } else {
                            vec4(0.72, 0.75, 0.82, 1.0)
                        },
                    );
                }
            }
            self.ui.label(cx, ids!(lbl_ship_export_detail)).set_text(
                cx,
                &d.archive.as_ref().map_or_else(||format!("草稿目录 {}",crate::paths::output_location(&d.out_dir)),
                    |(p,_)|format!("已复核 ZIP · {}",crate::paths::output_location(p))),
            );
        } else {
            self.ui
                .label(cx, ids!(lbl_ship_total_badge))
                .set_text(cx, "待生成");
            self.ui
                .label(cx, ids!(lbl_ship_export_detail))
                .set_text(cx, "请为当前设计生成交付包。");
        }

        // 3D Printer Dispatch Queue UI
        for (prof, id) in [
            (PrinterProfile::BambuX1C, ids!(btn_prn_bambu)),
            (PrinterProfile::FormlabsForm4, ids!(btn_prn_form4)),
            (PrinterProfile::UnionTechSla, ids!(btn_prn_union)),
        ] {
            let w = self.ui.widget(cx, id);
            self.ui.button(cx, id).set_enabled(cx, !self.state.printer_job.active && self.state.printer_job.status != "pending");
            Self::style_layer_toggle(cx, &w, self.state.printer_profile == prof);
        }
        let pj = &self.state.printer_job;
        let compatible=!self.state.printer_profile.is_sla() && self.state.last_delivery.as_ref().is_some_and(|d|
            d.categories.iter().any(|c|c.key=="fdm" && c.file_count>0 && c.validated));
        let dispatch=self.ui.button(cx,ids!(btn_ship_dispatch_print));
        dispatch.set_enabled(cx,release_ok && compatible && pj.status!="pending" && !pj.active);
        dispatch.set_visible(cx,!pj.active);
        let playing=matches!(pj.status.as_str(),"running"|"warming");
        let paused=pj.status=="paused";
        let runnable=release_ok && !self.state.printer_profile.is_sla() && matches!(pj.status.as_str(),"queued"|"finished"|"cancelled");
        self.ui.view(cx,ids!(virtual_bar)).set_visible(cx, runnable || playing || paused);
        let start=self.ui.button(cx,ids!(btn_virtual_run));
        start.set_visible(cx,runnable);
        start.set_text(cx,if pj.status=="queued"{"开始虚拟打印 · 20×"}else{"重新演练 · 20×"});
        for id in [ids!(btn_virtual_pause),ids!(btn_virtual_end),ids!(btn_virtual_stop)] {
            let control=self.ui.button(cx,id);
            control.set_visible(cx,playing || paused);
            control.set_enabled(cx,!self.state.virtual_pending());
        }
        self.ui.button(cx,ids!(btn_virtual_end)).set_visible(cx,playing);
        self.ui.button(cx,ids!(btn_virtual_pause)).set_text(cx,if paused{"继续"}else{"暂停"});
        for id in [ids!(btn_prn_bambu),ids!(btn_prn_form4),ids!(btn_prn_union)] {
            self.ui.button(cx,id).set_enabled(cx,!pj.active && pj.status!="pending");
        }
        dispatch.set_text(cx,if pj.status=="pending"{"正在核对虚拟队列回执…"}
            else if !release_ok{"交付包通过校验后可用"}
            else if !compatible{"当前机型没有匹配的交付件"}
            else{"校验并加入虚拟打印队列"});
        let status=match pj.status.as_str() {
            "queued"=>format!("虚拟队列 · #{}",pj.queue_depth),
            "running"|"warming"|"paused"=>"演练 · 20×".into(),
            "checking"|"preparing"=>"正在准备".into(),
            "finished"=>"虚拟完成".into(),
            "cancelled"=>"演练已停止".into(),
            "pending"=>"等待回执".into(),
            "rejected"=>"未下发".into(),
            _=>"虚拟队列".into()
        };
        self.ui.label(cx,ids!(lbl_print_status)).set_text(cx,&status);
        let details=if !self.state.virtual_detail().is_empty() {
            format!("{} · {:.1} g\n{}",truncate_label(&pj.file_label,22),pj.est_material_g,self.state.virtual_detail())
        } else if pj.status=="queued" {
            format!("{} · {} 层 · 预计 {:.0} min\n{}", truncate_label(&pj.file_label,16),
                pj.layer_count,pj.est_duration_min,self.state.printer_dispatch_ack)
        } else {
            format!("{} · {}",self.state.printer_profile.short_label(),self.state.printer_dispatch_ack)
        };
        self.ui.label(cx,ids!(lbl_print_detail)).set_text(cx,&details);

        // Phase 5: Sync 2D GD&T, Full-Format Interop, Factory Pack & Real LAN Printer Link UI
        let p5 = &self.state.phase5;
        for (ra, id) in [
            (1.6_f32, ids!(btn_gdt_ra16)),
            (3.2_f32, ids!(btn_gdt_ra32)),
            (6.3_f32, ids!(btn_gdt_ra63)),
        ] {
            Self::style_layer_toggle(cx, &self.ui.widget(cx, id), (p5.gdt_ra_um - ra).abs() < 0.2);
        }
        for (ax, id) in [
            ("x", ids!(btn_gdt_sec_x)),
            ("y", ids!(btn_gdt_sec_y)),
            ("z", ids!(btn_gdt_sec_z)),
        ] {
            Self::style_layer_toggle(cx, &self.ui.widget(cx, id), p5.section_axis == ax);
        }
        let has_gdt = !p5.last_drawing_summary.is_empty();
        self.ui.widget(cx, ids!(lbl_ship_gdt_summary)).set_visible(cx, has_gdt);
        if has_gdt {
            self.ui.label(cx, ids!(lbl_ship_gdt_summary)).set_text(cx, &p5.last_drawing_summary);
        }
        let interop_txt = if !p5.last_factory_pack_summary.is_empty() {
            p5.last_factory_pack_summary.as_str()
        } else {
            p5.last_interop_summary.as_str()
        };
        self.ui.widget(cx, ids!(lbl_ship_interop_summary)).set_visible(cx, !interop_txt.is_empty());
        if !interop_txt.is_empty() {
            self.ui.label(cx, ids!(lbl_ship_interop_summary)).set_text(cx, interop_txt);
        }

        use solid_geometry::printer_link::PrinterProtocol;
        for (proto, id) in [
            (PrinterProtocol::KlipperMoonraker, ids!(btn_lan_klipper)),
            (PrinterProtocol::OctoPrint, ids!(btn_lan_octo)),
            (PrinterProtocol::BambuLan, ids!(btn_lan_bambu)),
        ] {
            Self::style_layer_toggle(cx, &self.ui.widget(cx, id), p5.printer_endpoint.protocol == proto);
        }
        self.ui.label(cx, ids!(lbl_lan_status)).set_text(cx, &p5.printer_lan_status);
        let tel_on = self.state.phase9.printer_telemetry_active;
        self.ui.button(cx, ids!(btn_lan_telemetry)).set_text(
            cx,
            if tel_on { "📡 停止遥测" } else { "📡 实时遥测" },
        );
        Self::style_layer_toggle(cx, &self.ui.widget(cx, ids!(btn_lan_telemetry)), tel_on);

    }

    pub(super) fn sync_review_and_status(&self, cx: &mut Cx) {
        // A mouse release on Stop must never confirm a just-completed part.
        let can_stop = self.state.top_stage == TopStage::Adapt
            && self.state.adapt_process == AdaptProcess::Fdm
            && self.state.adapt_sub_tab == AdaptSubTab::ProcessSim
            && !self.state.reviewing_prints() && matches!(self.state.fdm_preview(), FdmPreview::Running(_));
        self.ui.button(cx, ids!(btn_fdm_stop)).set_visible(cx, can_stop);
        self.ui.button(cx, ids!(btn_review_cta)).set_visible(cx, !can_stop);
        let process_sim = self.state.top_stage == TopStage::Adapt
            && self.state.adapt_sub_tab == AdaptSubTab::ProcessSim;
        let routes = self.state.process_availability();
        let active = self.state.adapt_process;
        let comparing = self.state.comparing_processes();
        let restricted = process_sim && !routes.allows(active);
        self.ui.button(cx, ids!(btn_review_cta)).set_enabled(cx, if process_sim {
            comparing || self.state.process_review_enabled()
        } else {
            self.state.top_stage != TopStage::Ship || !self.state.printer_job.active
        });
        let uncertain=matches!(self.state.top_stage,TopStage::Import|TopStage::Allocate)
            && self.state.graph.as_ref().is_some_and(|g|g.color_mode==ColorCodeMode::StressHeatmap)
            && !self.state.fea_cache.all_safe;
        Self::style_text_color(cx,&self.ui.widget(cx,ids!(lbl_review_pill)),if uncertain{
            vec4(1.,0.64,0.39,1.)
        }else{vec4(0.45,0.88,0.64,1.)});
        let Some(g) = &self.state.graph else {
            return;
        };
        let tco = &self.state.tco_cache;
        match self.state.top_stage {
            TopStage::Import => {
                if g.color_mode == ColorCodeMode::StressHeatmap {
                    let fea = &self.state.fea_cache;
                    self.ui.label(cx, ids!(lbl_review_pill)).set_text(
                        cx,
                        if !fea.complete{"未验证"}else if fea.all_safe { "静载达标" } else { "未达标" },
                    );
                    self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                        cx,
                        &format!("逐件静载 {:.2} kg · {} · {} · {}",
                            fea.load_kg,fea.label(),truncate_label(&fea.note,26),
                            if tco.unpriced>0 {"整机待估".into()} else {format!("¥{:.2}/台",tco.active_unit_tco_cny)}),
                    );
                    self.ui.button(cx, ids!(btn_review_sec)).set_text(
                        cx,
                        if !fea.complete {"重新求解"}else if fea.all_safe {
                            self.state.small_part_label()
                        } else {
                            "⚡ 一键 CNC 强化"
                        },
                    );
                } else {
                    self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "整机汇总");
                    self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                        cx,
                        &if tco.unpriced>0 {format!("{} 件中 {} 件需修复 · 整机待估 · 可逐件试算",g.rollup.total_parts,tco.unpriced)}
                        else {format!(
                            "{}/{} 件已定型 ({}%) · {} 组制造单元 · {} 台单台预估 ¥{}",
                            g.rollup.committed_parts,
                            g.rollup.total_parts,
                            g.rollup.progress_pct,
                            g.rollup.unit_count,
                            self.state.batch_qty,
                            format_cny(tco.active_unit_tco_cny)
                        )},
                    );
                    self.ui
                        .button(cx, ids!(btn_review_sec))
                        .set_text(cx,self.state.small_part_label());
                }
                self.ui
                    .button(cx, ids!(btn_review_cta))
                    .set_text(cx, "› 进 2 Allocate 分配工艺");
            }
            TopStage::Allocate => {
                let preview=self.state.review_candidate();
                let (pill,line,back,next)=if let Some((p,qty,_))=preview{
                    let ok=p.meets_cost_target && p.meets_fos_target;
                    ("工艺预览",format!("{} · {qty} 台 · ¥{:.2} → ¥{:.2}/台 · {}",
                        p.short_title,tco.active_unit_tco_cny,p.unit_tco_cny,if ok{"待确认"}else{"未达标"}),
                        "取消预览",if !ok || !self.panes().1{"查看差异"}else{"应用预览"})
                }else if tco.unpriced>0 {
                    ("整机待估",format!("{} 件需修复 · 可逐件查看工艺和预算依据",tco.unpriced),"← 返回整机","› 查看工艺")
                }else{
                    ("当前分配",format!("{} 台 · 单台 ¥{} · 模费 {} · 静载 {}",
                        tco.batch_qty,format_cny(tco.active_unit_tco_cny),format_wan(tco.active_tooling_cny),
                        self.state.fea_cache.label()),"← 返回整机","› 按当前工艺改模")
                };
                self.ui.label(cx,ids!(lbl_review_pill)).set_text(cx,pill);
                self.ui.label(cx,ids!(lbl_review_summary)).set_text(cx,&line);
                self.ui.button(cx,ids!(btn_review_sec)).set_text(cx,back);
                self.ui.button(cx,ids!(btn_review_cta)).set_text(cx,next);
            }
            TopStage::Adapt => {
                let pname = self
                    .state
                    .active_part()
                    .map(|p| truncate_label(self.state.member_caption(p), 14))
                    .unwrap_or_else(|| "当前部件".to_string());
                match self.state.adapt_sub_tab {
                    AdaptSubTab::WallSizing => {
                        let opt = self.state.wall_sizing.active_option();
                        self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "壁厚反算");
                        self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                            cx,
                            &if let Some(o)=opt.filter(|o|o.modeled.is_some()){
                                format!("{pname} · {} · {:.3} mm / 限 {:.2} · 安全 {:.2}× / 目标 {:.2}×",
                                    o.process.short_tag(),o.deflection_mm,self.state.wall_sizing.max_deflection_mm,
                                    o.safety_factor,self.state.wall_sizing.target_safety)
                            }else{format!("{pname} · 当前几何与载荷需要重新校核")},
                        );
                        self.ui.button(cx, ids!(btn_review_sec)).set_text(cx, "进基准与公差 →");
                        self.ui.button(cx, ids!(btn_review_cta)).set_text(cx, self.wall_action());
                    }
                    AdaptSubTab::DatumLock => {
                        self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "基准公差");
                        self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                            cx,
                            &format!(
                                "{} 处候选基准 · 让位建议未应用 · 3D 批注 {} 处",
                                self.state.datum_lock.datums.len(),
                                self.state.datum_lock.pins.len()
                            ),
                        );
                        self.ui.button(cx, ids!(btn_review_sec)).set_text(cx, "进物理试装 →");
                        self.ui.button(cx, ids!(btn_review_cta)).set_text(cx, "检查基准与标注");
                    }
                    AdaptSubTab::PhysicalFit => {
                        self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "物理试装");
                        self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                            cx,
                            &format!(
                                "{} · {} · {}",
                                self.state.physical_fit.yield_label(),
                                self.state.physical_fit.summary(),
                                self.state.physical_fit.gap_label()
                            ),
                        );
                        self.ui.button(cx, ids!(btn_review_sec)).set_text(cx, "进 4 Ship 交付 →");
                        self.ui.button(cx, ids!(btn_review_cta)).set_text(cx, "复核装配间隙与干涉");
                    }
                    AdaptSubTab::ProcessSim if comparing => {
                        self.ui.label(cx,ids!(lbl_review_pill)).set_text(cx,"工艺对比");
                        self.ui.label(cx,ids!(lbl_review_summary)).set_text(cx,
                            &format!("{pname} · {} 预览 · 未改变分配",active.to_process_kind().short_tag()));
                        self.ui.button(cx,ids!(btn_review_sec)).set_text(cx,if self.state.study_member().is_some_and(|p|p.is_purchased()) {
                            "核对采购与自制"
                        } else {"返回工艺分配"});
                        self.ui.button(cx,ids!(btn_review_cta)).set_text(cx,
                            if self.state.tooling_study_only() {
                                if self.state.inspecting().is_some() { "返回预览" } else { "检查截面" }
                            } else { "返回工艺仿真" });
                    }
                    AdaptSubTab::ProcessSim if self.state.print_model_only() => {
                        let Some(n) = self.state.preview_notice() else { return; };
                        let sls = self.state.adapt_process == AdaptProcess::Sls;
                        self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, n.state);
                        Self::style_text_color(cx, &self.ui.widget(cx, ids!(lbl_review_pill)), vec4(1., 0.72, 0.38, 1.));
                        self.ui.label(cx, ids!(lbl_review_summary)).set_text(cx, &format!("{pname} · 仅显示原模型 · {}", n.reason));
                        self.ui.button(cx, ids!(btn_review_sec)).set_text(cx, if sls { "← 进壁厚反算" } else { "← 返回工艺分配" });
                        let action = if n.busy { n.state } else if self.state.inspecting().is_none() {
                            "检查截面"
                        } else {
                            match self.state.adapt_process {
                                AdaptProcess::Sla => "返回 SLA",
                                AdaptProcess::Sls => "返回 SLS",
                                _ => "返回原模型",
                            }
                        };
                        self.ui.button(cx, ids!(btn_review_cta)).set_text(cx, action);
                    }
                    AdaptSubTab::ProcessSim if restricted && !self.state.process_review_enabled() => {
                        self.ui.label(cx,ids!(lbl_review_pill)).set_text(cx,"仅预览");
                        Self::style_text_color(cx,&self.ui.widget(cx,ids!(lbl_review_pill)),vec4(1.,0.74,0.4,1.));
                        self.ui.label(cx,ids!(lbl_review_summary)).set_text(cx,
                            &format!("{pname} · {} · {}", active.to_process_kind().short_tag(),
                              routes.reason(active).map_or("待复核",|r|r.reason())));
                        self.ui.button(cx,ids!(btn_review_sec)).set_text(cx,if self.state.study_member().is_some_and(|p|p.is_purchased()) {
                            "核对采购与自制"
                        } else {"返回工艺分配"});
                        self.ui.button(cx,ids!(btn_review_cta)).set_text(cx,"暂不能定型");
                    }
                    AdaptSubTab::ProcessSim => match self.state.adapt_process {
                    AdaptProcess::Fdm => {
                        let preview = self.state.fdm_preview();
                        let reviewing = self.state.reviewing_prints();
                        let (pill, message, button) = if reviewing {
                            ("FDM 切片", "正在复核整组打印条件".into(), "等待复核")
                        } else {
                            match preview {
                                FdmPreview::Ready(s) => {
                                    let batch = self.state.batch_qty;
                                    let unit = s.usage().unit_cny(0., batch);
                                    ("FDM 切片", format!("{:.1}分 · 耗材 ¥{:.2} · 含机时 ¥{unit:.2}/件 · {batch}台",
                                        s.print_time_min, s.material_cost_cny), "✓ 定型并回写整机")
                                }
                                FdmPreview::Running(seconds) =>
                                    ("FDM 切片", format!("{} · 已用 {seconds} 秒", self.state.fdm_stage_label()), ""),
                                FdmPreview::Blocked(_) => ("未切片", "网格异常，请修复实体后重新导入".into(),
                                    if self.state.inspecting().is_some() { "返回 FDM" } else { "检查截面" }),
                                FdmPreview::Failed(reason) => ("切片失败", reason.to_owned(), "重新切片"),
                                FdmPreview::Idle => ("FDM", "未切片".into(), "开始切片"),
                            }
                        };
                        self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, pill);
                        if matches!(preview, FdmPreview::Blocked(_) | FdmPreview::Failed(_)) {
                            Self::style_text_color(cx, &self.ui.widget(cx, ids!(lbl_review_pill)), vec4(1.,0.74,0.40,1.));
                        }
                        self.ui.label(cx,ids!(lbl_review_summary)).set_text(cx,&format!("{pname} · {message}"));
                        self.ui.button(cx,ids!(btn_review_sec)).set_text(cx,"切至注塑倒模 →");
                        self.ui.button(cx,ids!(btn_review_cta)).set_text(cx,button);
                    }
                    AdaptProcess::Mold => {
                        if self.state.mold.sub_mode == MoldSubMode::CoolingWarpage {
                            let sum_txt=if let Some(r)=self.state.cooling_report(){
                                format!("{} · {}",self.state.mold.active_resin().short_tag,r.summary())
                            }else{format!("{pname} · {}",self.state.cooling_status())};
                            self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "冷却翘曲");
                            self.ui.label(cx, ids!(lbl_review_summary)).set_text(cx, &sum_txt);
                            self.ui
                                .button(cx, ids!(btn_review_sec))
                                .set_text(cx, "← 切回倒模动画");
                            self.ui
                                .button(cx, ids!(btn_review_cta))
                                .set_text(cx,self.state.cooling_cta());
                        } else if self.state.mold.sub_mode==MoldSubMode::Moldflow{
                            self.ui.label(cx,ids!(lbl_review_pill)).set_text(cx,"表面充模估算");
                            self.ui.label(cx,ids!(lbl_review_summary)).set_text(cx,&format!("{pname} · {}",self.state.fill_label()));
                            self.ui.button(cx,ids!(btn_review_sec)).set_text(cx,"进冷却翘曲体检 →");
                            self.ui.button(cx,ids!(btn_review_cta)).set_text(cx,if self.state.flow_selected(){"定型当前浇口与注塑工艺"}else{"请先选择并核对浇口方案"});
                        } else if self.state.mold.sub_mode == MoldSubMode::DfmMorph {
                            self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "改模仿真");
                            self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                                cx,
                                &format!("{pname} · {}",self.state.adaptation_status()),
                            );
                            self.ui
                                .button(cx, ids!(btn_review_sec))
                                .set_text(cx, "切冷却翘曲 →");
                            self.ui
                                .button(cx, ids!(btn_review_cta))
                                .set_text(cx, "复测并应用开模改型");
                        } else {
                            self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "注塑倒模");
                            self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                                cx,
                                &format!("{pname} · {}",self.state.adaptation_status()),
                            );
                            self.ui
                                .button(cx, ids!(btn_review_sec))
                                .set_text(cx, "进冷却翘曲体检 →");
                            self.ui
                                .button(cx, ids!(btn_review_cta))
                                .set_text(cx, "✓ 定型注塑方案并回写整机");
                        }
                    }
                    AdaptProcess::Cnc => {
                        self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, if self.state.cnc.variant==CncVariant::FiveAxisOneSetup{"五轴 CNC"}else{"三轴 CNC"});
                        self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                            cx,
                            &format!("{pname} · {}",self.state.adaptation_status()),
                        );
                        self.ui
                            .button(cx, ids!(btn_review_sec))
                            .set_text(cx, "切至光敏 SLA →");
                        self.ui
                            .button(cx, ids!(btn_review_cta))
                            .set_text(cx, "复测并确认 CNC 方案");
                    }
                    AdaptProcess::Sla => {
                        let arch = self.state.sla.printer_arch.label();
                        let cups = self.state.active_sla_stack.as_ref().map_or(0, |s| s.suction_cups_active);
                        self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "光敏 SLA");
                        if cups > 0 {
                            Self::style_text_color(cx, &self.ui.widget(cx, ids!(lbl_review_pill)), vec4(1.,0.74,0.40,1.));
                        }
                        self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                            cx,
                            &match self.state.active_sla_stack.as_ref(){
                                Some(st) if cups > 0 => format!("{pname} · {} 层 · {cups} 个未通气截面，请调整朝向或排液",st.layers.len()),
                                Some(st)=>format!("{pname} · {arch} · {} 层 · {} 个支撑接点待复核",st.layers.len(),st.support_tips.len()),
                                None=>format!("{pname} · {arch} · 切片待验证"),
                            },
                        );
                        self.ui
                            .button(cx, ids!(btn_review_sec))
                            .set_text(cx, "← 返回工艺分配");
                        self.ui
                            .button(cx, ids!(btn_review_cta))
                            .set_text(cx, if cups > 0 { "未通气，无法定型" }
                                else if self.state.active_sla_stack.is_none() { "切片待验证" }
                                else { "✓ 定型 SLA 方案并回写整机" });
                    }
                    AdaptProcess::Sls => {
                        self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "SLS 尼龙烧结");
                        self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                            cx,
                            &format!(
                                "{pname} · {} · {}", self.state.sls.status,
                                self.state.sls.material_label
                            ),
                        );
                        self.ui
                            .button(cx, ids!(btn_review_sec))
                            .set_text(cx, "← 进壁厚反算");
                        self.ui
                            .button(cx, ids!(btn_review_cta))
                            .set_text(cx, if self.state.powder_ready(){"✓ 定型 SLS 方案并回写整机"}else{"拼盘与抽粉待复核"});
                    }
                    AdaptProcess::SheetMetal => {
                        self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "钣金折弯 · DXF");
                        self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                            cx,
                            &format!(
                                "{pname} · {}",
                                if self.state.phase4.sheet_summary.is_empty() {
                                    self.state.phase4.sheet_material.label()
                                } else {
                                    self.state.phase4.sheet_summary.as_str()
                                }
                            ),
                        );
                        self.ui.button(cx, ids!(btn_review_sec)).set_text(cx, "切至硅胶复模 →");
                        self.ui.button(cx, ids!(btn_review_cta)).set_text(cx, "✓ 定型钣金件");
                    }
                    AdaptProcess::VacuumCast => {
                        self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "硅胶复模");
                        self.ui.label(cx, ids!(lbl_review_summary)).set_text(
                            cx,
                            &format!(
                                "{pname} · {}",
                                if self.state.phase4.vacuum_summary.is_empty() {
                                    self.state.phase4.vacuum_resin.label()
                                } else {
                                    self.state.phase4.vacuum_summary.as_str()
                                }
                            ),
                        );
                        self.ui.button(cx, ids!(btn_review_sec)).set_text(cx, "← 返回工艺分配");
                        self.ui.button(cx, ids!(btn_review_cta)).set_text(cx, "✓ 定型硅胶复模");
                    }
                }
                }
            }
            TopStage::Ship => {
                self.ui.label(cx, ids!(lbl_review_pill)).set_text(cx, "按单元交付");
                let msg = if let Some(d) = self.state.last_delivery.as_ref().filter(|_|!self.state.delivery_stale) {
                    format!(
                        "{} · {} 组制造单元 · {} 份文件",
                        if d.all_validated {"已校验"} else {"草稿"},
                        d.units_exported.len(),
                        d.total_files
                    )
                } else {
                    format!("准备按 {} 组制造单元成套打包输出", g.rollup.unit_count)
                };
                self.ui.label(cx, ids!(lbl_review_summary)).set_text(cx, &msg);
                self.ui
                    .button(cx, ids!(btn_review_sec))
                    .set_text(cx, "← 返回整机视图");
                self.ui
                    .button(cx, ids!(btn_review_cta))
                    .set_text(cx, if g.invalid_solids()>0 {"生成检查报告"} else {"生成并校验交付包"});
            }
        }

        // Recovery must be reachable even with Octos closed or hidden at
        // compact widths. The status row owns both the failure and retry.
        self.ui.button(cx,ids!(btn_mcp_retry)).set_visible(cx,self.state.can_retry_engine());
        let left_status = if self.state.reviewing_prints(){
            "● 正在复核本次确认的打印与抽粉条件…".into()
        }else if !self.state.octos_bridge.mcp_connected{
            let detail=if self.state.status_toast.is_empty(){"等待引擎连接"}else{&self.state.status_toast};
            format!("● 未验证 · {detail}")
        }else if self.state.saving(){
            "● 正在保存，等待工程确认…".into()
        }else if self.state.slicing_in_progress() || self.state.sla_slicing_in_progress{
            "● 正在生成当前零件的切片…".into()
        }else if !self.state.status_toast.is_empty() {
            format!("● {}", self.state.status_toast.lines().next().unwrap_or_default())
        } else {
            "● 就绪".to_string()
        };
        self.ui
            .label(cx, ids!(lbl_status_left))
            .set_text(cx, &left_status);
        let twin_tag = if self.state.phase9.live_twin.is_some() {
            " · Twin ●"
        } else {
            ""
        };
        let right_status = format!(
            "批量 {} 台 · {} · {}{twin_tag}",
            self.state.batch_qty,
            self.state.strategy.label(),
            self.state.octos_bridge.connection_badge()
        );
        self.ui
            .label(cx, ids!(lbl_status_right))
            .set_text(cx, &right_status);
    }
}
