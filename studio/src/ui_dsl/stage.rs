use makepad_widgets::*;

macro_rules! studio_stage_panel {
    (
        segments: [$($segments:ident),+]
    ) => {
        pub(crate) const SEGMENTS: &[&[LiveId]] = &[$(ids!($segments)),+];

        script_mod! {
            use mod.prelude.fab.*
            use mod.widgets.*

            mod.widgets.SolidStage = View{
                width: Fill
                height: Fill
                flow: Down
                spacing: 0

                // Pure 3D Metal Viewport + Live Paper-Style ISO 2D Blueprint Split (LD-24) + Floating Dial Gauge (LD-21)
                stage_overlay := View{
                    width: Fill
                    height: Fill
                    flow: Overlay

                    stage_split := View{
                        width: Fill
                        height: Fill
                        flow: Right
                        spacing: 0

                        viewport_wrap := View{
                            width: Fill
                            height: Fill
                            viewport_3d := SolidViewport3D{
                                width: Fill
                                height: Fill
                            }
                        }

                        iso_drawing_panel := View{
                            width: Fill
                            height: Fill
                            visible: false
                            flow: Down
                            padding: Inset{top: 40, left: 4, right: 6, bottom: 6}
                            iso_drawing_view := IsoDrawingView{
                                width: Fill
                                height: Fill
                            }
                            sheet_actions := View{
                                width: Fill, height: Fit, flow: Right, spacing: 4, align: Align{y: 0.5}
                                padding: Inset{left: 6, right: 6, top: 1, bottom: 2}
                                sheet_prev := SChipBtn{ text: "‹ 上一件" }
                                sheet_index := SLabelMuted{ width: Fill, text: "1 / 1", draw_text +: { font_size: 7.6 } }
                                sheet_next := SChipBtn{ text: "下一件 ›" }
                                sheet_turn := SChipBtn{ text: "图册翻页" }
                                sheet_operations := SChipBtn{ text: "装配顺序", visible: false }
                                sheet_pdf := SChipBtn{ text: "导出 A3 PDF" }
                            }
                        }
                    }

                    // Floating Native Tactile Dial-Gauge Widget (bottom-right, visible ONLY in LD-21 WallSizing!)
                    dial_gauge_wrap := View{
                        width: Fill
                        height: Fill
                        visible: false
                        align: Align{x: 1.0, y: 1.0}
                        padding: Inset{right: 16, bottom: 58}
                        dial_gauge := TactileDialGauge{
                            width: 184
                            height: 178
                        }
                    }

                    inspection_bar := View{
                        width:Fill height:Fit flow:Right visible:false
                        align:Align{x:0.5 y:0.5} padding:Inset{top:8}
                        SGlass{
                            flow:Right spacing:9 align:Align{y:0.5}
                            padding:Inset{left:5 right:5 top:4 bottom:4}
                            inspection_back := SChipBtn{text:"← 返回 Esc"}
                            inspection_name := SLabelBold{text:""}
                            inspection_cut := SChipBtn{text:"剖切中心"}
                        }
                    }
                    // Top Floating Whisper-Light HUD Bar
                    stage_tools := View{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 12, right: 12, top: 8}
                        spacing: 6

                        hud_crumb := SGlass{
                            flow: Right
                            align: Align{y: 0.5}
                            padding: Inset{left: 9, right: 9, top: 4, bottom: 4}
                            lbl_canvas_crumb := SLabel{
                                text: "整机装配 › 制造单元"
                                draw_text +: { color: #xe4e8f2, text_style: theme.font_regular{ font_size: 8.2 } }
                            }
                        }

                        // v2.4 `3 Adapt` Single-Part vs Indivisible-Unit Scope Toggle
                        adapt_scope_bar := SGlass{
                            visible: false
                            flow: Right
                            align: Align{y: 0.5}
                            padding: Inset{left: 2, right: 2, top: 2, bottom: 2}
                            spacing: 2
                            btn_adapt_scope_part := STabBtn{ text: "单件视图" }
                            btn_adapt_scope_unit := STabBtn{ text: "整组联动" }
                        }

                        stage_sub_pill := RoundedView{
                            width: Fit
                            height: Fit
                            visible: false
                            flow: Right
                            align: Align{y: 0.5}
                            padding: Inset{left: 9, right: 9, top: 4, bottom: 4}
                            draw_bg +: { color: #x2a241aed, border_size: 1.0, border_color: #x8f6b2e, border_radius: 10.0 }
                            lbl_stage_sub_pill := SLabel{
                                text: ""
                                draw_text +: { color: #xf4c96b, text_style: theme.font_bold{ font_size: 8.0 } }
                            }
                        }

                        View{ width: Fill, height: 1 }

                        // 1 Import: 4-Color Mode Switcher (Process | Progress | FEA Stress | Material)
                        import_color_bar := SGlass{
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 2, right: 2, top: 2, bottom: 2}, spacing: 2
                            btn_col_process := STabBtn{ text: "工艺染色" }
                            btn_col_progress := STabBtn{ text: "进展染色" }
                            btn_col_stress := STabBtn{ text: "受力热图" }
                            btn_col_material := STabBtn{ text: "实体原色" }
                        }

                        // 2 Allocate: Process vs Cost Heatmap Switcher
                        alloc_color_bar := SGlass{
                            visible: false
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 2, right: 2, top: 2, bottom: 2}, spacing: 2
                            btn_acol_trace := STabBtn{ text: "挠度" visible:false }
                            btn_acol_process := STabBtn{ text: "工艺" }
                            btn_acol_heat := STabBtn{ text: "成本" }
                            btn_acol_fea := STabBtn{ text: "静载" }
                        }

                        // 3 Adapt · FDM: Bead Color Switcher
                        beads_color_bar := SGlass{
                            visible: false
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 2, right: 2, top: 2, bottom: 2}, spacing: 2
                            btn_bcol_role := STabBtn{ text: "按路径角色" }
                            btn_bcol_speed := STabBtn{ text: "打印速度" }
                            btn_bcol_flow := STabBtn{ text: "体积流量" }
                        }

                        // 3 Adapt · Mold: Demold | DFM Morph | Moldflow | Cooling & Warpage (LD-19!)
                        mold_sub_bar := SGlass{
                            visible: false
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 2, right: 2, top: 2, bottom: 2}, spacing: 2
                            btn_mold_sub_demold := STabBtn{ text: "倒模动画" }
                            btn_mold_sub_morph := STabBtn{ text: "改模仿真" }
                            btn_mold_sub_flow := STabBtn{ text: "充模模流" }
                            btn_mold_sub_cool := STabBtn{ text: "冷却翘曲" }
                        }

                        // 3 Adapt · CNC: 5-Axis | 3-Axis Flip | Collision Check
                        cnc_sub_bar := SGlass{
                            visible: false
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 2, right: 2, top: 2, bottom: 2}, spacing: 2
                            btn_cnc_sub_5ax := STabBtn{ text: "5 轴联动" }
                            btn_cnc_sub_3ax := STabBtn{ text: "3 轴翻面" }
                            btn_cnc_sub_col := STabBtn{ text: "刀轴可达性" }
                        }

                        // 3 Adapt · SLA: Vat Pull-Up | Hollow Section | Support Contacts
                        sla_sub_bar := SGlass{
                            visible: false
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 2, right: 2, top: 2, bottom: 2}, spacing: 2
                            btn_sla_sub_vat := STabBtn{ text: "液槽拉升" }
                            btn_sla_sub_hollow := STabBtn{ text: "抽壳剖面" }
                            btn_sla_sub_sup := STabBtn{ text: "支撑点" }
                        }

                        // 4 Ship: Dual 3D + 2D Blueprint | A4 Assembly Guide | BOM RFQ Table (LD-24!)
                        ship_view_bar := SGlass{
                            visible: false
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 2, right: 2, top: 2, bottom: 2}, spacing: 2
                            btn_ship_view_dual := STabBtn{ text: "3D + 2D 图纸" }
                            btn_ship_view_guide := STabBtn{ text: "A4 装配图册" }
                            btn_ship_view_bom := STabBtn{ text: "BOM 询价表" }
                            btn_virtual_view := STabBtn{ text: "演练层" visible: false }
                        }

                        btn_fullscreen := SBtn{
                            text: "⛶ 全屏"
                            padding: Inset{left: 8, right: 8, top: 4, bottom: 4}
                            draw_bg +: { color: #x22242ced, border_color: #x4a4d5c, border_radius: 4.5 }
                        }
                    }

                    zoom_rail := View{
                        width:Fill height:Fit flow:Right align:Align{y:0.5}
                        padding:Inset{left:12 right:12 top:40}
                        zoom_box := SGlass{
                            flow:Right align:Align{y:0.5} spacing:3
                            padding:Inset{left:4 right:6 top:3 bottom:3}
                            zoom_0 := SChipBtn{text:"L0 整机"}
                            zoom_1 := SChipBtn{text:"L1 分支"}
                            zoom_2 := SChipBtn{text:"L2 部件"}
                            zoom_3 := SChipBtn{text:"L3 单件"}
                            zoom_prev := SChipBtn{text:"‹" visible:false}
                            zoom_sib := SLabelMuted{text:"" visible:false}
                            zoom_next := SChipBtn{text:"›" visible:false}
                            zoom_sum := SLabelMuted{text:""}
                        }
                    }
                    // Bottom-Center Whisper-Light Stage Controls Capsule
                    View{
                        width: Fill
                        height: Fill
                        align: Align{x: 0.5, y: 1.0}
                        padding: Inset{bottom: 10}

                        flow: Down
                        spacing: 4
                        section_bar := SGlass{
                            visible: false, flow: Right, align: Align{y: 0.5}
                            padding: Inset{left: 6, right: 6, top: 3, bottom: 3}, spacing: 4
                            section_x := SChipBtn{text: "X"}
                            section_y := SChipBtn{text: "Y"}
                            section_z := SChipBtn{text: "Z"}
                            section_offset := SectionTrack{width: 128}
                            lbl_section_offset := SLabel{width: 105, text: "50%"}
                            section_flip := SChipBtn{text: "反向"}
                            section_close := SChipBtn{text: "关闭剖切"}
                        }

                        // 1 Import: Peel / Explode / Interior / Section Capsule
                        assembly_peel_bar := SGlass{
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 5, right: 7, top: 4, bottom: 4}, spacing: 3
                            btn_view_full := STabBtn{ text: "完整整机" }
                            btn_view_peel := STabBtn{ text: "动感展开 45%" }
                            btn_view_interior := STabBtn{ text: "仅看内部" }
                            btn_view_section := STabBtn{ text: "剖切" }
                            peel_divider := RoundedView{ width: 1, height: 14, draw_bg +: { color: #x424552, border_radius: 0.0 } }
                            btn_peel_0 := SChipBtn{ text: "0%", padding: Inset{left: 5, right: 5, top: 2, bottom: 2} }
                            btn_peel_45 := SChipBtn{ text: "45%", padding: Inset{left: 5, right: 5, top: 2, bottom: 2} }
                            btn_peel_75 := SChipBtn{ text: "75%", padding: Inset{left: 5, right: 5, top: 2, bottom: 2} }
                            btn_peel_100 := SChipBtn{ text: "100%", padding: Inset{left: 5, right: 5, top: 2, bottom: 2} }
                        }

                        // 2 Allocate: Compact 5-Color Process Share Legend Pill
                        alloc_legend_bar := SGlass{
                            visible: false
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 10, right: 10, top: 4, bottom: 4}
                            lbl_alloc_bar_shares := SLabelDim{ text: "■ 注塑 0%  ■ CNC 0%  ■ FDM 0%  ■ SLA 0%  ■ 外购 0%" }
                        }

                        // 3 Adapt · FDM: Intra-Layer Move Scrubber
                        beads_move_bar := SGlass{
                            visible: false
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 7, right: 9, top: 4, bottom: 4}, spacing: 6
                            btn_beads_play := SBtn{
                                text: "▶"
                                padding: Inset{left: 8, right: 8, top: 3, bottom: 3}
                                draw_bg +: { color: #x1d3528, color_hover: #x264736, border_color: #x47b97a, border_radius: 10.0 }
                                draw_text +: { color: #x6ee6a3 }
                            }
                            lbl_move_counter := SLabel{ text: "单层逐笔 1/1", draw_text +: { font_size: 8.1 } }
                            View{
                                width: Fit, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 2
                                $( $segments := SScrubSeg{} )+
                            }
                            lbl_move_pct := SLabelBold{ text: "78%", draw_text +: { color: #x6ce4a0, font_size: 8.2 } }
                            lbl_nozzle_tag := SLabelDim{ text: "0.4 mm 喷嘴" }
                        }

                        // No result yet. Keep this independent of both side panels.
                        print_model_bar := SGlass{
                            visible: false
                            flow: Down, align: Align{x: 0.5}, spacing: 4
                            padding: Inset{left: 14, right: 14, top: 8, bottom: 8}
                            lbl_model_title := SLabelBold{ text: "", draw_text +: { color: #xe4e7ee, font_size: 8.7 } }
                            lbl_model_reason := SLabelBold{ text: "", draw_text +: { color: #xffc578, font_size: 9.6 } }
                            lbl_model_hint := SLabelDim{ text: "", draw_text +: { color: #xe4e7ee, font_size: 9.0 } }
                        }

                        // 3 Adapt · Mold / CNC / SLA: Animated 4-Phase Process Simulation Timeline
                        sim_timeline_bar := SGlass{
                            visible: false
                            flow: Right, align: Align{y: 0.5}, padding: Inset{left: 7, right: 9, top: 4, bottom: 4}, spacing: 5
                            btn_sim_play := SBtn{
                                text: "▶"
                                padding: Inset{left: 8, right: 8, top: 3, bottom: 3}
                                draw_bg +: { color: #x26243a, color_hover: #x353152, border_color: #x7a65c8, border_radius: 10.0 }
                                draw_text +: { color: #xcab8ff }
                            }
                            btn_sim_p1 := STabBtn{ text: "01 合模" }
                            btn_sim_p2 := STabBtn{ text: "02 充模" }
                            btn_sim_p3 := STabBtn{ text: "03 抽芯倒模" }
                            btn_sim_p4 := STabBtn{ text: "04 顶出" }
                            View{
                                width: Fit, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 2
                                btn_sim_s1 := SScrubSeg{ width: 16 }
                                btn_sim_s2 := SScrubSeg{ width: 16 }
                                btn_sim_s3 := SScrubSeg{ width: 16 }
                                btn_sim_s4 := SScrubSeg{ width: 16 }
                                btn_sim_s5 := SScrubSeg{ width: 16 }
                                btn_sim_s6 := SScrubSeg{ width: 16 }
                            }
                            lbl_sim_pct := SLabelBold{ text: "68%", draw_text +: { color: #x74eba6, font_size: 8.2 } }
                        }
                    }
                    surface_prompt := SGlass{
                        visible:false width:238 height:118 flow:Down spacing:5
                        padding:Inset{left:9 right:9 top:7 bottom:7}
                        draw_bg +:{color:#x1d242ff7 border_color:#x557aab border_radius:8.0}
                        View{
                            width:Fill height:Fit flow:Right align:Align{y:0.5} spacing:4
                            surface_anchor := SLabelBold{width:Fill text:""}
                            surface_close := SChipBtn{width:26 text:"×"}
                        }
                        surface_position := SLabelDim{width:Fill text:""}
                        View{
                            width:Fill height:Fit flow:Right spacing:4
                            surface_note := TextInputFlat{width:Fill height:26 empty_text:"在这个面上添加批注"}
                            surface_pin := SBtn{width:46 text:"落针"}
                        }
                        View{
                            width:Fill height:Fit flow:Right spacing:4
                            surface_preserve := SChipBtn{width:Fill text:"保持" draw_text +:{color:#x6ce8a5}}
                            surface_avoid := SChipBtn{width:Fill text:"避让" draw_text +:{color:#xff8877}}
                            surface_grow := SChipBtn{width:Fill text:"加材" draw_text +:{color:#x75bcff}}
                            surface_lock := SChipBtn{width:65 text:"冻结此面"}
                        }
                    }
                }

                // === DOCKED LOG-SCALE TCO CROSSOVER COCKPIT (LD-18, 2 Allocate ONLY, ZERO OVERLAP!) ===
                allocate_tco_dock := RoundedView{
                    width: Fill
                    height: 204
                    visible: false
                    flow: Right
                    padding: Inset{left: 12, right: 12, top: 8, bottom: 8}
                    spacing: 10
                    draw_bg +: {
                        color: #x23242a
                        border_size: 1.0
                        border_color: #x373944
                        border_radius: 0.0
                    }

                    // Left: Native Makepad Vector Log-Scale TCO Crossover Chart (50 -> 5,000 台)
                    View{
                        width: Fill
                        height: Fill
                        flow: Down
                        spacing: 5
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            cost_heading := SLabelBold{ text: "批量放量与工艺拐点驾驶舱 (50 → 5,000 台 · 单台摊销 TCO)", draw_text +: { font_size: 8.4 } }
                            View{ width: Fill, height: 1 }
                            trade_tabs := View{
                                width: Fit height: Fit flow: Right spacing: 3 visible:false
                                trade_cost := SChipBtn{text:"批量"}
                                trade_score := SChipBtn{text:"评分"}
                                trade_disp := SChipBtn{text:"刚度"}
                                View{
                                    width:Fit height:Fit flow:Right spacing:3
                                    trade_prev := SChipBtn{width:22 text:"‹"}
                                    trade_next := SChipBtn{width:22 text:"›"}
                                }
                            }
                            cost_key := SLabelMuted{ text: "-- 零开模  — 推荐  — 注塑优先" }
                        }
                        tco_chart := TcoCrossoverChart{
                            width: Fill
                            height: Fill
                        }
                    }

                    // Right: 2 Executive KPIs + Pending DFM Savings Card
                    cost_kpis := View{
                        width: 298
                        height: Fill
                        flow: Down
                        spacing: 6

                        View{
                            width: Fill
                            height: Fit
                            flow: Right
                            spacing: 6
                            SCard{
                                width: Fill
                                spacing: 2
                                padding: Inset{left: 9, right: 9, top: 7, bottom: 7}
                                lbl_kpi_tco_hdr := SLabelMuted{ text: "200 台单台 TCO" }
                                lbl_kpi_tco_val := SLabelBold{ text: "¥0", draw_text +: { color: #x6ce4a0, font_size: 13.5 } }
                                lbl_kpi_tco_sub := SLabelMuted{ text: "达标 ✓", draw_text +: { color: #x73e3a4 } }
                            }
                            SCard{
                                width: Fill
                                spacing: 2
                                padding: Inset{left: 9, right: 9, top: 7, bottom: 7}
                                lbl_kpi_tool_hdr := SLabelMuted{ text: "前期开模总投入" }
                                lbl_kpi_tool_val := SLabelBold{ text: "¥0", draw_text +: { color: #xf3f4f6, font_size: 13.5 } }
                                lbl_kpi_tool_sub := SLabelMuted{ text: "比全钢模省 ¥0" }
                            }
                        }

                        SCard{
                            width: Fill
                            height: Fill
                            spacing: 3
                            padding: Inset{left: 10, right: 10, top: 8, bottom: 8}
                            View{
                                width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                                lbl_case := SLabelBold{ text: "逐件静载", draw_text +: { font_size: 8.3 } }
                                View{ width: Fill, height: 1 }
                                lbl_kpi_dfm_val := SLabelBold{ text: "未验证", draw_text +: { color: #x6ce4a0, font_size: 8.5 } }
                            }
                            lbl_kpi_dfm_desc := SWrapMuted{
                                text: ""
                            }
                        }
                    }
                }

                // Bottom ReviewStrip (48px — strictly 1 Emerald Primary CTA + 1 Secondary Action)
                review_strip := RoundedView{
                    width: Fill
                    height: 48
                    flow: Right
                    align: Align{y: 0.5}
                    padding: Inset{left: 14, right: 14}
                    spacing: 10
                    draw_bg +: { color: #x26272c, border_size: 1.0, border_color: #x373943, border_radius: 0.0 }

                    review_pill_wrap := RoundedView{
                        width: Fit, height: Fit, padding: Inset{left: 8, right: 8, top: 3, bottom: 3}
                        draw_bg +: { color: #x1d2f25, border_size: 1.0, border_color: #x3e7d58, border_radius: 4.0 }
                        lbl_review_pill := SLabelBold{ text: "整机汇总", draw_text +: { color: #x6ce39f, font_size: 8.2 } }
                    }

                    lbl_review_summary := SWrap{ max_lines: 2, text_overflow: TextOverflow.Ellipsis, text: "等待载入模型", draw_text +: { color: #xe8ecf5, font_size: 8.6 } }
                    btn_review_sec := SBtn{ text: "按单元预览", padding: Inset{left: 10, right: 10, top: 6, bottom: 6} }
                    btn_review_cta := SEmeraldBtn{ text: "› 进 2 Allocate 分配工艺" }
                    btn_fdm_stop := SBtn{ text: "停止切片", visible: false, padding: Inset{left: 12, right: 12, top: 6, bottom: 6} }
                }

                // Slim Bottom StatusBar (22px)
                status_bar := RoundedView{
                    width: Fill
                    height: 22
                    flow: Right
                    align: Align{y: 0.5}
                    padding: Inset{left: 12, right: 12}
                    draw_bg +: { color: #x1d1e23, border_size: 1.0, border_color: #x2f313a, border_radius: 0.0 }
                    lbl_status_left := SLabelMuted{width: Fill, max_lines: 1, text_overflow: TextOverflow.Ellipsis, text: "● 就绪"}
                    lbl_status_right := SLabelMuted{ text: "就绪" }
                    btn_mcp_retry := SChipBtn{
                        text: "重连引擎", visible: false, height: 18
                        margin: Inset{left: 7}
                        padding: Inset{left: 7, right: 7}
                        draw_text +: { color: #xffca75 }
                    }
                }
            }
        }
    };
}

studio_stage_panel! {
    segments: [btn_mv_1, btn_mv_2, btn_mv_3, btn_mv_4, btn_mv_5, btn_mv_6, btn_mv_7, btn_mv_8]
}
