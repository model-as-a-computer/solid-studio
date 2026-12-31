use makepad_widgets::*;

macro_rules! studio_adapt_panel {
    (
        clearances: [$($clearances:ident),+]
    ) => {
        pub(crate) const CLEARANCES: &[&[LiveId]] = &[$(ids!($clearances)),+];

        script_mod! {
            use mod.prelude.fab.*
            use mod.widgets.*

            mod.widgets.SolidEngineering = View{
                width: Fill
                height: Fill
                flow: Down
                spacing: 5
                visible: false

                // Top-Level v3.0 Engineering Analysis Sub-Tab Bar (LD-21..23)
                RoundedView{
                    width: Fill
                    height: Fit
                    flow: Right
                    align: Align{y: 0.5}
                    padding: Inset{left: 2, right: 2, top: 2, bottom: 2}
                    spacing: 2
                    draw_bg +: { color: #x191b22, border_size: 1.0, border_color: #x343846, border_radius: 4.5 }
                    btn_subtab_sim := STabBtn{ width: Fill, text: "工艺仿真" }
                    btn_subtab_wall := STabBtn{ width: Fill, text: "壁厚反算" }
                    btn_subtab_datum := STabBtn{ width: Fill, text: "基准公差" }
                    btn_subtab_fit := STabBtn{ width: Fill, text: "物理试装" }
                }

                // 7-Process Independent Option Switcher (shown in ProcessSim sub-tab!)
                adapt_proc_tabs := View{
                    width: Fill
                    height: Fit
                    flow: Down
                    spacing: 3
                    RoundedView{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 2, right: 2, top: 2, bottom: 2}
                        spacing: 2
                        draw_bg +: { color: #x1c1d22, border_size: 1.0, border_color: #x343640, border_radius: 4.5 }
                        btn_proc_fdm := SProcessTab{ text: "FDM" }
                        btn_proc_mold := SProcessTab{ text: "注塑" }
                        btn_proc_cnc := SProcessTab{ text: "CNC" }
                        btn_proc_sla := SProcessTab{ text: "SLA" }
                        btn_proc_sls := SProcessTab{ text: "SLS" }
                    }
                    RoundedView{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 2, right: 2, top: 2, bottom: 2}
                        spacing: 2
                        draw_bg +: { color: #x191c24, border_size: 1.0, border_color: #x303645, border_radius: 4.5 }
                        btn_proc_sheet := SProcessTab{ text: "钣金 · DXF" }
                        btn_proc_vcast := SProcessTab{ text: "硅胶复模" }
                    }
                }
                lbl_process_unavailable := SWrap{
                    visible: false
                    width: Fill
                    padding: Inset{left: 3, right: 3}
                    text: ""
                    draw_text +: { color: #xffca84 }
                }

                // Active Part Header Card + Group Component Stepper (`◀ 1/8 ▶` + `精调此件 →`)
                SCard{
                    spacing: 3
                    padding: Inset{left: 9, right: 9, top: 6, bottom: 6}
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                        lbl_adapt_part_name := SLabelBold{ text: "当前部件", draw_text +: { font_size: 8.8 } }
                        View{ width: Fill, height: 1 }
                        lbl_adapt_unit_badge := SLabelMuted{ text: "制造单元", draw_text +: { color: #x73e3a4 } }
                    }
                    lbl_adapt_part_spec := SLabelMuted{ text: "尺寸与体积" }
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                        btn_adapt_prev_part := SChipBtn{ text: "◀", padding: Inset{left: 6, right: 6, top: 1.5, bottom: 1.5} }
                        lbl_adapt_unit_idx := SLabelMuted{ text: "1/1", draw_text +: { color: #x7bc2ff, font_size: 7.8 } }
                        btn_adapt_next_part := SChipBtn{ text: "▶", padding: Inset{left: 6, right: 6, top: 1.5, bottom: 1.5} }
                        View{ width: Fill, height: 1 }
                        btn_adapt_group := SChipBtn{
                            text:"编组", visible:false
                            padding: Inset{left:5,right:5,top:1.5,bottom:1.5}
                        }
                        btn_adapt_unit_lock := SChipBtn{
                            text: "锁组", visible: false
                            padding: Inset{left: 6, right: 6, top: 1.5, bottom: 1.5}
                        }
                        btn_adapt_drill_single := SChipBtn{
                            text: "精调此件 →"
                            padding: Inset{left: 7, right: 7, top: 1.5, bottom: 1.5}
                            draw_bg +: { color: #x193125, color_hover: #x224433, border_color: #x3b8c60 }
                            draw_text +: { color: #x73e3a4 }
                        }
                    }
                }

                btn_process_compare := SBtn{
                    width: Fill, text: "五工艺对比"
                    draw_text +: {color: #x9fcaf7}
                }
                process_comparison := ScrollYView{
                    width: Fill, height: Fill, flow: Down, spacing: 5
                    visible: false
                    lbl_compare_heading := SLabelBold{ text:"" }
                    btn_compare_fdm := SVariantBtn{text:"FDM"}
                    btn_compare_mold := SVariantBtn{text:"注塑"}
                    btn_compare_cnc := SVariantBtn{text:"CNC"}
                    btn_compare_sla := SVariantBtn{text:"SLA"}
                    btn_compare_sls := SVariantBtn{text:"SLS"}
                    SCard{
                        lbl_compare_budget := SWrap{ text:"", draw_text +: {color: #x98dcc3} }
                        lbl_compare_guidance := SWrap{ text:"" }
                        lbl_compare_basis := SWrapMuted{ text:"" }
                    }
                }

                // --- 3A. Pure FDM 3-Variant Printing Workbench (Matches Mold / CNC / SLA Grammar!) ---
                adapt_fdm := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 6

                    fdm_problem := SCard{
                        visible: false
                        draw_bg +: { color: #x342a20, border_color: #x876037 }
                        lbl_fdm_problem := SLabelBold{ text: "", draw_text +: { color: #xffcc80 } }
                        lbl_fdm_reason := SWrap{ text: "" }
                        btn_fdm_alternative := SChipBtn{ width: Fill, text: "", visible: false }
                    }
                    SLabelBold{ text: "FDM 打印方案对比 (3 选 1)", draw_text +: { font_size: 8.1 } }
                    btn_fdm_fa := SVariantBtn{ text: "F-A 结构强化 · 0.20mm · 30% 螺旋体 ★" }
                    btn_fdm_fb := SVariantBtn{ text: "F-B 快速验证 · 0.28mm · 15% 网格" }
                    btn_fdm_fc := SVariantBtn{ text: "F-C 精细外观 · 0.16mm · 20% 螺旋体 + 支撑" }

                    SCard{
                        spacing: 5
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            SLabelBold{ text: "喷嘴、耗材与切片微调", draw_text +: { font_size: 8.1 } }
                            View{ width: Fill, height: 1 }
                            lbl_fdm_layers := SLabelMuted{ text: "0 层" }
                        }
                        lbl_fdm_params := SLabelDim{ text: "PETG-CF · 0.4mm 喷嘴 · 层高 0.20mm · 30% 螺旋体" }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_fdm_noz_04 := SChipBtn{ width: Fill, text: "0.4mm" }
                            btn_fdm_noz_06 := SChipBtn{ width: Fill, text: "0.6mm" }
                            btn_fdm_fil_petg := SChipBtn{ width: Fill, text: "PETG-CF" }
                            btn_fdm_fil_pla := SChipBtn{ width: Fill, text: "PLA+" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_fdm_infill_20 := SChipBtn{ width: Fill, text: "20% 螺旋" }
                            btn_fdm_infill_30 := SChipBtn{ width: Fill, text: "30% 螺旋" }
                            btn_fdm_grid := SChipBtn{ width: Fill, text: "网格" }
                            btn_fdm_sup := SChipBtn{ width: Fill, text: "支撑 ✓" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_fdm_tree_sup := SChipBtn{ width: Fill, text: "树状支撑" }
                            btn_fdm_auto_orient := SChipBtn{ width: Fill, text: "🧭 最优摆放" }
                            btn_fdm_auto_nest := SChipBtn{ width: Fill, text: "📦 多件排盘" }
                        }
                        lbl_fdm_nest_summary := SWrapMuted{
                            visible: false
                            text: ""
                            draw_text +: { color: #x7dd4ff, font_size: 7.4 }
                        }
                    }

                    fdm_path_layers := SCard{
                        spacing: 5
                        SLabelBold{ text: "3D 挤丝仿真图层", draw_text +: { font_size: 8.0 } }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_flay_outer := SChipBtn{ width: Fill, text: "外墙 ✓" }
                            btn_flay_inner := SChipBtn{ width: Fill, text: "内墙 ✓" }
                            btn_flay_infill := SChipBtn{ width: Fill, text: "填充 ✓" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_flay_sup := SChipBtn{ width: Fill, text: "支撑 ✓" }
                            btn_flay_travel := SChipBtn{ width: Fill, text: "空走 ✓" }
                            btn_flay_ghost := SChipBtn{ width: Fill, text: "待打轮廓 ✓" }
                        }
                    }
                }

                // --- 3B. Injection Mold Controls (LD-17 Demold + LD-17A DFM Morph + LD-19 Cooling & Warpage) ---
                adapt_mold := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 5
                    visible: false

                    // Shared 50-Resin Engineering Polymer Selector (Tool 46 parity)
                    SCard{
                        spacing: 4
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 3
                            lbl_mold_mat_name := SLabelBold{ width: Fill, text: "PC/ABS (奇美 PC-345K)", draw_text +: { font_size: 8.1 } }
                            btn_mat_prev := SChipBtn{ text: "◀", padding: Inset{left: 5, right: 5, top: 1.5, bottom: 1.5} }
                            lbl_mat_idx := SLabelMuted{ text: "1/50", draw_text +: { color: #x7bc2ff, font_size: 7.5 } }
                            btn_mat_next := SChipBtn{ text: "▶", padding: Inset{left: 5, right: 5, top: 1.5, bottom: 1.5} }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 3
                            btn_mat_pcabs := SChipBtn{ width: Fill, text: "PC/ABS", padding: Inset{left: 3, right: 3, top: 2, bottom: 2} }
                            btn_mat_abs := SChipBtn{ width: Fill, text: "ABS", padding: Inset{left: 3, right: 3, top: 2, bottom: 2} }
                            btn_mat_pa66gf := SChipBtn{ width: Fill, text: "PA66+GF", padding: Inset{left: 3, right: 3, top: 2, bottom: 2} }
                            btn_mat_pc := SChipBtn{ width: Fill, text: "PC", padding: Inset{left: 3, right: 3, top: 2, bottom: 2} }
                            btn_mat_pom := SChipBtn{ width: Fill, text: "POM", padding: Inset{left: 3, right: 3, top: 2, bottom: 2} }
                        }
                        lbl_mold_mat_spec := SLabelMuted{ text: "缩水 0.55% · 模温 70°C · 顶出屈服 32 MPa · ¥28.5/kg", draw_text +: { font_size: 7.4 } }
                    }

                    // Phase 4 Deep Mold DFM: Wall-Thickness Map, Sink Marks, Weld Lines, Parting Line & Ribs
                    SCard{
                        spacing: 4
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        draw_bg +: { color: #x1a2622, border_color: #x327154 }
                        SLabelBold{ text: "壁厚分布 · 缩痕 · 熔接线 · 分型面", draw_text +: { color: #x73e3a4, font_size: 7.9 } }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_mold_dfm_audit := SChipBtn{ width: Fill, text: "📊 深度诊断" }
                            btn_mold_add_ribs := SChipBtn{ width: Fill, text: "➕ 均厚加强筋" }
                        }
                        lbl_mold_dfm_summary := SWrapMuted{
                            visible: false
                            text: ""
                            draw_text +: { color: #x9be8bf, font_size: 7.3 }
                        }
                    }

                    adapt_mold_fill := View{
                        width: Fill, height: Fit, flow: Down, spacing: 5, visible: false
                        SLabelBold{ text: "浇口布置 · 单件估价含模费摊销", draw_text +: { font_size: 8.0 } }
                        btn_fill_0 := SVariantBtn{ text: "G0 三点冷流道" }
                        btn_fill_1 := SVariantBtn{ text: "G1 四点热流道" }
                        btn_fill_2 := SVariantBtn{ text: "G2 双阀顺序" }
                        btn_fill_3 := SVariantBtn{ text: "G3 五点热流道" }
                        SCard{
                            spacing: 5
                            SLabelBold{ text: "表面充模估算 · 材料族流变参数", draw_text +: { font_size: 8.1 } }
                            View{
                                width: Fill, height: Fit, flow: Right, spacing: 3
                                btn_fill_t := SChipBtn{ width: Fill, text: "时间" }
                                btn_fill_c := SChipBtn{ width: Fill, text: "温度" }
                                btn_fill_p := SChipBtn{ width: Fill, text: "腔压" }
                                btn_fill_w := SChipBtn{ width: Fill, text: "汇合线", padding: Inset{left: 2, right: 2, top: 3, bottom: 3} }
                                btn_fill_v := SChipBtn{ width: Fill, text: "排气" }
                            }
                            lbl_fill_detail := SWrapMuted{ text: "正在计算" }
                        }
                    }
                    // Demold sub-controls (LD-17)
                    adapt_mold_demold := View{
                        width: Fill
                        height: Fit
                        flow: Down
                        spacing: 5

                        SLabelBold{ text: "倒扣与脱模方案对比 (3 选 1)", draw_text +: { font_size: 8.1 } }
                        btn_mold_ma := SVariantBtn{ text: "M-A 双滑块方案" }
                        btn_mold_mb := SVariantBtn{ text: "M-B 改为插穿直通孔 · 0 滑块 ★" }
                        btn_mold_mc := SVariantBtn{ text: "M-C 阶梯分型 + 1 组斜顶" }

                        SCard{
                            spacing: 5
                            View{
                                width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                                SLabelBold{ text: "模材寿命与穴数", draw_text +: { font_size: 8.0 } }
                                View{ width: Fill, height: 1 }
                                lbl_mold_steel_life := SLabelMuted{ text: "7075 铝模 · 3k–5k 模" }
                            }
                            View{
                                width: Fill, height: Fit, flow: Right, spacing: 4
                                btn_steel_alu := SChipBtn{ width: Fill, text: "7075 铝模" }
                                btn_steel_p20 := SChipBtn{ width: Fill, text: "P20 钢模" }
                                btn_steel_718h := SChipBtn{ width: Fill, text: "718H 钢模" }
                            }
                            View{
                                width: Fill, height: Fit, flow: Right, spacing: 4
                                btn_cav_1 := SChipBtn{ width: Fill, text: "一模一穴 (基准)" }
                                btn_cav_2 := SChipBtn{ width: Fill, text: "一模两穴 (+45%)" }
                            }
                        }

                        SCard{
                            spacing: 5
                            SLabelBold{ text: "3D 倒模动画图层", draw_text +: { font_size: 8.0 } }
                            View{
                                width: Fill, height: Fit, flow: Right, spacing: 4
                                btn_mlay_cav := SChipBtn{ width: Fill, text: "上下模仁 ✓" }
                                btn_mlay_parting := SChipBtn{ width: Fill, text: "发光分型线 ✓" }
                                btn_mlay_sliders := SChipBtn{ width: Fill, text: "侧滑块 ✓" }
                            }
                            View{
                                width: Fill, height: Fit, flow: Right, spacing: 4
                                btn_mlay_ejectors := SChipBtn{ width: Fill, text: "顶针阵列 ✓" }
                                btn_mlay_draft := SChipBtn{ width: Fill, text: "拔模斜度热图 ✓" }
                            }
                        }
                    }

                    // DFM Morph sub-controls (LD-17A)
                    adapt_mold_morph := View{
                        width: Fill
                        height: Fit
                        flow: Down
                        spacing: 6
                        visible: false

                        SLabelBold{ text: "开模几何微调仿真 (4 项可逐项开关)", draw_text +: { font_size: 8.1 } }
                        btn_morph_fillet := SVariantBtn{ text: "☑ 自动倒圆角 (R0 → R2.5 mm)" }
                        btn_morph_draft := SVariantBtn{ text: "☑ 四壁加拔模斜度 (0° → +1.5°)" }
                        btn_morph_pass := SVariantBtn{ text: "☑ 侧耳改插穿直通位 (去滑块)" }
                        btn_morph_shell := SVariantBtn{ text: "☑ 局部厚壁均厚抽壳 (防缩水痕)" }
                        btn_morph_ghost := SChipBtn{ width: Fill, text: "☑ 叠放紫色原设计轮廓 (Ghost)" }

                        SCard{
                            spacing: 4
                            draw_bg +: { color: #x1d2b23, border_color: #x3a7654 }
                            SLabelBold{ text: "改模前后收益与外观核验", draw_text +: { color: #x73e3a4, font_size: 8.1 } }
                            lbl_morph_delta := SLabelDim{ text: "外观最大偏移：≤ 0.8 mm（肉眼无感）" }
                            lbl_morph_tool_diff := SLabelDim{ text: "模具投入：¥0 → ¥0" }
                            lbl_morph_unit_diff := SLabelBold{ text: "单件成本：¥0 → ¥0", draw_text +: { color: #x6ce4a0, font_size: 8.3 } }
                        }
                    }

                    // LD-19 Cooling Channels + 5x Warpage + Ejector Stress sub-controls
                    adapt_mold_cooling := View{
                        width: Fill
                        height: Fit
                        flow: Down
                        spacing: 5
                        visible: false

                        SLabelBold{ text: "冷却水路与翘曲视图", draw_text +: { font_size: 8.0 } }
                        RoundedView{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            padding: Inset{left: 2, right: 2, top: 2, bottom: 2}, spacing: 2
                            draw_bg +: { color: #x191a1f, border_size: 1.0, border_color: #x343640, border_radius: 5.0 }
                            btn_cool_conformal := STabBtn{ width: Fill, text: "随形水路" }
                            btn_cool_straight := STabBtn{ width: Fill, text: "直钻水路 (基准)" }
                        }
                        RoundedView{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            padding: Inset{left: 2, right: 2, top: 2, bottom: 2}, spacing: 2
                            draw_bg +: { color: #x191a1f, border_size: 1.0, border_color: #x343640, border_radius: 5.0 }
                            btn_warp_1x := STabBtn{ width: Fill, text: "1× 位移" }
                            btn_warp_5x := STabBtn{ width: Fill, text: "5× 翘曲" }
                            btn_warp_comp := STabBtn{ width: Fill, text: "反向预览" }
                        }

                        SCard{
                            spacing: 4
                            padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                            View{
                                width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                                SLabelBold{ text: "1 · 保压与三维冷却", draw_text +: { font_size: 7.9 } }
                                View{ width: Fill, height: 1 }
                                lbl_cool_cycle_badge := SLabelMuted{ text: "未验证", draw_text +: { color: #x6ce4a0, font_size: 7.6 } }
                            }
                            lbl_cool_cycle := SLabelDim{ text: "等待冷却计算" }

                            View{
                                width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                                SLabelBold{ text: "2 · 出模翘曲与公差", draw_text +: { font_size: 7.9 } }
                                View{ width: Fill, height: 1 }
                                lbl_cool_warp_badge := SLabelMuted{ text: "未验证", draw_text +: { color: #x6ce4a0, font_size: 7.6 } }
                            }
                            lbl_cool_warp := SLabelDim{ text: "等待热弹性计算" }

                            View{
                                width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                                SLabelBold{ text: "3 · 射线脱模与顶针防顶白", draw_text +: { font_size: 7.9 } }
                                View{ width: Fill, height: 1 }
                                lbl_cool_eject_badge := SLabelMuted{ text: "未验证", draw_text +: { color: #x6ce4a0, font_size: 7.6 } }
                            }
                            lbl_cool_eject := SLabelDim{ text: "等待顶出应力计算" }
                            btn_cool_fix_pins := SChipBtn{
                                width: Fill
                                text: "切换直径并重算"
                                padding: Inset{left: 6, right: 6, top: 3.5, bottom: 3.5}
                                draw_bg +: { color: #x2b2419, color_hover: #x3a3020, border_color: #xa67c33 }
                                draw_text +: { color: #xf4ca72 }
                            }
                        }

                        SCard{
                            spacing: 4
                            padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                            SLabelBold{ text: "仿真图层 · 热物性按材料族估算", draw_text +: { font_size: 7.9 } }
                            View{
                                width: Fill, height: Fit, flow: Right, spacing: 4
                                btn_cl_pipes := SChipBtn{ width: Fill, text: "冷却水路 ✓" }
                                btn_cl_heat := SChipBtn{ width: Fill, text: "翘曲热图 ✓" }
                                btn_cl_ghost := SChipBtn{ width: Fill, text: "原廓对比 ✓" }
                            }
                            View{
                                width: Fill, height: Fit, flow: Right, spacing: 4
                                btn_cl_pins := SChipBtn{ width: Fill, text: "顶针应力 ✓" }
                                btn_cl_housing := SChipBtn{ width: Fill, text: "模仁外壳 ✓" }
                            }
                        }
                    }
                }

                // --- 3C. 5-Axis Trunnion CNC Controls (LD-17B) ---
                adapt_cnc := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 6
                    visible: false

                    SLabelBold{ text: "五轴与三轴工艺权衡 (3 选 1)", draw_text +: { font_size: 8.1 } }
                    btn_cnc_ca := SVariantBtn{ text: "C-A 5 轴联动一次成型" }
                    btn_cnc_cb := SVariantBtn{ text: "C-B 3 轴 2 次装夹 + 扩角 R3.0" }
                    btn_cnc_cc := SVariantBtn{ text: "C-C 3 轴 2 次装夹 (保留尖角)" }

                    SCard{
                        spacing: 4
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            SLabelBold{ text: "装夹示意与刀轴可达性", draw_text +: { font_size: 8.0 } }
                            View{ width: Fill, height: 1 }
                            lbl_cnc_removal := SLabelMuted{ text: "去料率 64%", draw_text +: { color: #x7bc2ff } }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 8
                            lbl_cnc_a_deg := SLabelBold{ width: Fill, text: "A 轴 +26.0°", draw_text +: { color: #x66b2ff, font_size: 8.4 } }
                            lbl_cnc_c_deg := SLabelBold{ width: Fill, text: "C 轴 142.0°", draw_text +: { color: #xb488f5, font_size: 8.4 } }
                        }
                        lbl_cnc_tool := SWrapMuted{ text: "选择工艺后复测可达性" }
                    }

                    // Phase 4 CNC AFR & Real Multi-Op CAM G-Code Generator
                    SCard{
                        spacing: 5
                        draw_bg +: { color: #x1a2230, border_color: #x36649e }
                        SLabelBold{ text: "3D 特征识别 (AFR) 与 G-Code 刀路", draw_text +: { color: #x7bc2ff, font_size: 8.0 } }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_cnc_afr := SChipBtn{ width: Fill, text: "🔍 特征识别" }
                            btn_cnc_gcode := SChipBtn{ width: Fill, text: "⚙ 生成刀路/G-Code" }
                        }
                        lbl_cnc_cam_summary := SWrapMuted{
                            visible: false
                            text: ""
                            draw_text +: { color: #x9fcaf7, font_size: 7.3 }
                        }
                    }

                    cnc_local := SCard{
                        spacing: 5
                        visible: false
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 6, align: Align{y:0.5}
                            lbl_cnc_feature := SLabelBold{ text: "当前形状" }
                            View{ width: Fill, height: 1 }
                            btn_cnc_feature := SChipBtn{ width: 79, text: "定位特征" }
                        }
                        lbl_cnc_reach := SLabelDim{ text: "进退刀采样" }
                        lbl_cnc_coverage := SLabelMuted{ text: "夹具与余料待核" }
                    }

                    SCard{
                        spacing: 5
                        SLabelBold{ text: "机加工示意图层", draw_text +: { font_size: 8.0 } }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_clay_trunnion := SChipBtn{ width: Fill, text: "A/C 摇篮转台 ✓" }
                            btn_clay_billet := SChipBtn{ width: Fill, text: "6061 毛坯 ✓" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_clay_tp := SChipBtn{ width: Fill, text: "五轴刀路 ✓" }
                            btn_clay_coolant := SChipBtn{ width: Fill, text: "冷却切点 ✓" }
                            btn_clay_sharp := SChipBtn{ width: Fill, text: "尖角告警 ✓" }
                        }
                    }
                }

                // --- 3D. Optical Resin SLA Controls (Dual-Mode MSLA + Top-Down Laser SLA) ---
                adapt_sla := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 5
                    visible: false

                    SLabelBold{ text: "光固化工艺路线 (2 选 1)", draw_text +: { font_size: 8.1 } }
                    RoundedView{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{y: 0.5}
                        padding: Inset{left: 2, right: 2, top: 2, bottom: 2}
                        spacing: 2
                        draw_bg +: { color: #x191a1f, border_size: 1.0, border_color: #x343640, border_radius: 5.0 }
                        btn_sla_arch_msla := STabBtn{ width: Fill, text: "桌面倒挂 MSLA" }
                        btn_sla_arch_laser := STabBtn{ width: Fill, text: "工业激光 SLA" }
                    }

                    SLabelBold{ text: "倾角摆放与抽壳方案 (3 选 1)", draw_text +: { font_size: 8.1 } }
                    btn_sla_sa := SVariantBtn{ text: "S-A 35° 防翘曲 + 2 mm 抽壳 ★" }
                    btn_sla_sb := SVariantBtn{ text: "S-B 45° 倾斜" }
                    btn_sla_sc := SVariantBtn{ text: "S-C 0° 贴底实心 (高翘曲风险)" }

                    SCard{
                        spacing: 3
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            SLabelBold{ text: "SLA 切片与 DFM 审计", draw_text +: { font_size: 8.0 } }
                            View{ width: Fill, height: 1 }
                            lbl_sla_total_layers := SLabelMuted{ text: "0 层总高", draw_text +: { color: #xb488f5 } }
                        }
                        lbl_sla_spec1 := SLabelDim{ text: "层厚 0.05 mm · 2mm 外壳 + 六边形蜂窝格栅" }
                        lbl_sla_spec2 := SLabelDim{ text: "等待物理切片" }
                        lbl_sla_spec3 := SLabelMuted{ text: "当前层截面 0.0 cm² · 峰值 0.0 cm² · 剥离力 0.0 N", draw_text +: { color: #x7dd4ff } }
                        btn_sla_jump_peak := SChipBtn{
                            width: Fill
                            text: "跳至最大截面"
                            draw_bg +: { color: #x2c241c, color_hover: #x3c3024, border_color: #x8f6b2e }
                            draw_text +: { color: #xf4c96b }
                        }
                    }

                    SCard{
                        spacing: 5
                        sla_layer_heading := SLabelBold{ text: "3D 光固化仿真图层", draw_text +: { font_size: 8.0 } }
                        sla_machine_layers := View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_slay_plat := SChipBtn{ width: Fill, text: "倒挂铝平台 ✓" }
                            btn_slay_vat := SChipBtn{ width: Fill, text: "405nm 树脂槽 ✓" }
                            btn_slay_sup := SChipBtn{ width: Fill, text: "支撑接点 ✓" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_slay_drain := SChipBtn{ width: Fill, text: "排液孔 ✓" }
                            btn_slay_hollow := SChipBtn{ width: Fill, text: "抽壳内腔 ✓" }
                            btn_slay_honey := SChipBtn{ width: Fill, text: "蜂窝格栅 ✓" }
                        }
                    }
                }

                // --- 3E. 5th Process Stage: SLS/MJF Nylon Powder-Bed Sintering ---
                adapt_sls := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 6
                    visible: false

                    SCard{
                        spacing: 5
                        draw_bg +: { color: #x1b2629, border_color: #x2d7474 }
                        SLabelBold{ text: "SLS / MJF 尼龙烧结工艺参数", draw_text +: { color: #x62ecea, font_size: 8.2 } }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            btn_sls_mat_gf := SChipBtn{ width: Fill, text: "PA12-GF 玻纤" }
                            btn_sls_mat_pa12 := SChipBtn{ width: Fill, text: "PA12 通用尼龙" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            btn_sls_nest := SChipBtn{ width: Fill, text: "多件拼盘" }
                            btn_sls_laser := SChipBtn{ width: Fill, text: "截面指示" }
                        }
                        lbl_sls_spec := SWrapMuted{
                            text: "等待计算粉材、拼盘与抽粉检查"
                        }
                    }

                    btn_sls_commit := SEmeraldBtn{ width: Fill, text: "✓ 定型采用 SLS 尼龙烧结" }
                }

                // --- 3E-2. Phase 4 Sheet Metal (折弯 / K 因子展开 / PEM 压铆 / 激光 DXF) ---
                adapt_sheet_metal := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 6
                    visible: false

                    SCard{
                        spacing: 5
                        draw_bg +: { color: #x1a222c, border_color: #x3a6e98 }
                        SLabelBold{ text: "钣金材质与板厚（K 因子展开）", draw_text +: { color: #x88d4ff, font_size: 8.2 } }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 3
                            btn_sm_al5052 := SChipBtn{ width: Fill, text: "5052 铝" }
                            btn_sm_al6061 := SChipBtn{ width: Fill, text: "6061 铝" }
                            btn_sm_spcc := SChipBtn{ width: Fill, text: "SPCC 钢" }
                            btn_sm_sus304 := SChipBtn{ width: Fill, text: "304 钢" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 3
                            btn_sm_t10 := SChipBtn{ width: Fill, text: "1.0mm" }
                            btn_sm_t15 := SChipBtn{ width: Fill, text: "1.5mm" }
                            btn_sm_t20 := SChipBtn{ width: Fill, text: "2.0mm" }
                            btn_sm_t30 := SChipBtn{ width: Fill, text: "3.0mm" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_sm_unfold := SChipBtn{ width: Fill, text: "📐 折弯识别 & 展开" }
                            btn_sm_export_dxf := SChipBtn{ width: Fill, text: "⚡ 导出激光 DXF" }
                        }
                        btn_sm_make_bracket := SChipBtn{
                            width: Fill
                            text: "🔧 转为带 90° 折边与 PEM 孔钣金件"
                        }
                        lbl_sm_summary := SWrapMuted{
                            text: "点击「折弯识别 & 展开」自动识别板厚、折弯线、K 因子料片尺寸与 PEM 压铆螺母/螺柱。"
                            draw_text +: { color: #xb2d8f8, font_size: 7.4 }
                        }
                    }

                    btn_sm_assign := SEmeraldBtn{ width: Fill, text: "✓ 设为钣金折弯件并导出 DXF" }
                }

                // --- 3E-3. Phase 4 Vacuum Casting (硅胶复模 / 小批量 TCO 交叉) ---
                adapt_vacuum_cast := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 6
                    visible: false

                    SCard{
                        spacing: 5
                        draw_bg +: { color: #x27211a, border_color: #x946b32 }
                        SLabelBold{ text: "硅胶复模聚氨酯材料与模数评估", draw_text +: { color: #xf7c979, font_size: 8.2 } }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 3
                            btn_vc_abs := SChipBtn{ width: Fill, text: "仿ABS" }
                            btn_vc_pc := SChipBtn{ width: Fill, text: "透明PC" }
                            btn_vc_pa := SChipBtn{ width: Fill, text: "仿尼龙" }
                            btn_vc_60a := SChipBtn{ width: Fill, text: "60A软胶" }
                            btn_vc_v0 := SChipBtn{ width: Fill, text: "V0阻燃" }
                        }
                        btn_vc_analyze := SChipBtn{ width: Fill, text: "🧪 评估复模成本与批量交叉窗口" }
                        lbl_vc_summary := SWrapMuted{
                            text: "点击评估母模、硅胶块用量、单模寿命（16–24 模）以及与 3D 打印 / 铝模注塑的批量交叉点。"
                            draw_text +: { color: #xf2d6a4, font_size: 7.4 }
                        }
                    }

                    btn_vc_assign := SEmeraldBtn{ width: Fill, text: "✓ 定型采用硅胶复模" }
                }

                // --- 3F. LD-21 Anisotropic & Creep-Aware Reverse Wall Sizing Panel ---
                adapt_wall_sizing := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 5
                    visible: false

                    SCard{
                        spacing: 3
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        draw_bg +: { color: #x1c252b, border_color: #x356b84 }
                        lbl_wall_constraints := SLabelBold{
                            text: "逐件静载"
                            draw_text +: { color: #x8cc8ff, font_size: 7.9 }
                        }
                        View{
                            width: Fill height: Fit flow: Right spacing: 3
                            wall_kg := TextInputFlat{width: Fill height: 24 empty_text:"kg"}
                            wall_fos := TextInputFlat{width: Fill height: 24 empty_text:"安全 ×"}
                            wall_mm := TextInputFlat{width: Fill height: 24 empty_text:"限值 mm"}
                            btn_wall_solve := SChipBtn{text:"复算"}
                        }
                        View{
                            width: Fill height: Fit flow: Right spacing: 3
                            btn_wall_case := SChipBtn{width:Fill text:"悬臂"}
                            btn_wall_axis := SChipBtn{width:Fill text:"力 -Z"}
                            btn_wall_angle := SChipBtn{width:Fill text:"FDM 0°"}
                        }
                        View{
                            width: Fill height: Fit flow: Right spacing: 3
                            btn_wall_fixed := SChipBtn{width:Fill text:"固定面"}
                            btn_wall_loaded := SChipBtn{width:Fill text:"施力面"}
                            btn_wall_auto := SChipBtn{text:"自动"}
                        }
                        lbl_wall_orig_note := SWrapMuted{
                            text: "正在复算"
                            draw_text +: { color: #xb9c4d8, font_size: 7.3 }
                        }
                    }

                    SCard{
                        spacing: 3
                        padding: Inset{left: 7, right: 7, top: 5, bottom: 5}
                        btn_wall_opt_0 := SVariantBtn{ width: Fill, text: "SLS 尼龙 PA12-GF · 2.4 mm + 2×筋 ★" }
                        lbl_wall_opt_sub_0 := SLabelMuted{ text: "", draw_text +: { color: #x73e6e4, font_size: 7.3 } }
                        btn_wall_opt_1 := SVariantBtn{ width: Fill, text: "CNC 6061-T6 铝 · 1.4 mm ✓" }
                        lbl_wall_opt_sub_1 := SLabelMuted{ text: "", draw_text +: { color: #x8cc2ff, font_size: 7.3 } }
                        btn_wall_opt_2 := SVariantBtn{ width: Fill, text: "FDM 碳纤 PA12-CF · 3.2 mm (0° 卧放)" }
                        lbl_wall_opt_sub_2 := SLabelMuted{ text: "", draw_text +: { color: #xf4c47a, font_size: 7.3 } }
                        btn_wall_opt_3 := SVariantBtn{ width: Fill, text: "SLA 普通树脂 · × 蠕变淘汰" }
                        lbl_wall_opt_sub_3 := SLabelMuted{ text: "", draw_text +: { color: #xff9e96, font_size: 7.3 } }
                        btn_wall_opt_4 := SVariantBtn{ width: Fill text: "注塑" }
                        lbl_wall_opt_sub_4 := SLabelMuted{ text: "", draw_text +: {color: #x94e4ad font_size: 7.3} }
                    }

                    SCard{
                        spacing: 3
                        padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                        draw_bg +: { color: #x27221c, border_color: #x785b30 }
                        SLabelBold{ text: "FDM 静载 · 工艺方向折减", draw_text +: { color: #xf5c470, font_size: 7.8 } }
                        lbl_wall_aniso := SWrapMuted{
                            text: "等待方向对比"
                        }
                    }

                    btn_wall_apply := SEmeraldBtn{ width: Fill, text: "应用已复算的壁厚" }
                }

                // --- 3G. LD-22 Pure-Geometry Datum Lock + Bilateral Offset + 3D Comment Pins ---
                adapt_datum_lock := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 5
                    visible: false

                    SCard{
                        spacing: 3
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        draw_bg +: { color: #x27231a, border_color: #x8f722d }
                        SLabelBold{ text: "几何识别 · 候选基准", draw_text +: { color: #xf7d36c, font_size: 7.9 } }
                        lbl_datum_0 := SWrapMuted{ text: "", draw_text +: { color: #xebe2c5, font_size: 7.3 } }
                        lbl_datum_1 := SWrapMuted{ text: "", draw_text +: { color: #xebe2c5, font_size: 7.3 } }
                        lbl_datum_2 := SWrapMuted{ text: "", draw_text +: { color: #x9be8bf, font_size: 7.3 } }
                        lbl_snap_window := SWrapMuted{ visible: false, text: "", draw_text +: { color: #xffcd82, font_size: 7.4 } }
                    }

                    SCard{
                        spacing: 3
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        SLabelBold{ text: "工艺让位建议 · 待验证", draw_text +: { color: #x8cc2ff, font_size: 7.9 } }
                        $( $clearances := SWrapMuted{ text: "" } )+
                        allowance_text := SWrapMuted{ text: "", draw_text +: {color: #x8ae2c0, font_size:7.6} }
                        btn_allowance := SChipBtn{ width: Fill, text: "复测当前件" }
                    }

                    // 3D Click-to-Comment Spatial Pins Cockpit
                    SCard{
                        spacing: 5
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        draw_bg +: { color: #x1b2230, border_color: #x3c6da8 }
                        SLabelBold{ text: "📍 3D 模型表面直接落针批注", draw_text +: { color: #x8cc2ff, font_size: 7.9 } }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            btn_datum_pin_mode := SChipBtn{ width: Fill, text: "📍 开启 3D 批注模式" }
                            btn_datum_explode := SChipBtn{ width: Fill, text: "展开验间隙" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            datum_pin_input := TextInputFlat{
                                width: Fill
                                height: 26
                                empty_text: "输入批注内容，点模型落针..."
                            }
                            btn_datum_drop_pin := SChipBtn{ text: "标最大面" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 3
                            pin_note := SChipBtn{ width: Fill, text: "批注" }
                            pin_keep := SChipBtn{ width: Fill, text: "保持" }
                            pin_avoid := SChipBtn{ width: Fill, text: "避让" }
                            pin_grow := SChipBtn{ width: Fill, text: "加材" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 3
                            pin_freeze := SChipBtn{ width: Fill, text: "冻结接口" }
                            pin_radius := TextInputFlat{width: Fill, height: 24, empty_text: "半径 2 mm"}
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 3
                            pin_delta := TextInputFlat{width: Fill, height: 24, empty_text: "偏移 ±mm"}
                            pin_apply := SChipBtn{width: Fill, text: "应用端面偏移"}
                        }
                        lbl_datum_pins_list := SWrapMuted{
                            text: "开启批注模式后单击 3D 零件任意位置即可挂编号针 #1 并联动右侧 Octos。"
                            draw_text +: { color: #xbcd4f5, font_size: 7.3 }
                        }
                    }
                }

                // --- 3H. LD-23 As-Manufactured Physical Fit + Native 1,000-Run Monte Carlo Chart ---
                adapt_physical_fit := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 5
                    visible: false

                    // Layer 1: Static Deformed Interference Audit
                    SCard{
                        spacing: 4
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        draw_bg +: { color: #x291c1e, border_color: #x8c4448 }
                        View{
                            width: Fill, height: Fit, flow: Right, spacing: 4
                            btn_fit_nominal := SChipBtn{ width: Fill, text: "名义" }
                            btn_fit_predicted := SChipBtn{ width: Fill, text: "预计成品" }
                            btn_fit_5x := SChipBtn{ width: Fill, text: "形变 ×5" }
                        }
                        lbl_fit_clash_hdr := SLabelBold{ text: "1 · 变形后静态试装体检", draw_text +: { color: #xff9e96, font_size: 8.0 } }
                        lbl_fit_clash_detail := SWrapMuted{ text: "载入变形翘曲后的真实零件执行过盈检测…", draw_text +: { color: #xf0c4c0, font_size: 7.4 } }
                        lbl_fit_proposal := SWrapMuted{
                            text: ""
                            draw_text +: { color: #x9fe2c7, font_size: 7.6 }
                        }
                        btn_fit_apply := SEmeraldBtn{
                            width: Fill
                            text: "应用试算补偿并复测 · 可撤销"
                            padding: Inset{left: 8, right: 8, top: 4, bottom: 4}
                            draw_text +: { font_size: 7.9 }
                        }
                        btn_fit_fix := SChipBtn{
                            width: Fill
                            text: "重新核对当前几何与公差"
                            padding: Inset{left: 8, right: 8, top: 4, bottom: 4}
                            draw_text +: { font_size: 7.9 }
                        }
                    }

                    // Layer 2: Native Makepad 1,000-Run Monte Carlo Yield Distribution Chart!
                    SLabelBold{ text: "2 · 装配公差分布（模型估算）", draw_text +: { font_size: 7.9 } }
                    mc_chart := MonteCarloChart{
                        width: Fill
                        height: 148
                    }

                    // Layer 3: Real Contact & Full-Path Sweep + Interactive `试一试` Buttons
                    SCard{
                        spacing: 4
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        SLabelBold{ text: "3 · 运动路径与装配接触", draw_text +: { color: #x73e3a4, font_size: 7.9 } }
                        fit_joint_selector := View{
                            width: Fill, height: Fit, flow: Down, spacing: 4
                            lbl_fit_joint := SWrapMuted{ text: "关节范围", draw_text +: { font_size: 7.6 } }
                            View{
                                width: Fill, height: Fit, flow: Right, spacing: 4
                                btn_fit_previous := SChipBtn{ width: Fill, text: "‹ 上一路径" }
                                btn_fit_next := SChipBtn{ width: Fill, text: "下一路径 ›" }
                            }
                        }
                        lbl_fit_contact_detail := SWrapMuted{
                            text: "运动检查 —"
                            draw_text +: { font_size: 7.4 }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            btn_fit_try_snap := SChipBtn{ width: Fill, text: "检查卡扣参数" }
                            btn_fit_try_sweep := SChipBtn{ width: Fill, text: "▶ 回放拆装路径" }
                        }
                    }
                }
            }
        }
    };
}

studio_adapt_panel! {
    clearances: [lbl_clear_0, lbl_clear_1, lbl_clear_2, lbl_clear_3]
}
