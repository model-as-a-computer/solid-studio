//! Stage headers, timeline controls and cost chart.
use super::*;

impl App {
    pub(super) fn sync_center_stage_hud(&self, cx: &mut Cx) {
        let stage = self.state.top_stage;
        let proc = self.state.adapt_process;
        let sub_tab = self.state.adapt_sub_tab;
        let is_import = stage == TopStage::Import;
        let is_ship = stage == TopStage::Ship;
        let is_alloc = stage == TopStage::Allocate;
        let is_adapt = stage == TopStage::Adapt;
        let in_proc_sim = is_adapt && sub_tab == AdaptSubTab::ProcessSim;
        let is_unit_scope = in_proc_sim && self.state.adapt_scope == AdaptScopeMode::IndivisibleUnit;
        let is_fdm = in_proc_sim && !is_unit_scope && proc == AdaptProcess::Fdm;
        let show_paths = is_fdm && self.state.current_fdm_slice();
        let tooling = in_proc_sim && !is_unit_scope && self.state.inspecting().is_none();
        let is_mold = tooling && proc == AdaptProcess::Mold;
        let is_cnc = tooling && proc == AdaptProcess::Cnc;
        let is_sla = in_proc_sim && !is_unit_scope && proc == AdaptProcess::Sla;
        let is_sls = in_proc_sim && !is_unit_scope && proc == AdaptProcess::Sls;
        let notice = self.state.preview_notice();
        let is_sim = (is_mold || is_cnc || is_sla || is_sls) && notice.is_none();
        self.ui.view(cx, ids!(print_model_bar)).set_visible(cx, notice.is_some() && self.state.inspecting().is_none());

        // v2.4 `3 Adapt` Single-Part vs Indivisible-Unit Scope Toggle (only in ProcessSim)
        self.ui
            .view(cx, ids!(adapt_scope_bar))
            .set_visible(cx, in_proc_sim);
        if in_proc_sim {
            let wp = self.ui.widget(cx, ids!(btn_adapt_scope_part));
            let wu = self.ui.widget(cx, ids!(btn_adapt_scope_unit));
            Self::style_active_tab(cx, &wp, !is_unit_scope);
            Self::style_active_tab(cx, &wu, is_unit_scope);
        }

        // Top HUD Mode Bars (strictly 1 visible at a time!)
        self.ui
            .view(cx, ids!(import_color_bar))
            .set_visible(cx, is_import);
        self.ui
            .view(cx, ids!(alloc_color_bar))
            .set_visible(cx, is_alloc);
        self.ui
            .view(cx, ids!(beads_color_bar))
            .set_visible(cx, show_paths);
        self.ui
            .view(cx, ids!(mold_sub_bar))
            .set_visible(cx, is_mold && notice.is_none());
        self.ui
            .view(cx, ids!(cnc_sub_bar))
            .set_visible(cx, is_cnc && notice.is_none());
        self.ui
            .view(cx, ids!(sla_sub_bar))
            .set_visible(cx, is_sla && notice.is_none());
        self.ui
            .view(cx, ids!(ship_view_bar))
            .set_visible(cx, is_ship);

        let cut = self.state.current_section();
        self.ui.view(cx,ids!(section_bar)).set_visible(cx,cut.is_some());
        if let Some(plane)=cut {
            for (axis,id) in [(SectionAxis::X,ids!(section_x)),(SectionAxis::Y,ids!(section_y)),(SectionAxis::Z,ids!(section_z))] {
                let button=self.ui.widget(cx,id);
                Self::style_layer_toggle(cx,&button,plane.axis==axis);
            }
            let button=self.ui.widget(cx,ids!(section_flip));
            Self::style_layer_toggle(cx,&button,plane.reverse);
            if let Some(mut track)=self.ui.widget(cx,ids!(section_offset)).borrow_mut::<SectionTrack>(){
                track.sync(cx,plane.ratio);
            }
            let mm=self.ui.widget(cx,ids!(viewport_3d)).borrow::<SolidViewport3D>()
                .and_then(|vp|vp.section_position_mm());
            let value=mm.map(|pos|format!(" · {pos:.2} mm")).unwrap_or_default();
            self.ui.label(cx,ids!(lbl_section_offset)).set_text(cx,&format!("{:.0}%{value}",plane.ratio*100.));
        }

        // Bottom Floating Stage Capsules
        self.ui
            .view(cx, ids!(assembly_peel_bar))
            .set_visible(cx, is_import && self.state.inspecting().is_none());
        self.ui
            .view(cx, ids!(alloc_legend_bar))
            .set_visible(cx, is_alloc && self.state.inspecting().is_none());
        self.ui
            .view(cx, ids!(beads_move_bar))
            .set_visible(cx, show_paths);
        self.ui
            .view(cx, ids!(sim_timeline_bar))
            .set_visible(cx, is_sim);

        let Some(g) = &self.state.graph else {
            return;
        };

        // Top Breadcrumb & Sub-Pill
        if is_ship {
            let preview=self.state.virtual_layer();
            let crumb=if let Some((beads,layer))=preview {
                format!("4 Ship · 虚拟演练 · {layer}/{} 层",beads.layer_count)
            } else {
                format!("4 Ship · {} · {}",self.state.ship_view_mode.label(),
                        truncate_label(&self.state.active_drawing.part_name, 14))
            };
            self.ui.label(cx, ids!(lbl_canvas_crumb)).set_text(cx,&crumb);
            let tab=self.ui.widget(cx,ids!(btn_virtual_view));
            tab.set_visible(cx,self.state.virtual_layer_available());
            Self::style_active_tab(cx,&tab,preview.is_some());
            self.ui.view(cx, ids!(stage_sub_pill)).set_visible(cx, false);
            for (m, id) in [
                (ShipViewMode::Dual3D2D, ids!(btn_ship_view_dual)),
                (ShipViewMode::AssemblyGuide, ids!(btn_ship_view_guide)),
                (ShipViewMode::BomRfq, ids!(btn_ship_view_bom)),
            ] {
                let w = self.ui.widget(cx, id);
                Self::style_active_tab(cx, &w, preview.is_none() && self.state.ship_view_mode == m);
            }
        } else if is_import {
            let crumb = format!(
                "整机装配 ({} 件) · {} 组单元",
                g.rollup.total_parts, g.rollup.unit_count
            );
            self.ui.label(cx, ids!(lbl_canvas_crumb)).set_text(cx, &crumb);
            if g.color_mode == ColorCodeMode::StressHeatmap {
                let fea = &self.state.fea_cache;
                self.ui.view(cx, ids!(stage_sub_pill)).set_visible(cx, true);
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(
                    cx,
                    &format!("{:.2} kg · {}",fea.load_kg,fea.label()),
                );
            } else {
                self.ui.view(cx, ids!(stage_sub_pill)).set_visible(cx, false);
            }

            for (m, id) in [
                (ColorCodeMode::Process, ids!(btn_col_process)),
                (ColorCodeMode::Progress, ids!(btn_col_progress)),
                (ColorCodeMode::StressHeatmap, ids!(btn_col_stress)),
                (ColorCodeMode::Material, ids!(btn_col_material)),
            ] {
                let w = self.ui.widget(cx, id);
                Self::style_active_tab(cx, &w, g.color_mode == m);
            }

            let multi = g.parts.len() > 1;
            for id in [ids!(btn_view_peel), ids!(btn_view_interior), ids!(peel_divider), ids!(btn_peel_0),
                       ids!(btn_peel_45), ids!(btn_peel_75), ids!(btn_peel_100)] {
                self.ui.widget(cx, id).set_visible(cx, multi);
            }
            self.ui.button(cx,ids!(btn_view_full)).set_text(cx, if multi { "完整整机" } else { "实体" });
            let peel_pct = (g.peel_factor * 100.0).round() as u32;
            self.ui
                .button(cx, ids!(btn_view_peel))
                .set_text(cx, &format!("动感展开 {peel_pct}%"));
            for (vm, id) in [
                (PeelViewMode::Full, ids!(btn_view_full)),
                (PeelViewMode::Peel, ids!(btn_view_peel)),
                (PeelViewMode::Interior, ids!(btn_view_interior)),
                (PeelViewMode::Section, ids!(btn_view_section)),
            ] {
                let w = self.ui.widget(cx, id);
                Self::style_active_tab(cx, &w, g.view_mode == vm);
            }
        } else if is_alloc {
            let tco = &self.state.tco_cache;
            self.ui.label(cx, ids!(lbl_canvas_crumb)).set_text(
                cx,
                &format!(
                    "整机工艺分配 ({} 台) · {}",
                    self.state.batch_qty,
                    self.state.strategy.label()
                ),
            );
            self.ui.view(cx, ids!(stage_sub_pill)).set_visible(cx, true);
            self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(
                cx,
                &if tco.steel_beats_alu_qty==0 {"区间内无工艺交点".into()} else {
                    format!("推荐 / 注塑交点 · {} 台",tco.steel_beats_alu_qty)
                },
            );
            let trace=self.state.trade_trace();
            self.ui.button(cx,ids!(btn_acol_trace)).set_visible(cx,trace.trace.is_some());
            self.ui.button(cx,ids!(btn_acol_trace)).set_text(cx,&trace.caption());
            let w_p = self.ui.widget(cx, ids!(btn_acol_process));
            let w_h = self.ui.widget(cx, ids!(btn_acol_heat));
            Self::style_active_tab(cx,&self.ui.widget(cx,ids!(btn_acol_fea)),g.color_mode==ColorCodeMode::StressHeatmap);
            Self::style_active_tab(cx, &w_p, !matches!(g.color_mode,ColorCodeMode::CostHeatmap|ColorCodeMode::StressHeatmap));
            Self::style_active_tab(cx, &w_h, g.color_mode == ColorCodeMode::CostHeatmap);

            let preview=self.state.plan_preview();
            let shares=if let Some((plan,candidate,_))=preview{
                self.ui.label(cx,ids!(lbl_canvas_crumb)).set_text(cx,&format!("工艺预览 · {} · 尚未应用",plan.short_title));
                self.ui.label(cx,ids!(lbl_stage_sub_pill)).set_text(cx,&format!("¥{:.2} / 台",plan.unit_tco_cny));
                candidate.process_shares()
            }else{tco.process_share_pct};
            let share_txt = format!(
                "■ 注塑 {}%  ■ CNC {}%  ■ SLS {}%  ■ FDM {}%  ■ SLA {}%  ■ 外购 {}%",
                shares[0],
                shares[1],
                shares[2],
                shares[3],
                shares[4],
                shares[5]
            );
            self.ui
                .label(cx, ids!(lbl_alloc_bar_shares))
                .set_text(cx, &share_txt);
        } else if is_unit_scope {
            if let Some(u) = self.state.active_unit_for_selected_part() {
                self.ui.label(cx, ids!(lbl_canvas_crumb)).set_text(
                    cx,
                    &format!(
                        "整组 · {} ({} 件)",
                        truncate_label(&u.display_name, 10),
                        u.total_count
                    ),
                );
                self.ui.view(cx, ids!(stage_sub_pill)).set_visible(cx, true);
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(
                    cx,
                    &if !g.unit_priced(u) {format!("● {} · 含无效实体 · 待估",u.process.short_tag())}
                    else {format!(
                        "● {} · ¥{} · 模费 {}",
                        u.process.short_tag(),
                        format_cny(u.unit_cost_cny),
                        format_wan(u.tooling_cost_cny)
                    )},
                );
            }
        } else if let Some(part) = self.state.active_part() {
            let pname = truncate_label(self.state.member_caption(part), 11);
            self.ui.view(cx, ids!(stage_sub_pill)).set_visible(cx, true);

            if let Some(n) = notice {
                let process = if is_sla && self.state.sla.printer_arch == SlaPrinterArch::BottomUpMsla {
                    "MSLA"
                } else {
                    proc.to_process_kind().short_tag()
                };
                self.ui.label(cx, ids!(lbl_canvas_crumb)).set_text(cx, &format!("{pname} · {process}"));
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(cx, &format!("原模型 · {}", n.state));
                self.ui.label(cx, ids!(lbl_model_title)).set_text(cx, &format!("仅显示原模型 · {}", n.state));
                self.ui.label(cx, ids!(lbl_model_reason)).set_text(cx, &truncate_label(&n.reason, 40));
                self.ui.label(cx, ids!(lbl_model_hint)).set_text(cx, &n.hint);
                return;
            }
            if is_fdm {
                self.ui
                    .label(cx, ids!(lbl_canvas_crumb))
                    .set_text(cx, &format!("{pname} · FDM"));
                let preview = self.state.fdm_preview();
                let label = match preview {
                    FdmPreview::Ready(sum) => format!("● {:.2}mm · {:.0}% · {}/{}层",
                        sum.layer_height_mm, sum.infill_pct, self.state.active_layer, sum.layer_count),
                    FdmPreview::Running(seconds) => format!("● 正在切片 · {seconds} 秒"),
                    FdmPreview::Blocked(_) => "● 未切片 · 网格异常".into(),
                    FdmPreview::Failed(_) => "● 切片失败".into(),
                    FdmPreview::Idle => "● 未切片".into(),
                };
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(cx, &label);
                let (FdmPreview::Ready(sum), Some(beads)) = (preview, &self.state.active_beads) else {
                    return;
                };
                self.ui.label(cx, ids!(lbl_nozzle_tag)).set_text(cx, &format!("{:.1} mm 喷嘴", sum.nozzle_mm));
                for (m, id) in [
                    (BeadColorMode::Role, ids!(btn_bcol_role)),
                    (BeadColorMode::Speed, ids!(btn_bcol_speed)),
                    (BeadColorMode::Flow, ids!(btn_bcol_flow)),
                ] {
                    let w = self.ui.widget(cx, id);
                    Self::style_active_tab(cx, &w, self.state.bead_color_mode == m);
                }

                // Horizontal FDM Move Scrubber
                self.ui
                    .button(cx, ids!(btn_beads_play))
                    .set_text(cx, if self.state.move_playing { "⏸" } else { "▶" });
                let max_m = beads.moves_in_layer(self.state.active_layer);
                let cur_m = self.state.active_move.clamp(1, max_m);
                let pct = ((cur_m as f32 / max_m as f32) * 100.0).round() as u32;
                self.ui
                    .label(cx, ids!(lbl_move_counter))
                    .set_text(cx, &format!("第{}层 · {cur_m}/{max_m} 步",self.state.active_layer));
                self.ui
                    .label(cx, ids!(lbl_move_pct))
                    .set_text(cx, &format!("{pct}%"));
                let seg_ids = crate::ui_dsl::stage::SEGMENTS;
                let filled = (((cur_m as f32 / max_m as f32) * 8.0).ceil() as usize).clamp(1, 8);
                for (i, id) in seg_ids.iter().enumerate() {
                    let w = self.ui.widget(cx, *id);
                    let bg = if i < filled {
                        if i + 1 == filled {
                            vec4(0.31, 0.82, 0.54, 1.0)
                        } else {
                            vec4(0.92, 0.56, 0.22, 0.95)
                        }
                    } else {
                        vec4(0.22, 0.24, 0.29, 1.0)
                    };
                    Self::style_box(cx, &w, bg, bg);
                }
            } else if is_mold {
                let m = &self.state.mold;
                let resin = m.active_resin();
                let sub_lbl = match m.sub_mode {
                    MoldSubMode::Demold => "倒模",
                    MoldSubMode::DfmMorph => "改模",
                    MoldSubMode::Moldflow => "模流",
                    MoldSubMode::CoolingWarpage => "冷翘",
                };
                self.ui
                    .label(cx, ids!(lbl_canvas_crumb))
                    .set_text(cx, &format!("{pname} · {sub_lbl}"));
                let pill_txt = match m.sub_mode {
                    MoldSubMode::DfmMorph => self.state.adaptation_status(),
                    MoldSubMode::Moldflow => self.state.fill_label(),
                    MoldSubMode::CoolingWarpage => format!("{} · {}",resin.short_tag,truncate_label(&self.state.cooling_status(),12)),
                    MoldSubMode::Demold => match m.variant {
                        MoldVariant::PassThrough => "插穿方案示意".to_string(),
                        MoldVariant::WithSliders => "双滑块方案示意".to_string(),
                        MoldVariant::Lifter => "斜顶方案示意".to_string(),
                    },
                };
                self.ui
                    .label(cx, ids!(lbl_stage_sub_pill))
                    .set_text(cx, &pill_txt);

                for (sm, id) in [
                    (MoldSubMode::Demold, ids!(btn_mold_sub_demold)),
                    (MoldSubMode::DfmMorph, ids!(btn_mold_sub_morph)),
                    (MoldSubMode::Moldflow, ids!(btn_mold_sub_flow)),
                    (MoldSubMode::CoolingWarpage, ids!(btn_mold_sub_cool)),
                ] {
                    let w = self.ui.widget(cx, id);
                    Self::style_active_tab(cx, &w, m.sub_mode == sm);
                }

                if m.sub_mode == MoldSubMode::CoolingWarpage {
                    let phase_names=["01 充模","02 保压","03 冷却","04 顶出"];
                    let times=self.state.cooling_report().map(|r|r.phases());
                    let labels=[0,1,2,3].map(|i:usize|match times{
                        Some(s)=>format!("{} {:.1}s",phase_names[i],s[i]),
                        None=>phase_names[i].to_string(),
                    });
                    self.sync_sim_timeline_bar(
                        cx,
                        m.playing,
                        m.phase_t,
                        [&labels[0],&labels[1],&labels[2],&labels[3]],
                        vec4(0.22, 0.80, 0.96, 1.0),
                    );
                } else {
                    let phases = if m.sub_mode==MoldSubMode::Moldflow{
                        ["初始注入","前沿展开","流动汇合","末端充填"]
                    }else if m.sub_mode == MoldSubMode::DfmMorph {
                        ["01 原设计", "02 改型", "03 对照", "04 复核"]
                    } else {
                        ["01 合模", "02 充模", "03 抽芯倒模", "04 顶出"]
                    };
                    self.sync_sim_timeline_bar(cx, m.playing, m.phase_t, phases, vec4(0.30, 0.80, 0.55, 1.0));
                }
            } else if is_cnc {
                let c = &self.state.cnc;
                let met = c.compute_metrics(part, self.state.batch_qty);
                self.ui
                    .label(cx, ids!(lbl_canvas_crumb))
                    .set_text(cx, &format!("{pname} · CNC"));
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(
                    cx,
                    &format!(
                        "● A{:+.0}°/C{:.0}° · 去料{:.1}%",
                        met.a_tilt_deg, met.c_rot_deg, met.removal_pct
                    ),
                );
                for (sm, id) in [
                    (CncSubMode::FiveAxis, ids!(btn_cnc_sub_5ax)),
                    (CncSubMode::ThreeAxisFlip, ids!(btn_cnc_sub_3ax)),
                    (CncSubMode::CollisionCheck, ids!(btn_cnc_sub_col)),
                ] {
                    let w = self.ui.widget(cx, id);
                    Self::style_active_tab(cx, &w, c.sub_mode == sm);
                }
                self.sync_sim_timeline_bar(
                    cx,
                    c.playing,
                    c.phase_t,
                    if c.variant!=CncVariant::FiveAxisOneSetup{["01 装夹","02 开粗","03 翻面精铣","04 清根倒角"]}
                    else{["01 装夹", "02 开粗", "03 五轴精铣", "04 清根倒角"]},
                    vec4(0.32, 0.65, 0.98, 1.0),
                );
            } else if is_sla {
                let s = &self.state.sla;
                let met = s.compute_metrics(self.state.active_sla_stack.as_ref());
                let is_msla = s.printer_arch == SlaPrinterArch::BottomUpMsla;
                let (cur_phys, total_phys) = if let Some(st) = &self.state.active_sla_stack {
                    let idx = st.layer_index_for_phase(s.phase_t);
                    (st.physical_layer_for_slab(idx), st.physical_total_layers)
                } else {
                    (met.current_layer, met.total_layers)
                };
                let cur_mv = s.active_laser_move.max(1);
                let tot_mv = s.total_laser_moves.max(cur_mv);
                self.ui.label(cx, ids!(lbl_canvas_crumb)).set_text(
                    cx,
                    &format!("{pname} · {}", if is_msla { "MSLA" } else { "激光SLA" }),
                );
                let pill_txt = if self.state.active_sla_stack.is_none(){
                    if self.state.sla_slicing_in_progress{"正在切片".to_string()}else{"切片未验证".to_string()}
                }else if is_msla {
                    format!(
                        "● 405nm · {cur_phys}/{total_phys}层 · {:.2}cm² · {:.1}N",
                        met.active_area_cm2, met.peel_force_n
                    )
                } else {
                    format!(
                        "● 355nm 激光 · {cur_phys}/{total_phys}层 · 逐笔 {cur_mv}/{tot_mv}",
                    )
                };
                self.ui
                    .label(cx, ids!(lbl_stage_sub_pill))
                    .set_text(cx, &pill_txt);
                self.ui
                    .button(cx, ids!(btn_sla_sub_vat))
                    .set_text(cx, if is_msla { "液槽拉升" } else { "激光扫描" });
                for (sm, id) in [
                    (SlaSubMode::VatPullUp, ids!(btn_sla_sub_vat)),
                    (SlaSubMode::HollowSection, ids!(btn_sla_sub_hollow)),
                    (SlaSubMode::SupportContacts, ids!(btn_sla_sub_sup)),
                ] {
                    let w = self.ui.widget(cx, id);
                    Self::style_active_tab(cx, &w, s.sub_mode == sm);
                }
                let phases = if is_msla {
                    ["01 压膜定位", "02 UV 曝光", "03 FEP 剥离", "04 回落浸液"]
                } else {
                    ["01 刮刀铺液", "02 轮廓扫描", "03 45°/135°填充", "04 层固化"]
                };
                self.sync_sim_timeline_bar(
                    cx,
                    s.playing || s.sla_move_playing,
                    s.sub_beat_t,
                    phases,
                    vec4(0.68, 0.47, 0.95, 1.0),
                );
            } else if is_sls {
                self.ui
                    .label(cx, ids!(lbl_canvas_crumb))
                    .set_text(cx, &format!("{pname} · SLS 尼龙烧结"));
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(
                    cx,
                    &format!(
                        "● {} · 截面高度 {:.0}%",
                        self.state.sls.material_label,
                        self.state.sls.phase_t * 100.0
                    ),
                );
                self.sync_sim_timeline_bar(
                    cx,
                    self.state.sls.playing,
                    self.state.sls.phase_t,
                    ["底部", "1/3 高度", "2/3 高度", "顶部"],
                    vec4(0.15, 0.82, 0.81, 1.0),
                );
            } else if in_proc_sim && proc == AdaptProcess::SheetMetal {
                self.ui
                    .label(cx, ids!(lbl_canvas_crumb))
                    .set_text(cx, &format!("{pname} · 钣金折弯与激光 DXF"));
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(
                    cx,
                    &format!("● {}", self.state.phase4.sheet_material.label()),
                );
            } else if in_proc_sim && proc == AdaptProcess::VacuumCast {
                self.ui
                    .label(cx, ids!(lbl_canvas_crumb))
                    .set_text(cx, &format!("{pname} · 硅胶复模"));
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(
                    cx,
                    &format!(
                        "● {} · 批量 {} 套",
                        self.state.phase4.vacuum_resin.label(),
                        self.state.batch_qty
                    ),
                );
            } else if sub_tab == AdaptSubTab::WallSizing {
                self.ui
                    .label(cx, ids!(lbl_canvas_crumb))
                    .set_text(cx, &format!("{pname} · 壁厚反算"));
                let opt = self.state.wall_sizing.active_option();
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(
                    cx,
                    &if opt.is_some_and(|o|o.modeled.is_some()){
                        format!("位移 {:.3} / {:.2} mm",opt.unwrap().deflection_mm,self.state.wall_sizing.max_deflection_mm)
                    }else{"尚无已验证的反算实体".into()},
                );
            } else if sub_tab == AdaptSubTab::DatumLock {
                self.ui
                    .label(cx, ids!(lbl_canvas_crumb))
                    .set_text(cx, "几何特征与 3D 批注");
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(
                    cx,
                    &format!(
                        "● {} 处候选基准 · 批注针 {} 处",
                        self.state.datum_lock.datums.len(),
                        self.state.datum_lock.pins.len()
                    ),
                );
            } else if sub_tab == AdaptSubTab::PhysicalFit {
                self.ui
                    .label(cx, ids!(lbl_canvas_crumb))
                    .set_text(cx, "变形后物理试装与良率仿真");
                self.ui.label(cx, ids!(lbl_stage_sub_pill)).set_text(
                    cx,
                    &format!(
                        "● {} · {}",
                        self.state.physical_fit.yield_label(),
                        self.state.physical_fit.summary()
                    ),
                );
            }
        }
    }

