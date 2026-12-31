//! Adapt navigation, wall checks, datum locks and physical fit controls.
use super::*;

impl App {
    pub(super) fn process_tabs() -> [(AdaptProcess, &'static [LiveId], Vec4f); 5] {
        [
            (AdaptProcess::Fdm, ids!(btn_proc_fdm), vec4(0.93, 0.56, 0.22, 1.0)),
            (AdaptProcess::Mold, ids!(btn_proc_mold), vec4(0.29, 0.78, 0.55, 1.0)),
            (AdaptProcess::Cnc, ids!(btn_proc_cnc), vec4(0.32, 0.62, 0.98, 1.0)),
            (AdaptProcess::Sla, ids!(btn_proc_sla), vec4(0.68, 0.47, 0.95, 1.0)),
            (AdaptProcess::Sls, ids!(btn_proc_sls), vec4(0.15, 0.82, 0.81, 1.0)),
        ]
    }

    pub(super) fn comparison_rows() -> [&'static [LiveId]; 5] {
        [
            ids!(btn_compare_fdm),
            ids!(btn_compare_mold),
            ids!(btn_compare_cnc),
            ids!(btn_compare_sla),
            ids!(btn_compare_sls),
        ]
    }

    pub(super) fn sync_wb_adapt(&self, cx: &mut Cx) {
        let sub_tab = self.state.adapt_sub_tab;
        let proc = self.state.adapt_process;

        // Top-level v3.0 Engineering Sub-Tabs (`工艺仿真 | 壁厚反算 | 基准公差 | 物理试装`)
        for (st, id, col) in [
            (AdaptSubTab::ProcessSim, ids!(btn_subtab_sim), vec4(0.32, 0.65, 0.98, 1.0)),
            (AdaptSubTab::WallSizing, ids!(btn_subtab_wall), vec4(0.15, 0.82, 0.81, 1.0)),
            (AdaptSubTab::DatumLock, ids!(btn_subtab_datum), vec4(0.95, 0.78, 0.28, 1.0)),
            (AdaptSubTab::PhysicalFit, ids!(btn_subtab_fit), vec4(0.31, 0.82, 0.54, 1.0)),
        ] {
            let w = self.ui.widget(cx, id);
            Self::style_variant_card(cx, &w, sub_tab == st, col);
        }

        let in_sim = sub_tab == AdaptSubTab::ProcessSim;
        self.ui
            .view(cx, ids!(adapt_proc_tabs))
            .set_visible(cx, in_sim);

        let routes = self.state.process_availability();
        for (p, id, col) in Self::process_tabs() {
            let w = self.ui.widget(cx, id);
            Self::style_variant_card(cx, &w, proc == p, col);
            self.ui.button(cx, id).set_enabled(cx, self.state.study_member().is_some());
        }
        for (p, id, col) in [
            (AdaptProcess::SheetMetal, ids!(btn_proc_sheet), vec4(0.42, 0.78, 0.98, 1.0)),
            (AdaptProcess::VacuumCast, ids!(btn_proc_vcast), vec4(0.95, 0.72, 0.30, 1.0)),
        ] {
            let w = self.ui.widget(cx, id);
            Self::style_variant_card(cx, &w, proc == p, col);
            self.ui.button(cx, id).set_enabled(cx, self.state.study_member().is_some());
        }
        let hint = self.state.study_warning(&routes).unwrap_or_default();
        self.ui.widget(cx, ids!(lbl_process_unavailable)).set_visible(cx, in_sim && !hint.is_empty());
        self.ui.label(cx, ids!(lbl_process_unavailable)).set_text(cx, &hint);

        if let Some(part) = self.state.active_part() {
            let uname = self
                .state
                .active_unit_for_selected_part()
                .map(|u| u.display_name.as_str())
                .unwrap_or("制造单元");
            self.ui
                .label(cx, ids!(lbl_adapt_part_name))
                .set_text(cx, &truncate_label(self.state.member_caption(part), 16));
            self.ui
                .label(cx, ids!(lbl_adapt_unit_badge))
                .set_text(cx, &truncate_label(uname, 10));
            self.ui.label(cx, ids!(lbl_adapt_part_spec)).set_text(
                cx,
                &format!(
                    "{:.0}×{:.0}×{:.0} mm · {} · 批量 {} 台",
                    part.metrics.bbox_size_mm[0],
                    part.metrics.bbox_size_mm[1],
                    part.metrics.bbox_size_mm[2],
                    if part.metrics.is_watertight{format!("{:.2} cm³",part.metrics.volume_cm3)}else{"非实体 · 体积待核".into()},
                    self.state.batch_qty
                ),
            );
            let (pos, total) = self.state.adapt_unit_part_position();
            self.ui
                .label(cx, ids!(lbl_adapt_unit_idx))
                .set_text(cx, &format!("{pos}/{total}"));
            self.ui.widget(cx,ids!(btn_adapt_group)).set_visible(cx,in_sim &&
                self.state.graph.as_ref().is_some_and(|g|g.parts.len()>1) &&
                self.state.adapt_scope==AdaptScopeMode::SinglePart);
            let lock=self.ui.button(cx,ids!(btn_adapt_unit_lock));
            lock.set_visible(cx,in_sim && total>1);
            let locked=self.state.active_unit_for_selected_part().is_some_and(|u|u.locked_indivisible);
            let caption=if locked{format!("已锁 {total} 件 · 解锁")}
                else if self.state.adapt_scope==AdaptScopeMode::IndivisibleUnit{format!("联动 {total} 件 · 锁组")}
                else{"仅此件 · 锁组".into()};
            lock.set_text(cx,&caption);
            let w=self.ui.widget(cx,ids!(btn_adapt_unit_lock));
            Self::style_layer_toggle(cx,&w,locked);
            self.ui
                .button(cx, ids!(btn_adapt_drill_single))
                .set_visible(cx, in_sim && self.state.adapt_scope == AdaptScopeMode::IndivisibleUnit);
        }

        let available = routes.allows(proc);
        let show_comparison = self.state.comparing_processes();
        let show_settings = in_sim && !show_comparison;
        let compare = self.ui.button(cx, ids!(btn_process_compare));
        compare.set_visible(
            cx,
            in_sim && self.state.study_member().is_some() && !self.state.tooling_study_only(),
        );
        self.ui
            .widget(cx, ids!(process_comparison))
            .set_visible(cx, show_comparison);
        if in_sim && self.state.study_member().is_some() {
            let caption = if show_comparison {
                format!("返回 {} 工艺仿真", proc.to_process_kind().short_tag())
            } else {
                "五工艺对比  ·  报价与改造建议".to_owned()
            };
            compare.set_text(cx, &caption);
        }
        if show_comparison {
            if let Some(study) = self.state.process_study(&routes) {
                for (id, text) in [
                    (ids!(lbl_compare_heading), &study.heading),
                    (ids!(lbl_compare_budget), &study.budget),
                    (ids!(lbl_compare_guidance), &study.guidance),
                    (ids!(lbl_compare_basis), &study.basis),
                ] {
                    self.ui.label(cx, id).set_text(cx, text);
                }
                for (((route, _, color), id), text) in Self::process_tabs()
                    .into_iter()
                    .zip(Self::comparison_rows())
                    .zip(&study.rows)
                {
                    self.ui.button(cx, id).set_text(cx, text);
                    Self::style_variant_card(cx, &self.ui.widget(cx, id), route == proc, color);
                }
            }
        }
        self.ui
            .view(cx, ids!(adapt_fdm))
            .set_visible(cx, show_settings && proc == AdaptProcess::Fdm);
        self.ui
            .view(cx, ids!(adapt_mold))
            .set_visible(cx, show_settings && proc == AdaptProcess::Mold && available);
        self.ui
            .view(cx, ids!(adapt_cnc))
            .set_visible(cx, show_settings && proc == AdaptProcess::Cnc && available);
        self.ui
            .view(cx, ids!(adapt_sla))
            .set_visible(cx, show_settings && proc == AdaptProcess::Sla);
        self.ui
            .view(cx, ids!(adapt_sls))
            .set_visible(cx, show_settings && proc == AdaptProcess::Sls);
        self.ui
            .view(cx, ids!(adapt_sheet_metal))
            .set_visible(cx, show_settings && proc == AdaptProcess::SheetMetal);
        self.ui
            .view(cx, ids!(adapt_vacuum_cast))
            .set_visible(cx, show_settings && proc == AdaptProcess::VacuumCast);
        self.ui
            .view(cx, ids!(adapt_wall_sizing))
            .set_visible(cx, sub_tab == AdaptSubTab::WallSizing);
        self.ui
            .view(cx, ids!(adapt_datum_lock))
            .set_visible(cx, sub_tab == AdaptSubTab::DatumLock);
        self.ui
            .view(cx, ids!(adapt_physical_fit))
            .set_visible(cx, sub_tab == AdaptSubTab::PhysicalFit);

        if show_comparison { return; }
        if in_sim {
            // Keep diagnostics, navigation and the FDM alternative accessible
            // while preventing parameter edits from restarting a blocked job.
            let settings: &[&[LiveId]] = match proc {
                AdaptProcess::Fdm => &[
                    ids!(btn_fdm_fa), ids!(btn_fdm_fb), ids!(btn_fdm_fc),
                    ids!(btn_fdm_noz_04), ids!(btn_fdm_noz_06), ids!(btn_fdm_fil_petg),
                    ids!(btn_fdm_fil_pla), ids!(btn_fdm_infill_20), ids!(btn_fdm_infill_30),
                    ids!(btn_fdm_grid), ids!(btn_fdm_sup), ids!(btn_fdm_tree_sup),
                    ids!(btn_fdm_auto_orient), ids!(btn_fdm_auto_nest),
                ],
                AdaptProcess::Sla => &[
                    ids!(btn_sla_arch_msla), ids!(btn_sla_arch_laser), ids!(btn_slay_drain),
                    ids!(btn_slay_hollow), ids!(btn_slay_honey),
                ],
                AdaptProcess::Sls => &[ids!(btn_sls_mat_gf), ids!(btn_sls_mat_pa12)],
                _ => &[],
            };
            for &id in settings {
                self.ui.button(cx, id).set_enabled(cx, available);
            }
        }
        match sub_tab {
            AdaptSubTab::ProcessSim => match proc {
                AdaptProcess::Fdm => self.sync_adapt_fdm(cx),
                AdaptProcess::Mold => self.sync_adapt_mold(cx),
                AdaptProcess::Cnc => self.sync_adapt_cnc(cx),
                AdaptProcess::Sla => self.sync_adapt_sla(cx),
                AdaptProcess::Sls => self.sync_adapt_sls(cx),
                AdaptProcess::SheetMetal => self.sync_adapt_sheet_metal(cx),
                AdaptProcess::VacuumCast => self.sync_adapt_vacuum_cast(cx),
            },
            AdaptSubTab::WallSizing => self.sync_adapt_wall_sizing(cx),
            AdaptSubTab::DatumLock => self.sync_adapt_datum_lock(cx),
            AdaptSubTab::PhysicalFit => self.sync_adapt_physical_fit(cx),
        }
    }

    pub(super) fn sync_adapt_sls(&self, cx: &mut Cx) {
        let sls=&self.state.sls;
        let is_gf=sls.material_pa12_gf;
        self.ui.label(cx,ids!(lbl_sls_spec)).set_text(cx,&self.state.powder_details());
        let confirm = self.ui.button(cx, ids!(btn_sls_commit));
        let available = self.state.process_availability().allows(AdaptProcess::Sls);
        let ready = self.state.powder_ready();
        confirm.set_visible(cx, !self.state.print_model_only());
        confirm.set_enabled(cx, available && ready && !self.state.reviewing_prints() && !self.state.adapting());
        confirm.set_text(cx, if !available { "仅预览 · 暂不能定型" }
            else if ready { "✓ 定型采用 SLS 尼龙烧结" } else { "拼盘与抽粉待复核" });
        self.ui.button(cx,ids!(btn_sls_laser)).set_visible(cx, !self.state.print_model_only());
        self.ui.button(cx,ids!(btn_sls_nest)).set_visible(cx, !self.state.print_model_only());
        self.ui.button(cx,ids!(btn_sls_nest)).set_text(cx,if sls.show_nesting{"多件拼盘 ✓"}else{"多件拼盘"});
        self.ui.button(cx,ids!(btn_sls_laser)).set_text(cx,if sls.show_laser{"截面指示 ✓"}else{"截面指示"});
        let w_gf = self.ui.widget(cx, ids!(btn_sls_mat_gf));
        let w_pa = self.ui.widget(cx, ids!(btn_sls_mat_pa12));
        Self::style_layer_toggle(cx, &w_gf, is_gf);
        Self::style_layer_toggle(cx, &w_pa, !is_gf);
        let w_n = self.ui.widget(cx, ids!(btn_sls_nest));
        let w_l = self.ui.widget(cx, ids!(btn_sls_laser));
        Self::style_layer_toggle(cx, &w_n, self.state.sls.show_nesting);
        Self::style_layer_toggle(cx, &w_l, self.state.sls.show_laser);
    }

    pub(super) fn sync_adapt_sheet_metal(&self, cx: &mut Cx) {
        use solid_geometry::sheet_metal::SheetMaterial;
        let p4 = &self.state.phase4;
        for (mat, id) in [
            (SheetMaterial::Al5052H32, ids!(btn_sm_al5052)),
            (SheetMaterial::Al6061T6, ids!(btn_sm_al6061)),
            (SheetMaterial::Spcc, ids!(btn_sm_spcc)),
            (SheetMaterial::Sus304, ids!(btn_sm_sus304)),
        ] {
            let w = self.ui.widget(cx, id);
            Self::style_layer_toggle(cx, &w, p4.sheet_material == mat);
        }
        let active_t = p4.sheet_thickness_mm.unwrap_or(2.0);
        for (t, id) in [
            (1.0_f32, ids!(btn_sm_t10)),
            (1.5_f32, ids!(btn_sm_t15)),
            (2.0_f32, ids!(btn_sm_t20)),
            (3.0_f32, ids!(btn_sm_t30)),
        ] {
            let w = self.ui.widget(cx, id);
            Self::style_layer_toggle(cx, &w, (active_t - t).abs() < 0.1);
        }
        if !p4.sheet_summary.is_empty() {
            self.ui
                .label(cx, ids!(lbl_sm_summary))
                .set_text(cx, &p4.sheet_summary);
        }
        let assigned = p4
            .specialty_assignments
            .get(&self.state.selected_part_id)
            .is_some_and(|a| a.process == "sheet_metal");
        self.ui.button(cx, ids!(btn_sm_assign)).set_text(
            cx,
            if assigned {
                "✓ 已设为钣金折弯件（可重新导出 DXF）"
            } else {
                "✓ 设为钣金折弯件并导出 DXF"
            },
        );
    }

    pub(super) fn sync_adapt_vacuum_cast(&self, cx: &mut Cx) {
        use solid_geometry::vacuum_casting::VacuumResin;
        let p4 = &self.state.phase4;
        for (res, id) in [
            (VacuumResin::PuAbs8400, ids!(btn_vc_abs)),
            (VacuumResin::PuPcClear, ids!(btn_vc_pc)),
            (VacuumResin::PuPaTough, ids!(btn_vc_pa)),
            (VacuumResin::PuElastomer60A, ids!(btn_vc_60a)),
            (VacuumResin::PuFlameV0, ids!(btn_vc_v0)),
        ] {
            let w = self.ui.widget(cx, id);
            Self::style_layer_toggle(cx, &w, p4.vacuum_resin == res);
        }
        if !p4.vacuum_summary.is_empty() {
            self.ui
                .label(cx, ids!(lbl_vc_summary))
                .set_text(cx, &p4.vacuum_summary);
        }
        let assigned = p4
            .specialty_assignments
            .get(&self.state.selected_part_id)
            .is_some_and(|a| a.process == "vacuum_cast");
        self.ui.button(cx, ids!(btn_vc_assign)).set_text(
            cx,
            if assigned {
                "✓ 已定型采用硅胶复模"
            } else {
                "✓ 定型采用硅胶复模"
            },
        );
    }

    pub(super) fn sync_adapt_wall_sizing(&self, cx: &mut Cx) {
        let ws = &self.state.wall_sizing;
        let b=self.state.load_case(&self.state.selected_part_id);
        let case=match b.scenario.as_str(){
            "drop_enclosure"=>"跌落等效","fastener_clamp"=>"锁紧","torque"=>"扭转","internal_pressure"=>"均压等效",
            "custom"=>"自定义",_=>"悬臂"
        };
        self.ui.label(cx,ids!(lbl_wall_constraints)).set_text(cx,&format!(
            "{} kg · 目标 {:.2}× · 位移 ≤{:.2} mm",ws.load_kg,ws.target_safety,ws.max_deflection_mm));
        self.ui.button(cx,ids!(btn_wall_case)).set_text(cx,case);
        self.ui.button(cx,ids!(btn_wall_axis)).set_text(cx,&format!("{} {}",if case=="扭转"{"轴"}else{"力"},b.force_axis));
        self.ui.button(cx,ids!(btn_wall_angle)).set_text(cx,&format!("FDM {}°",b.fdm_orientation_deg));
        let face=|tag:&str,f:&solid_moldflow::mechanics::Face,solved:&str,select:bool|{
            let name=if select{"点选中".into()}else{match f{
                solid_moldflow::mechanics::Face::Pick{face,..}=>format!("#{face}"),
                solid_moldflow::mechanics::Face::Auto if !solved.is_empty()=>solved.into(),
                _=>f.label(),
            }};
            format!("{tag} {name}")
        };
        let picker=self.state.wall_picking();
        self.ui.button(cx,ids!(btn_wall_fixed)).set_text(cx,&face("固定",&b.fixed,&ws.fixed,picker==Some(true)));
        self.ui.button(cx,ids!(btn_wall_loaded)).set_text(cx,&face("施力",&b.loaded,&ws.loaded,picker==Some(false)));
        let checked=self.state.wall_checked();
        let live=ws.active_option().and_then(|o|o.modeled.as_ref());
        let notice=if picker.is_some(){"在原实体上点选面，拖动可旋转。".to_string()}
            else if self.state.engineering_pending("fea_size_wall_anisotropic"){"正在逐档重建几何并求解…".into()}
            else if checked && live.is_some(){format!("原厚 {:.2} mm · 0.2 mm 步进 · {}\n{} · 仅等效静载，工艺可行性另核",
                ws.orig_wall_mm,solid_domain::prefix(&ws.revision, 6),match live.unwrap().verified.geometry.form{
                    solid_geometry::dfm::wall::Form::Plate=>"保留下表面，改变板厚",
                    solid_geometry::dfm::wall::Form::OpenPocket=>"保留外形，顶部开腔",
                    solid_geometry::dfm::wall::Form::BasePanel=>"保留外形，移动底板内表面",
                    solid_geometry::dfm::wall::Form::CoverPanel=>"保留外形，移动盖板内表面",
                })}
            else if ws.applied {"已更新实体 · 可撤销或按新几何复算".into()}
            else if let Some(error)=self.state.analysis_issue(&["fea_size_wall_anisotropic"]){truncate_label(error,55)}
            else{"需复算 · 支持 Z 向直壁壳体和等截面实体".into()};
        self.ui.label(cx,ids!(lbl_wall_orig_note)).set_text(cx,&notice);
        self.ui.button(cx,ids!(btn_wall_apply)).set_text(cx,self.wall_action());
        let opt_ui = [
            (ids!(btn_wall_opt_0), ids!(lbl_wall_opt_sub_0), vec4(0.15, 0.82, 0.81, 1.0)),
            (ids!(btn_wall_opt_1), ids!(lbl_wall_opt_sub_1), vec4(0.32, 0.62, 0.98, 1.0)),
            (ids!(btn_wall_opt_2), ids!(lbl_wall_opt_sub_2), vec4(0.93, 0.56, 0.22, 1.0)),
            (ids!(btn_wall_opt_3), ids!(lbl_wall_opt_sub_3), vec4(0.92, 0.36, 0.34, 1.0)),
            (ids!(btn_wall_opt_4),ids!(lbl_wall_opt_sub_4),vec4(0.32,0.84,0.52,1.)),
        ];
        for (i, (bid, sid, col)) in opt_ui.iter().enumerate() {
            if let Some(o) = ws.options.get(i) {
                let rib = if o.rib_count > 0 {
                    format!(" + {}×筋", o.rib_count)
                } else {
                    String::new()
                };
                self.ui.button(cx, *bid).set_text(
                    cx,
                    &if o.modeled.is_some(){format!("{} · {:.1}mm{rib} · {}", o.material_label, o.wall_mm, o.badge_text)}
                    else{format!("{} · {}",o.material_label,o.badge_text)},
                );
                self.ui.label(cx, *sid).set_text(cx, &truncate_label(&o.note,34));
                let w = self.ui.widget(cx, *bid);
                Self::style_variant_card(cx, &w, ws.selected_idx == i, *col);
            }
        }
        let note=if checked && ws.fdm_original_fos[0]>0.{
            let [a,b]=ws.fdm_original_fos;
            let [da,db]=ws.fdm_original_deflection;
            format!("原件 0° {a:.2}× / {da:.2} mm    90° {b:.2}× / {db:.2} mm\n层间强度按层内的 42% 估算 · 刚度 58%")
        }else{"暂无已验证的方向对比".into()};
        self.ui.label(cx,ids!(lbl_wall_aniso)).set_text(cx,&note);
    }

    pub(super) fn wall_action(&self)->&'static str{
        if self.state.engineering_pending("fea_size_wall_anisotropic") {"正在复算…"}
        else if self.state.wall_picking().is_some(){"请先选定边界面"}
        else if !self.state.wall_checked() {"复算当前实体"}
        else if self.state.wall_sizing.active_option().is_some_and(|o|!o.eliminated) {"应用复算实体"}
        else {"未达标 · 禁止应用"}
    }

