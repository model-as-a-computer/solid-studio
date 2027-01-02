use makepad_widgets::*;
pub(crate) const TREE:&[&[LiveId]]=&[ids!(sub_t0),ids!(sub_t1),ids!(sub_t2),ids!(sub_t3),ids!(sub_t4)];
pub(crate) const ROUTE_BUTTONS: [&[LiveId]; 5] = [
    ids!(sub_fdm), ids!(sub_sls), ids!(sub_sla), ids!(sub_cnc), ids!(sub_mold),
];

macro_rules! studio_intake_panel {
    (
        parts: [$($parts:ident),+]
        units: [$($units:ident),+]
    ) => {
        pub(crate) const PARTS: &[&[LiveId]] = &[$(ids!($parts)),+];
        pub(crate) const UNITS: &[&[LiveId]] = &[$(ids!($units)),+];

        script_mod! {
            use mod.prelude.fab.*
            use mod.widgets.*

            mod.widgets.SolidIntakeTabs = View{
                width:Fill height:Fit flow:Right spacing:4
                imp_goals := SChipBtn{width:Fill text:"目标"}
                imp_assets := SChipBtn{width:Fill text:"装配树"}
                imp_zones := SChipBtn{width:Fill text:"区域"}
                imp_force := SChipBtn{width:Fill text:"受力"}
                imp_dfm := SChipBtn{width:Fill text:"DFM"}
            }

            mod.widgets.SolidGoals = ScrollYView{
                width:Fill height:Fill flow:Down spacing:9
                SCard{
                    spacing:6
                    View{
                        width:Fill height:Fit flow:Right align:Align{y:0.5} spacing:5
                        SLabelBold{width:Fill text:"01    核心目标"}
                        imp_parse := SChipBtn{width:72 text:"提取参数"}
                        imp_reset := SChipBtn{width:48 text:"重置"}
                    }
                    imp_purpose := TextInputFlat{width:Fill height:28 empty_text:"目标说明，如减重或保留安装孔"}
                    View{
                        width:Fill height:Fit flow:Right align:Align{y:0.5} spacing:6
                        SLabelDim{text:"负载 kg"}
                        imp_kg := TextInputFlat{width:Fill height:27 empty_text:"kg"}
                        SLabelDim{text:"安全系数"}
                        imp_fos := TextInputFlat{width:Fill height:27 empty_text:"×"}
                    }
                    imp_hint := SWrapMuted{text:""}
                }
                SCard{
                    spacing:6
                    SLabelBold{text:"02    不可改变的条件"}
                    imp_selection := SWrapMuted{text:""}
                    imp_sourcing := View{
                        width:Fill height:Fit flow:Down spacing:4 visible:false
                        imp_sourcing_hint := SWrapMuted{text:""}
                        imp_sku := TextInputFlat{width:Fill height:27 empty_text:"采购料号或标准、尺寸、材质"}
                        View{
                            width:Fill height:Fit flow:Right spacing:5
                            imp_make := SChipBtn{width:Fill text:"改为自制"}
                            imp_buy := SChipBtn{width:Fill text:"确认采购规格"}
                        }
                    }
                    View{
                        width:Fill height:Fit flow:Right spacing:5
                        imp_form := SChipBtn{width:Fill text:"锁定外形"}
                        imp_lock := SChipBtn{width:Fill text:"锁定工艺"}
                        imp_region := SChipBtn{width:Fill text:"画区域"}
                    }
                    imp_pins := SWrapMuted{text:""}
                    imp_criteria := SBtn{width:Fill text:"整机验收要求"}
                }
                SCard{
                    spacing:6
                    SLabelBold{text:"03    产量与求解工艺池"}
                    View{
                        width:Fill height:Fit flow:Right align:Align{y:0.5} spacing:6
                        SLabelDim{text:"首批"}
                        imp_batch := TextInputFlat{width:Fill height:27 empty_text:"台"}
                        SLabelDim{text:"放量"}
                        imp_scale := TextInputFlat{width:Fill height:27 empty_text:"台"}
                    }
                    View{
                        width:Fill height:Fit flow:Right align:Align{y:0.5} spacing:6
                        SLabelDim{text:"单台预算 ¥"}
                        imp_price := TextInputFlat{width:Fill height:27 empty_text:"不限制"}
                    }
                    View{
                        width:Fill height:Fit flow:Right spacing:3
                        pool_fdm := SChipBtn{width:Fill text:"FDM"}
                        pool_sls := SChipBtn{width:Fill text:"SLS"}
                        pool_sla := SChipBtn{width:Fill text:"SLA"}
                        pool_cnc := SChipBtn{width:Fill text:"CNC"}
                        pool_mold := SChipBtn{width:Fill text:"注塑"}
                    }
                    SWrapMuted{text:"确认后，工艺池同时约束手动分配与自动推荐。"}
                }
                imp_warning := SWrapMuted{text:"" draw_text +: {color:#xffb47b}}
                btn_goals_repair_solids := SChipBtn{
                    visible: false
                    width: Fill
                    text: "🔧 精密修复非水密实体"
                    padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                    draw_bg +: {
                        color: #x2b2214
                        color_hover: #x3b2f1b
                        border_color: #x9c7233
                    }
                    draw_text +: { color: #xffd488, font_size: 8.1 }
                }
                goals_repair_note := SWrapMuted{ visible:false text:"" draw_text +:{color:#xffd488} }
                imp_solve := SEmeraldBtn{width:Fill text:"确认目标并生成多工艺方案"}
                imp_keep := SBtn{width:Fill text:"仅确认目标"}
                imp_references := SBtn{width:Fill text:"比对旧版装配与 BOM"}
            }

            mod.widgets.SolidZones = ScrollYView{
                width:Fill height:Fill flow:Down spacing:8 visible:false
                SLabelBold{text:"选择区域，然后点选模型表面"}
                View{
                    width:Fill height:Fit flow:Right spacing:5
                    zone_keep := SChipBtn{width:Fill text:"保持" draw_text +:{color:#x6ce8a5}}
                    zone_avoid := SChipBtn{width:Fill text:"避让" draw_text +:{color:#xff8877}}
                    zone_grow := SChipBtn{width:Fill text:"加材" draw_text +:{color:#x75bcff}}
                }
                View{
                    width:Fill height:Fit flow:Right align:Align{y:0.5} spacing:6
                    SLabelDim{text:"半径 mm"}
                    zone_radius := TextInputFlat{width:Fill height:26 empty_text:"2"}
                    zone_freeze := SChipBtn{text:"冻结接口"}
                }
                zone_note := TextInputFlat{width:Fill height:28 empty_text:"可选备注"}
                View{
                    width:Fill height:Fit flow:Right spacing:6
                    zone_mark := SChipBtn{width:Fill text:"端面落针"}
                    zone_stop := SChipBtn{width:Fill text:"停止标注"}
                }
                zone_last := SWrapMuted{text:""}
                View{
                    width:Fill height:Fit flow:Right align:Align{y:0.5} spacing:6
                    zone_delta := TextInputFlat{width:Fill height:27 empty_text:"偏移 ±mm"}
                    zone_apply := SBtn{text:"试改端面"}
                }
                zone_result := SWrapMuted{text:"" draw_text +:{color:#xffc988}}
                View{
                    width:Fill height:Fit flow:Right spacing:6
                    zone_undo := SChipBtn{width:Fill text:"撤销"}
                    zone_redo := SChipBtn{width:Fill text:"重做"}
                    zone_datum := SChipBtn{width:Fill text:"基准检查"}
                }
                SWrapMuted{text:"保持禁止改动，避让禁止侵入，加材禁止削减。冻结接口保护整个配合面。端面偏移仅支持闭合直挤出体。"}
            }

            mod.widgets.SolidParts = ScrollYView{
                width: Fill
                height: Fill
                flow: Down
                spacing: 5

                View{
                    width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                    selection_title := SLabelBold{ width: Fill, text: "零件与制造组" }
                    sub_toggle := SChipBtn{text:"3D 多选与编组"}
                }
                urdf_recovery := SCard{
                    visible: false
                    spacing: 5
                    padding: Inset{left: 9, right: 9, top: 6, bottom: 6}
                    View{
                        width: Fill height: Fit flow: Right spacing: 4 align: Align{y:0.5}
                        SLabelBold{width: Fill text:"URDF 零件与装配"}
                        recovery_start := SChipBtn{text:"拆分整机"}
                        recovery_drawer_toggle := SChipBtn{visible: false text:"审计类别 ▸"}
                        recovery_copy := SChipBtn{visible: false text:"复制路径"}
                    }
                    recovery_info := SWrapMuted{width: Fill text:"按源文件生成独立副本，保留当前工程。"}
                    recovery_result := View{
                        visible:false width: Fill height: Fit flow: Right spacing: 4
                        recovery_open := SChipBtn{width: Fill text:"打开复核副本"}
                        recovery_cat_cycle := SChipBtn{visible: false width: Fill text:"大件候选 ▸"}
                        recovery_prev := SChipBtn{visible: false text:"‹"}
                        recovery_next := SChipBtn{visible: false text:"›"}
                        recovery_peer := SChipBtn{visible: false text:"另一侧"}
                        recovery_clear := SChipBtn{visible: false text:"退出"}
                    }
                    recovery_drawer := View{
                        visible: false width: Fill height: Fit flow: Down spacing: 4
                        View{ width: Fill, height: 1, show_bg: true, draw_bg +: { color: #x2a3542 } }
                        recovery_structure_bar := View{
                            visible:false width: Fill height: Fit flow: Down spacing: 3
                            SLabelDim{text:"结构与修复"}
                            View{
                                width: Fill height: Fit flow: Right spacing: 3
                                recovery_structure := SChipBtn{width: Fill text:"大件候选"}
                                recovery_pattern := SChipBtn{width: Fill text:"孔圈台阶"}
                                recovery_blocked := SChipBtn{width: Fill text:"大件待查"}
                            }
                            View{
                                width: Fill height: Fit flow: Right spacing: 3
                                recovery_unclosed := SChipBtn{width: Fill text:"待查分区"}
                                recovery_patch := SChipBtn{width: Fill text:"修复提案"}
                            }
                        }
                        recovery_browse := View{
                            visible:false width: Fill height: Fit flow: Down spacing: 3
                            SLabelDim{text:"配合与标准件"}
                            View{
                                width: Fill height: Fit flow: Right spacing: 3
                                recovery_hw := SChipBtn{width: Fill text:"标准件"}
                                recovery_axis := SChipBtn{width: Fill text:"轴孔"}
                                recovery_seat := SChipBtn{width: Fill text:"贴合"}
                                recovery_warn := SChipBtn{width: Fill text:"疑点"}
                            }
                        }
                        recovery_inference := View{
                            visible:false width: Fill height: Fit flow: Down spacing: 3
                            SLabelDim{text:"补面与重构"}
                            recovery_retile := View{
                                visible:false width: Fill height: Fit flow: Right spacing: 3
                                recovery_limit := SChipBtn{width: Fill text:"原面限内"}
                                recovery_interface := SChipBtn{width: Fill text:"邻面假设"}
                            }
                            View{
                                width: Fill height: Fit flow: Right spacing: 3
                                recovery_caps := SChipBtn{width: Fill text:"重建假设"}
                                recovery_decisions := SChipBtn{width: Fill text:"多解复核"}
                                recovery_repeats := SChipBtn{width: Fill text:"重复组"}
                                recovery_rejected := SChipBtn{width: Fill text:"未通过"}
                            }
                        }
                    }
                }
                assembly_summary := SCard{
                    spacing: 3
                    padding: Inset{left: 9, right: 9, top: 6, bottom: 6}
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                        SLabelDim{ text: "整机定型进展汇总" }
                        View{ width: Fill, height: 1 }
                        lbl_imp_prog := SLabelBold{ text: "0/0 (0%)", draw_text +: { color: #x6ce4a0 } }
                    }
                    lbl_imp_meta := SLabelMuted{ text: "0 组制造单元 · 0 组不可分" }
                    repair_kernel_row := View{
                        visible: false width: Fill height: Fit flow: Right spacing: 5 align: Align{y:0.5}
                        lbl_repair_kernel := SWrapMuted{width: Fill text:"修复前自动检查更新"}
                        btn_check_repair_kernel := SChipBtn{text:"检查修复内核"}
                    }
                    btn_repair_solids := SChipBtn{
                        visible: false
                        width: Fill
                        text: "🔧 精密修复非水密实体"
                        padding: Inset{left: 7, right: 7, top: 4, bottom: 4}
                        draw_bg +: {
                            color: #x2b2214
                            color_hover: #x3b2f1b
                            border_color: #x9c7233
                        }
                        draw_text +: { color: #xffd488, font_size: 7.9 }
                    }
                    repair_part_note := SWrapMuted{visible:false text:"" draw_text +:{color:#xffd488}}
                    btn_repair_current := SChipBtn{visible:false width:Fill text:"按工艺修复选中件"}
                    repair_diagnostics := View{
                        visible:false width:Fill height:Fit flow:Down spacing:4
                        View{
                            width:Fill height:Fit flow:Right spacing:4
                            btn_repair_list := SChipBtn{width:Fill text:"失败清单"}
                            btn_repair_marks := SChipBtn{width:Fill text:"标记原网格异常边"}
                        }
                        repair_list_scroll := ScrollYView{
                            visible:false width:Fill height:132 flow:Down
                            repair_list_text := SWrapMuted{width:Fill text:""}
                        }
                    }
                    sheet_repair_options := View{
                        visible:false width:Fill height:Fit flow:Down spacing:4
                        SWrapMuted{text:"薄片重建会改变体积，可能形成独立壳体。请确认所选曲面是薄片，且厚度有设计依据。"}
                        View{
                            width:Fill height:Fit flow:Right spacing:5 align:Align{y:0.5}
                            sheet_repair_mm := SDarkInput{
                                height: 24
                                empty_text: "厚度 mm"
                            }
                            btn_rebuild_selected := SChipBtn{text:"重建选中件"}
                            btn_rebuild_sheets := SChipBtn{text:"重建剩余件"}
                        }
                    }
                }

                sub_editor := SCard{
                    visible: false width: Fill height: Fit flow: Down spacing: 6
                    padding: Inset{left: 9, right: 9, top: 9, bottom: 9}
                    draw_bg +: {color: #x192329, border_color: #x31575b}
                    View{
                        width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                        sub_status := SLabelBold{width: Fill text:"" draw_text +:{color:#x8de5cc}}
                        sub_clear := SChipBtn{text:"清空"}
                    }
                    sub_cost := SWrapMuted{width: Fill text:"" draw_text +:{color:#xd1dce9}}
                    sub_hint := SWrapMuted{width: Fill text:""}
                    sub_whole := SChipBtn{width: Fill text:"选中所属制造组"}
                    sub_job := View{
                        width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 4
                        sub_progress := SWrapMuted{width: Fill text:"" draw_text +:{color:#xffce88}}
                        sub_stop := SChipBtn{text:"停止"}
                    }
                    sub_repairs := View{
                        width: Fill height: Fit flow: Right spacing: 5
                        sub_failures := SChipBtn{width: Fill text:"查看原因"}
                        sub_repair := SChipBtn{width: Fill text:"修复选区" draw_text +:{color:#xffd488}}
                    }
                    sub_errors := ScrollYView{
                        visible:false width:Fill height:120 flow:Down
                        sub_error_text := SWrapMuted{width:Fill text:"" draw_text +:{color:#xffd488}}
                    }
                    sub_group := SEmeraldBtn{width: Fill text:"创建制造组"}
                    sub_routes := View{
                        width: Fill height: Fit flow: Right spacing: 3 align: Align{y: 0.5}
                        SLabelMuted{text:"改用"}
                        sub_fdm := SChipBtn{width:Fill text:"FDM"}
                        sub_sls := SChipBtn{width:Fill text:"SLS"}
                        sub_sla := SChipBtn{width:Fill text:"SLA"}
                        sub_cnc := SChipBtn{width:Fill text:"CNC"}
                        sub_mold := SChipBtn{width:Fill text:"注塑"}
                    }
                    sub_assign := SEmeraldBtn{width: Fill text:"试选工艺"}
                    sub_tabs := View{
                        width: Fill height: Fit flow: Right spacing: 4
                        sub_tab_members := SChipBtn{width: Fill text:"子系统"}
                        sub_tab_analyze := SChipBtn{width: Fill text:"成本与交付"}
                        sub_tab_versions := SChipBtn{width: Fill text:"方案管理"}
                    }
                    sub_pane_members := View{
                        visible: false width: Fill height: Fit flow: Down spacing: 4
                        sub_path := SDarkInput{empty_text: "输入名称以新建或移入，如 右臂/腕部"}
                        View{
                            width: Fill height: Fit flow: Right spacing: 3
                            sub_move := SChipBtn{width: Fill text:"新建或移入"}
                            sub_release := SChipBtn{text:"移出"}
                            sub_suggest := SChipBtn{text:"前缀建议"}
                        }
                    }
                    sub_pane_versions := View{
                        visible: false width: Fill height: Fit flow: Down spacing: 4
                        sub_plan := SWrapMuted{width:Fill text:""}
                        sub_name := SDarkInput{empty_text:"划分版本名或整机工艺方案名"}
                        View{
                            width: Fill height: Fit flow: Right spacing: 3
                            sub_save := SChipBtn{width: Fill text:"保存划分"}
                            sub_new := SChipBtn{text:"空白划分"}
                            sub_route_save := SChipBtn{width: Fill text:"存整机工艺"}
                        }
                        sub_version_row := View{
                            width: Fill height: Fit flow: Right spacing: 3 align: Align{y: 0.5}
                            sub_vprev := SChipBtn{text:"◀"}
                            sub_version := SWrapMuted{width: Fill text:""}
                            sub_vnext := SChipBtn{text:"▶"}
                            sub_compare := SChipBtn{text:"差异"}
                            sub_switch := SChipBtn{text:"切换"}
                        }
                        sub_route_row := View{
                            width: Fill height: Fit flow: Right spacing: 3 align: Align{y: 0.5}
                            sub_route := SWrapMuted{width: Fill text:""}
                            sub_route_next := SChipBtn{text:"下一版"}
                            sub_diff := SChipBtn{text:"差异"}
                            sub_apply := SChipBtn{text:"整机切换"}
                        }
                    }
                    sub_pane_analyze := View{
                        visible: false width: Fill height: Fit flow: Down spacing: 4
                        sub_cost_detail := SWrapMuted{width: Fill text:"" draw_text +:{color:#x9be8be}}
                        View{
                            width: Fill height: Fit flow: Right spacing: 3
                            sub_study := SChipBtn{width: Fill text:"静载与比价"}
                            sub_export := SChipBtn{width: Fill text:"评审包"}
                            sub_factory := SChipBtn{width: Fill text:"制造交付"}
                        }
                    }
                    sub_accept := SChipBtn{width: Fill text:"采纳选区"}
                    sub_feedback := SWrapMuted{visible:false width:Fill text:"" draw_text +:{color:#xffd488}}
                }

                sub_tree := View{
                    visible:false width:Fill height:Fit flow:Down spacing:3
                    View{
                        width: Fill height: Fit flow: Right align: Align{y:0.5} spacing:4
                        SLabelBold{width:Fill text:"子系统 · 点击选中全部下级"}
                        sub_fold := SChipBtn{text:"折叠"}
                        sub_page := SChipBtn{text:"1/1"}
                    }
                    sub_t0 := SRowBtn{width: Fill text:""}
                    sub_t1 := SRowBtn{width: Fill text:""}
                    sub_t2 := SRowBtn{width: Fill text:""}
                    sub_t3 := SRowBtn{width: Fill text:""}
                    sub_t4 := SRowBtn{width: Fill text:""}
                }
                View{
                    width: Fill height: Fit flow: Right align: Align{y: 0.5} spacing: 3
                    SLabelBold{text:"制造组"}
                    unit_hint := SLabelMuted{width:Fill text:"点击查看组内零件"}
                    unit_pages := View{
                        width:Fit height:Fit flow:Right spacing:3 align:Align{y:0.5} visible:false
                        unit_prev := SChipBtn{text:"◀"}
                        unit_number := SLabelMuted{text:"1 / 2"}
                        unit_next := SChipBtn{text:"▶"}
                    }
                }
                $( $units := SRowBtn{ text: "" } )+
                sub_browse := SChipBtn{visible:false width:Fill text:"查找零件 ▸"}
                sub_filter := SChipBtn{visible:false width:Fill text:"全选筛选结果"}
                // Filterable + Paginated 8-Row Part Browser (handles 28-part to 131+-part assemblies cleanly!)
                part_filters := View{
                    width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                    part_filter_input := SDarkInput{
                        empty_text: "过滤部件名…"
                    }
                    btn_parts_scope := SChipBtn{ text: "全部", padding: Inset{left: 5, right: 5, top: 2.5, bottom: 2.5} }
                    btn_parts_prev := SChipBtn{ text: "◀", padding: Inset{left: 5, right: 5, top: 2.5, bottom: 2.5} }
                    lbl_parts_page := SLabelMuted{ text: "1-8/8", draw_text +: { font_size: 7.4 } }
                    btn_parts_next := SChipBtn{ text: "▶", padding: Inset{left: 5, right: 5, top: 2.5, bottom: 2.5} }
                }
                $( $parts := SRowBtn{ text: "", padding: Inset{left: 7, right: 7, top: 2.5, bottom: 2.5} } )+

                sel_unit_card := SCard{
                    spacing: 3
                    padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                    draw_bg +: { color: #x1d2b23, border_color: #x3a7654 }
                    lbl_sel_unit_title := SLabelBold{ text: "已选中制造单元", draw_text +: { color: #x73e3a4, font_size: 8.2 } }
                    lbl_sel_unit_desc := SWrapMuted{ text: "", draw_text +: { color: #xbce4cc } }
                }

                // v2.3 Structural Load FEA Strengthening Card (swaps in cleanly when `受力热图` active!)
                fea_card := SCard{
                    visible: false
                    spacing: 4
                    padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                    draw_bg +: { color: #x2b1d1e, border_color: #x8f3a3e }
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                        lbl_fea_title := SLabelBold{ width: Fill, text: "负载受力体检 · 断裂风险", draw_text +: { color: #xf87874, font_size: 8.1 } }
                        lbl_fea_fos := SLabelBold{ text: "安全 0.0×", draw_text +: { color: #xf87874, font_size: 8.2 } }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 3
                        SLabelMuted{ text: "逐件载荷" }
                        btn_fea_05 := SChipBtn{ width: Fill, text: "0.5 kg", padding: Inset{left: 4, right: 4, top: 2, bottom: 2} }
                        btn_fea_10 := SChipBtn{ width: Fill, text: "1.0 kg", padding: Inset{left: 4, right: 4, top: 2, bottom: 2} }
                        btn_fea_20 := SChipBtn{ width: Fill, text: "2.0 kg", padding: Inset{left: 4, right: 4, top: 2, bottom: 2} }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 3
                        btn_fea_sc_cantilever := SChipBtn{ width: Fill, text: "悬臂", padding: Inset{left: 3, right: 3, top: 2, bottom: 2} }
                        btn_fea_sc_torque := SChipBtn{ width: Fill, text: "扭矩", padding: Inset{left: 3, right: 3, top: 2, bottom: 2} }
                        btn_fea_sc_clamp := SChipBtn{ width: Fill, text: "压紧", padding: Inset{left: 3, right: 3, top: 2, bottom: 2} }
                        btn_fea_sc_drop := SChipBtn{ width: Fill, text: "跌落", padding: Inset{left: 3, right: 3, top: 2, bottom: 2} }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 3
                        btn_fea_fixed_cycle := SChipBtn{ width: Fill, text: "固定: 自动", padding: Inset{left: 4, right: 4, top: 2, bottom: 2} }
                        btn_fea_axis_cycle := SChipBtn{ width: Fit, text: "方向: -Z", padding: Inset{left: 6, right: 6, top: 2, bottom: 2} }
                    }
                    lbl_fea_weakest := SLabelDim{ text: "最薄弱部件 · 峰值 0 MPa", draw_text +: { font_size: 7.6 } }
                    lbl_fea_breakdown := SWrap{
                        visible: false
                        text: ""
                        draw_text +: { color: #xcbd3e3, font_size: 7.3 }
                    }
                    btn_fea_upgrade_cnc := SChipBtn{
                        width: Fill
                        text: "⚡ 一键 CNC 金属强化高危件"
                        padding: Inset{left: 6, right: 6, top: 3.5, bottom: 3.5}
                        draw_bg +: { color: #x1d314a, color_hover: #x264264, border_color: #x4b8ef0 }
                        draw_text +: { color: #x8ec2ff }
                    }
                }

                direct_cad_card := SCard{
                    spacing: 4
                    padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                    draw_bg +: { color: #x1a1e26, border_color: #x343f52 }
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                        lbl_dcad_hdr := SLabelBold{ width: Fill, text: "直接建模与 3D 测量", draw_text +: { color: #x9cc6ff, font_size: 8.0 } }
                        btn_dcad_cancel := SChipBtn{ visible: false, text: "■ 停止", padding: Inset{left: 4, right: 4, top: 2, bottom: 2} }
                        btn_dcad_brep_step := SChipBtn{ text: "💎 B-Rep", padding: Inset{left: 4, right: 4, top: 2, bottom: 2} }
                        btn_dcad_undo := SChipBtn{ text: "↩ 撤销", padding: Inset{left: 4, right: 4, top: 2, bottom: 2} }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 3
                        btn_dcad_measure_part := SChipBtn{ width: Fill, text: "📏 测尺寸", padding: Inset{left: 3, right: 3, top: 3, bottom: 3} }
                        btn_dcad_ruler := SChipBtn{ width: Fill, text: "📐 3D标尺", padding: Inset{left: 3, right: 3, top: 3, bottom: 3} }
                        btn_dcad_interference := SChipBtn{ width: Fill, text: "💥 碰撞", padding: Inset{left: 3, right: 3, top: 3, bottom: 3} }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 3
                        btn_dcad_add_plate := SChipBtn{ width: Fill, text: "➕ 顶+2mm", padding: Inset{left: 3, right: 3, top: 2.5, bottom: 2.5} }
                        btn_dcad_drill_hole := SChipBtn{ width: Fill, text: "🕳 Ø3.2孔", padding: Inset{left: 3, right: 3, top: 2.5, bottom: 2.5} }
                        btn_dcad_hollow := SChipBtn{ width: Fill, text: "🫧 抽壳", padding: Inset{left: 3, right: 3, top: 2.5, bottom: 2.5} }
                        btn_dcad_split := SChipBtn{ width: Fill, text: "✂ 拆分", padding: Inset{left: 3, right: 3, top: 2.5, bottom: 2.5} }
                    }
                    feat_tree_box := View{
                        visible: false
                        width: Fill
                        height: Fit
                        flow: Down
                        spacing: 3
                        padding: Inset{top: 3}
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 3
                            SLabelDim{ width: Fill, text: "参数化特征树", draw_text +: { color: #x7ec5ff, font_size: 7.4 } }
                            btn_feat_toggle := SChipBtn{ text: "👁 抑制", padding: Inset{left: 4, right: 4, top: 1.5, bottom: 1.5} }
                            btn_feat_minus := SChipBtn{ text: "-1mm", padding: Inset{left: 4, right: 4, top: 1.5, bottom: 1.5} }
                            btn_feat_plus := SChipBtn{ text: "+1mm", padding: Inset{left: 4, right: 4, top: 1.5, bottom: 1.5} }
                            btn_feat_delete := SChipBtn{ text: "🗑", padding: Inset{left: 4, right: 4, top: 1.5, bottom: 1.5} }
                        }
                        btn_feat_0 := SRowBtn{ visible: false, text: "", padding: Inset{left: 6, right: 6, top: 2, bottom: 2} }
                        btn_feat_1 := SRowBtn{ visible: false, text: "", padding: Inset{left: 6, right: 6, top: 2, bottom: 2} }
                        btn_feat_2 := SRowBtn{ visible: false, text: "", padding: Inset{left: 6, right: 6, top: 2, bottom: 2} }
                        btn_feat_3 := SRowBtn{ visible: false, text: "", padding: Inset{left: 6, right: 6, top: 2, bottom: 2} }
                    }
                    lbl_dcad_summary := SWrapMuted{ text: "选中部件后可一键测量、3D 标尺测距、检测碰撞或纯 Rust 直接建模。", draw_text +: { color: #xb8c7df, font_size: 7.3 } }
                }

                kinematics_card := SCard{
                    visible: false
                    spacing: 4
                    padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                    draw_bg +: { color: #x162126, border_color: #x2d6d7a }
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                        SLabelBold{ width: Fill, text: "URDF 运动学与动态碰撞", draw_text +: { color: #x5ce8ec, font_size: 8.0 } }
                        btn_kin_reset := SChipBtn{ text: "↺ 归零", padding: Inset{left: 5, right: 5, top: 2, bottom: 2} }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                        btn_kin_prev := SChipBtn{ text: "◀", padding: Inset{left: 5, right: 5, top: 2, bottom: 2} }
                        lbl_kin_joint := SLabelBold{ width: Fill, text: "未检测到关节", draw_text +: { color: #xd8f4f6, font_size: 7.5 } }
                        btn_kin_next := SChipBtn{ text: "▶", padding: Inset{left: 5, right: 5, top: 2, bottom: 2} }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 3
                        btn_kin_m100 := SChipBtn{ width: Fill, text: "-100%", padding: Inset{left: 2, right: 2, top: 2, bottom: 2} }
                        btn_kin_m50 := SChipBtn{ width: Fill, text: "-50%", padding: Inset{left: 2, right: 2, top: 2, bottom: 2} }
                        btn_kin_0 := SChipBtn{ width: Fill, text: "0°", padding: Inset{left: 2, right: 2, top: 2, bottom: 2} }
                        btn_kin_p50 := SChipBtn{ width: Fill, text: "+50%", padding: Inset{left: 2, right: 2, top: 2, bottom: 2} }
                        btn_kin_p100 := SChipBtn{ width: Fill, text: "+100%", padding: Inset{left: 2, right: 2, top: 2, bottom: 2} }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 3
                        btn_kin_sweep := SChipBtn{ width: Fill, text: "🤖 碰撞扫描", padding: Inset{left: 3, right: 3, top: 3, bottom: 3} }
                        btn_kin_fea := SChipBtn{ width: Fill, text: "⚡ 姿态受力", padding: Inset{left: 3, right: 3, top: 3, bottom: 3} }
                        btn_kin_worst := SChipBtn{ visible: false, text: "🎯 碰撞姿态", padding: Inset{left: 4, right: 4, top: 3, bottom: 3} }
                        btn_kin_cancel := SChipBtn{ visible: false, text: "■ 停止", padding: Inset{left: 4, right: 4, top: 3, bottom: 3} }
                    }
                    lbl_kin_summary := SWrapMuted{ text: "支持多关节实时 3D 联动与全行程自碰撞扫描（后台异步执行）。", draw_text +: { color: #xaad8de, font_size: 7.3 } }
                }

                btn_jump_tiny := SChipBtn{
                    width: Fill
                    text: "🔍 直达最小标准件 / 垫片"
                    padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                    draw_bg +: { color: #x1d2b24, color_hover: #x263a30, border_color: #x3c7656 }
                    draw_text +: { color: #x73e3a4 }
                }
            }
        }
    };
}

studio_intake_panel! {
    parts: [part_btn_0, part_btn_1, part_btn_2, part_btn_3, part_btn_4, part_btn_5, part_btn_6, part_btn_7]
    units: [unit_btn_0, unit_btn_1, unit_btn_2, unit_btn_3, unit_btn_4]
}