    pub(super) fn sync_sim_timeline_bar(
        &self,
        cx: &mut Cx,
        playing: bool,
        phase_t: f32,
        phase_labels: [&str; 4],
        accent: Vec4f,
    ) {
        self.ui
            .button(cx, ids!(btn_sim_play))
            .set_text(cx, if playing { "⏸" } else { "▶" });
        let p_ids = [
            ids!(btn_sim_p1),
            ids!(btn_sim_p2),
            ids!(btn_sim_p3),
            ids!(btn_sim_p4),
        ];
        let cycle=self.state.active_cooling_cycle();
        let active_idx = cycle.as_ref().map_or(((phase_t*4.).floor() as usize).min(3),|r|r.phase_index(phase_t));
        for (i, id) in p_ids.iter().enumerate() {
            self.ui.button(cx, *id).set_text(cx, phase_labels[i]);
            let w = self.ui.widget(cx, *id);
            Self::style_active_tab(cx, &w, i == active_idx);
        }
        let seg_ids = [
            ids!(btn_sim_s1),
            ids!(btn_sim_s2),
            ids!(btn_sim_s3),
            ids!(btn_sim_s4),
            ids!(btn_sim_s5),
            ids!(btn_sim_s6),
        ];
        let filled = ((phase_t * 6.0).ceil() as usize).clamp(1, 6);
        for (i, id) in seg_ids.iter().enumerate() {
            let w = self.ui.widget(cx, *id);
            let bg = if i < filled {
                accent
            } else {
                vec4(0.22, 0.24, 0.29, 1.0)
            };
            Self::style_box(cx, &w, bg, bg);
        }
        self.ui
            .label(cx, ids!(lbl_sim_pct))
            .set_text(cx,&cycle.map_or_else(||format!("{}%",(phase_t*100.).round()as u32),
                |r|format!("{:.1}s",phase_t*r.phases().iter().sum::<f32>())));
    }