    pub(super) fn wall_command(&mut self,cx:&mut Cx,solve:bool){
        let raw=[ids!(wall_kg),ids!(wall_fos),ids!(wall_mm)].map(|id|self.ui.text_input(cx,id).text());
        if solve || raw.iter().any(|x|!x.is_empty()){
            match self.state.wall_limits(&raw[0],&raw[1],&raw[2]){
                Ok(())=>{
                    for id in [ids!(wall_kg),ids!(wall_fos),ids!(wall_mm)]{self.ui.text_input(cx,id).set_text(cx,"");}
                }
                Err(e)=>self.state.push_receipt(e),
            }
        }else if self.state.wall_picking().is_none(){
            self.state.apply_wall_sizing_to_part();
        }
    }

    pub(super) fn sync_adapt_datum_lock(&self, cx: &mut Cx) {
        let dl = &self.state.datum_lock;
        for (id,kind) in [(ids!(pin_note),solid_geometry::Region::Note),(ids!(pin_keep),solid_geometry::Region::Preserve),
            (ids!(pin_avoid),solid_geometry::Region::Avoid),(ids!(pin_grow),solid_geometry::Region::Grow),
            (ids!(pin_freeze),solid_geometry::Region::Interface)]{
            Self::style_layer_toggle(cx,&self.ui.widget(cx,id),dl.brush==kind && dl.pin_mode_active);
        }
        let windows = self.state.current_report("datum_lock_and_offset")
            .and_then(|r| r.get("snap_windows"))
            .and_then(|v| serde_json::from_value::<Vec<solid_domain::SnapWindow>>(v.clone()).ok())
            .unwrap_or_default();
        let hooks = self.ui.label(cx, ids!(lbl_snap_window));
        hooks.set_visible(cx, !windows.is_empty());
        if let Some(message) = solid_domain::SnapWindow::review(&windows) {
            hooks.set_text(cx, &message);
        }
        let ids_d = [ids!(lbl_datum_0), ids!(lbl_datum_1), ids!(lbl_datum_2)];
        for (i, id) in ids_d.iter().enumerate() {
            if dl.datums.get(i).is_none(){
                let label=if i>0 {""}else if self.state.engineering_pending("datum_lock_and_offset"){"正从网格识别特征…"}
                    else if self.state.current_report("datum_lock_and_offset").is_some(){"无可识别基准"}
                    else{"基准未验证"};
                self.ui.label(cx,*id).set_text(cx,label);
            }
            if let Some(dt) = dl.datums.get(i) {
                self.ui.label(cx, *id).set_text(
                    cx,
                    &format!("{} [{}] · {}", dt.title_zh, dt.badge_zh, dt.tolerance_spec),
                );
            }
        }
        let ids_c = crate::ui_dsl::adapt::CLEARANCES;
        for (i, id) in ids_c.iter().enumerate() {
            self.ui.label(cx,*id).set_text(cx,"");
            if let Some(row) = dl.clearance_rows.get(i) {
                self.ui
                    .label(cx, *id)
                    .set_text(cx, &format!("{} → {}", row.pair_label, row.offset_label));
            }
        }
        let rules=self.state.allowance_rules();
        let applied=self.state.allowance_status();
        let mut desc=Vec::new();
        for r in &rules {
            use solid_geometry::allowance::Kind;
            let label=match r.kind{Kind::Bore=>"孔径",Kind::Insert=>"预埋孔径（请确认规格）",Kind::End{..}=>["X","Y","Z"].get(r.axis).copied().unwrap_or("?")};
            desc.push(format!("{label} {:.3} → {:.3} mm",r.before_mm,r.after_mm));
        }
        if let Some(plan)=applied {
            desc.push(if self.state.active_part().is_some_and(|p|p.assigned_process.wire_key()==plan.process){
                "已按保存的工艺复测 · 成品待校验".into()
            }else{"工艺已更改，请移除并重新核对".into()});
        }
        self.ui.label(cx,ids!(allowance_text)).set_text(cx,&desc.join("\n"));
        let label=if applied.is_some(){"移除当前件补偿".into()}
            else if rules.is_empty(){"复测当前件".into()}else{format!("确认并应用当前件 {} 处补偿",rules.len())};
        self.ui.button(cx,ids!(btn_allowance)).set_text(cx,&label);
        let wp = self.ui.widget(cx, ids!(btn_datum_pin_mode));
        Self::style_layer_toggle(cx, &wp, dl.pin_mode_active);
        self.ui.button(cx, ids!(btn_datum_pin_mode)).set_text(
            cx,
            if dl.pin_mode_active {
                "📍 3D 批注已开启 ✓"
            } else {
                "📍 开启 3D 批注模式"
            },
        );
        let we = self.ui.widget(cx, ids!(btn_datum_explode));
        Self::style_layer_toggle(cx, &we, dl.explode_check);
        if dl.pins.is_empty() {
            self.ui.label(cx, ids!(lbl_datum_pins_list)).set_text(
                cx,
                "开启批注模式后直接单击 3D 模型表面即可落针 #1 并同步右侧 Octos。",
            );
        } else {
            let lines: Vec<String> = dl
                .pins
                .iter()
                .rev()
                .take(3)
                .map(|p| if let Some(r)=&p.offset { format!("#{} F{} {:+.3} · {:.3} → {:.3} mm",p.pin_num,p.face_id.unwrap_or_default(),r.delta_mm,r.before_mm,r.after_mm) }
                    else {format!("#{} {} F{} · {}",p.pin_num,p.region.as_ref().map_or("批注",|z|z.kind.label()),p.face_id.unwrap_or_default(),truncate_label(&p.note,15))})
                .collect();
            self.ui
                .label(cx, ids!(lbl_datum_pins_list))
                .set_text(cx, &lines.join("\n"));
        }
    }