    pub(super) fn sync_allocate_tco_dock(&self, cx: &mut Cx) {
        let tco = &self.state.tco_cache;
        let preview=self.state.review_candidate();
        let (quantity,cost,tool)=preview.map_or((tco.batch_qty,tco.active_unit_tco_cny,tco.active_tooling_cny),
            |(p,b,_)|(b,p.unit_tco_cny,p.mold_capex_cny));
        let preview_study=self.state.review_stress();
        let chart_w = self.ui.widget(cx, ids!(tco_chart));
        if let Some(mut chart) = chart_w.borrow_mut::<TcoCrossoverChart>() {
            let p=self.state.trade_plot();
            for (axis,id) in [(TradeAxis::Batch,ids!(trade_cost)),(TradeAxis::Score,ids!(trade_score)),(TradeAxis::Displacement,ids!(trade_disp))]{
                Self::style_layer_toggle(cx,&self.ui.widget(cx,id),p.axis==axis);
            }
            for id in [ids!(trade_prev),ids!(trade_next)]{
                self.ui.widget(cx,id).set_visible(cx,p.points.len()>1);
            }
            chart.set_analysis(cx, tco.clone(),p);
        };

        self.ui
            .label(cx, ids!(lbl_kpi_tco_hdr))
            .set_text(cx, &format!("{} {quantity} 台单价",if preview.is_some(){"预览"}else{"当前"}));
        self.ui
            .label(cx, ids!(lbl_kpi_tco_val))
            .set_text(cx, &if tco.unpriced>0 {"待估".into()} else {format!("¥{}", format_cny(cost))});
        let vs_target = tco.target_budget_cny - cost;
        let tco_sub = if tco.unpriced>0 {format!("{} 件需修复",tco.unpriced)} else if tco.target_budget_cny<=0.0 { "未设置单台预算".into() } else if vs_target >= 0.0 {
            format!("低于目标红线 ¥{} ✓", format_cny(vs_target))
        } else {
            format!("高于红线 ¥{} · 建议改模", format_cny(-vs_target))
        };
        self.ui.label(cx, ids!(lbl_kpi_tco_sub)).set_text(cx, &tco_sub);

        self.ui
            .label(cx, ids!(lbl_kpi_tool_val))
            .set_text(cx, &if tco.unpriced>0 {"待估".into()} else {format_wan(tool)});
        self.ui.label(cx, ids!(lbl_kpi_tool_sub)).set_text(
            cx,
            &if tco.unpriced>0 {"修复后核价".into()}else if preview.is_some(){format!("当前 {}",format_wan(tco.active_tooling_cny))}else if !tco.available[2]{"工艺受限".to_string()}else{format!("注塑优先需 {}", format_wan(tco.steel_tooling_cny))},
        );

        let unknown=crate::model::FeaAssemblySummary::default();
        let fea=if preview.is_some(){preview_study.as_ref().unwrap_or(&unknown)}else{&self.state.fea_cache};
        self.ui.label(cx,ids!(lbl_case)).set_text(cx,if preview.is_some(){"预览 · 逐件静载"}else{"当前 · 逐件静载"});
        let (verdict,color)=if !fea.complete {("未验证",vec4(0.93,0.77,0.4,1.))}
            else if !fea.all_safe {("未达标",vec4(1.,0.52,0.46,1.))}
            else {("达标",vec4(0.46,0.92,0.65,1.))};
        Self::style_text_color(cx,&self.ui.widget(cx,ids!(lbl_kpi_dfm_val)),color);
        self.ui.label(cx,ids!(lbl_kpi_dfm_val)).set_text(cx,verdict);
        let label=if !fea.complete{"缺少完整静载结果".to_string()}else if preview.is_some(){
            format!("{:.2}/{:.2}×",fea.weakest_fos,fea.target)
        }else{fea.label()};
        self.ui.label(cx,ids!(lbl_kpi_dfm_desc)).set_text(cx,&format!(
            "{} kg · 安全系数 / 目标 {}\n{}\n各件单独静载，未模拟装配载荷分配。",preview.map_or(fea.load_kg,|(_,_,kg)|kg),label,truncate_label(&fea.note,42)));
    }
}