    pub(super) fn sync_adapt_physical_fit(&self, cx: &mut Cx) {
        let fit = &self.state.physical_fit;
        self.ui.label(cx,ids!(lbl_fit_clash_hdr)).set_text(cx,&fit.summary());
        use crate::v3_engine::FitDisplay;
        for (id,view) in [(ids!(btn_fit_nominal),FitDisplay::Nominal),(ids!(btn_fit_predicted),FitDisplay::Predicted),(ids!(btn_fit_5x),FitDisplay::Magnified)]{
            let scale=fit.scale();
            let selected=match view{FitDisplay::Nominal=>scale==0.,FitDisplay::Predicted=>scale==1.,FitDisplay::Magnified=>scale>1.};
            Self::style_layer_toggle(cx,&self.ui.widget(cx,id),selected && !fit.snap_mode);
        }
        let mut detail=fit.gap_label();
        for c in fit.clashes.iter().take(2) {detail.push_str(&format!("\n{}",c.desc_zh));}
        if let Some((a,b))=&fit.limiting {
            detail.push_str(&format!("\n最低 Cpk · {} / {}",truncate_label(a,12),truncate_label(b,12)));
        }
        self.ui.label(cx,ids!(lbl_fit_clash_detail)).set_text(cx,&detail);
        let (preview,can_apply)=self.state.fit_offer();
        self.ui.label(cx,ids!(lbl_fit_proposal)).set_text(cx,preview);
        self.ui.widget(cx,ids!(lbl_fit_proposal)).set_visible(cx,!preview.is_empty());
        self.ui.widget(cx,ids!(btn_fit_apply)).set_visible(cx,can_apply);
        self.ui.button(cx,ids!(btn_fit_fix)).set_text(cx,"重新核对当前几何与公差");

        let mc_w = self.ui.widget(cx, ids!(mc_chart));
        if let Some(mut mc) = mc_w.borrow_mut::<MonteCarloChart>() {
            mc.set_fit_state(cx, fit.clone());
        }

        let busy=self.state.engineering_pending("assembly_simulate_contact_fit");
        let known=!fit.joints.available.is_empty();
        self.ui.view(cx,ids!(fit_joint_selector)).set_visible(cx,known);
        if known{
            let text=if busy{"核对运动路径…".into()}else{fit.joint_caption()};
            self.ui.label(cx,ids!(lbl_fit_joint)).set_text(cx,&text);
        }
        self.ui.button(cx,ids!(btn_fit_try_sweep)).set_text(cx,if fit.try_sweep_active{"暂停运动"}
            else if !fit.snap_mode && fit.scrubbed && fit.phase_t<1.{"▶ 继续回放"}else if fit.selected_joint.is_some(){"▶ 回放关节"}else{"▶ 回放拆装"});
        self.ui.button(cx,ids!(btn_fit_try_snap)).set_text(cx,
            if fit.try_snap_active{"暂停卡扣"}else if fit.snap_mode && fit.phase_t<1.{"▶ 继续压装"}
            else if fit.snap.is_some(){"▶ 试按卡扣"}else{"检查卡扣参数"});
        let mut line=if fit.snap.is_some(){format!("刚体拆装 · {}",fit.motion_label())}else{fit.motion_label()};
        if fit.frames>0{line=format!("{}\n{line}",fit.path_summary());}
        if let Some(s)=&fit.snap{
            if fit.snap_count>1 {line.push_str(&format!(" · {} / {} 组",s.part_id,fit.snap_count));}
            let band=if s.max_strain_pct>=s.elastic_limit_pct{"超过弹性范围"}else if s.in_comfort_band{"压入范围内"}else{"压入范围外"};
            line.push_str(&format!("\n无摩擦估算 · 压入 {:.2} N · 拔出 {:.2} N\n{band} · 12–25 N · 拖动挡块或按钩尖",s.insertion_force_n,s.retention_force_n));
        }else if fit.snap_issue.is_empty(){line.push_str(" · 卡扣力 —");}
        if !fit.snap_issue.is_empty(){line.push_str(&format!("\n{}",fit.snap_issue));}
        if fit.selected_joint.is_some(){line.push_str(&format!("\n{} 次帧间检查 · 拖动零件或进度条",fit.extra_checks));}
        if !fit.joints.unresolved.is_empty(){line.push_str(&format!("\n{} 个关节缺少可验证的运动范围",fit.joints.unresolved.len()));}
        if let Some([a,b])=&fit.first_contact_pair {
            let hint=fit.first_contact_ratio.map_or("".to_string(),|t|if t==0.{"起点 · ".into()}else{format!("行程 {:.2}% ",t*100.)});
            line.push_str(&format!("\n{hint}首次接触或待核 · {a} / {b}"));
        }
        if !fit.missing_studies.is_empty(){
            let missing=fit.missing_studies.iter().take(3).cloned().collect::<Vec<_>>().join("、");
            line.push_str(&format!("\n缺少静载校核 · {missing}"));
            if fit.missing_studies.len()>3 {line.push_str("… 详见 Octos");}
        }
        self.ui.label(cx, ids!(lbl_fit_contact_detail)).set_text(cx,&line);
        let ws = self.ui.widget(cx, ids!(btn_fit_try_snap));
        let ww = self.ui.widget(cx, ids!(btn_fit_try_sweep));
        Self::style_layer_toggle(cx, &ws, fit.try_snap_active);
        Self::style_layer_toggle(cx, &ww, fit.try_sweep_active);
    }
}
