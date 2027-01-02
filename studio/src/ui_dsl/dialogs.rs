use makepad_widgets::*;

macro_rules! studio_dialogs_panel {
    (
        files: [$($files:ident),+]
    ) => {
        pub(crate) const FILES: &[&[LiveId]] = &[$(ids!($files)),+];

        script_mod! {
            use mod.prelude.fab.*
            use mod.widgets.*

            mod.widgets.SolidStudy = RoundedView{
                width:Fill, height:Fill, flow:Down, visible:false, spacing:12
                padding:Inset{top:18,left:20,right:20,bottom:18}
                draw_bg +: {color:#x14161b,border_size:0.,border_radius:0.}
                View{
                    width:Fill,height:Fit,flow:Right,spacing:12,align:Align{y:0.5}
                    SLabelBold{text:"充模档案   /   只读" draw_text +: {font_size:11.,color:#x98e6d9}}
                    study_title := SLabel{width:Fill,text:""}
                    study_close := SBtn{text:"返回工作区  Esc"}
                }
                study_status := SWrapMuted{width:Fill,text:"",draw_text +: {color:#xf5c981,font_size:9.2}}
                study_content := View{
                    width:Fill,height:Fill,flow:Right,spacing:14
                    View{
                        width:Fill,height:Fill,flow:Down,spacing:9
                        View{
                            width:Fill,height:Fit,flow:Right,spacing:6,align:Align{y:0.5}
                            study_front := SChipBtn{text:"到达时间"}
                            study_heat := SChipBtn{text:"温度场"}
                            study_pressure := SChipBtn{text:"压力场"}
                            View{width:Fill,height:1}
                            study_reset := SChipBtn{text:"视角复位"}
                        }
                        study_view := SolidViewport3D{width:Fill,height:Fill}
                        study_range := SLabelMuted{width:Fill,text:""}
                        study_clock := SLabelBold{width:Fill,text:""}
                        study_origin := SWrapMuted{width:Fill,text:"" draw_text +: {font_size:8.1,color:#xa9b2c4}}
                        View{
                            width:Fill,height:Fit,flow:Right,spacing:6
                            study_start := SBtn{text:"起点"}
                            study_prev := SBtn{text:"上一帧"}
                            study_play := SEmeraldBtn{width:Fill,text:"播放"}
                            study_next := SBtn{text:"下一帧"}
                            study_finish := SBtn{text:"终点"}
                        }
                    }
                    RoundedView{
                        width:338,height:Fill,flow:Down,spacing:9
                        padding:Inset{left:14,right:14,top:13,bottom:13}
                        draw_bg +: {color:#x1e222a,border_color:#x383f49,border_radius:9.,border_size:1.}
                        View{
                            width:Fill,height:Fit,flow:Right,spacing:5,align:Align{y:0.5}
                            study_solutions := SLabelBold{width:Fill,text:""}
                            study_source := SChipBtn{text:"关联 STEP"}
                        }
                        study_g0 := SRowBtn{width:Fill,text:""}
                        study_g1 := SRowBtn{width:Fill,text:""}
                        study_g2 := SRowBtn{width:Fill,text:""}
                        study_g3 := SRowBtn{width:Fill,text:""}
                        View{height:1,width:Fill,show_bg:true,draw_bg +:{color:#x393e47}}
                        ScrollYView{
                            width:Fill,height:Fill,flow:Down,spacing:10
                            study_raw := SWrapMuted{width:Fill,text:"" draw_text +: {font_size:9.,color:#xd4dbe6}}
                            study_comparison := SWrapMuted{width:Fill,text:"" draw_text +: {font_size:8.7,color:#xc0c8d6}}
                            study_mapping := SWrapMuted{width:Fill,text:"" draw_text +: {font_size:8.4,color:#xf5c981}}
                        }
                        View{height:1,width:Fill,show_bg:true,draw_bg +:{color:#x393e47}}
                        SLabelBold{text:"Octos    /    档案复核" draw_text +:{color:#x98e6d9}}
                        study_reply := SWrapMuted{width:Fill,text:"" draw_text +: {font_size:8.8,color:#xd4dbe6}}
                        View{
                            width:Fill,height:34,flow:Right,spacing:6,align:Align{y:0.5}
                            study_query := TextInputFlat{width:Fill,height:30,margin:0,empty_text:"G1 压力 1s、对账或文件路径"}
                            study_send := SEmeraldBtn{text:"查看"}
                        }
                    }
                }
            }

            mod.widgets.SolidDocument = RoundedView{
                width: Fill, height: Fill, visible: false
                align: Align{x:0.5,y:0.5}
                draw_bg +: {color:#x0c0e14c8,border_size:0.,border_radius:0.}
                document_panel := RoundedView{
                    width: 492, height: Fit, flow: Down
                    padding: Inset{left:14,right:14,top:12,bottom:12}
                    spacing: 9
                    draw_bg +: {color:#x22252b,border_color:#x495262,border_size:1.,border_radius:10.}
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y:0.5},spacing:5
                        doc_title := SLabelBold{width:Fill,text:"工程文件"}
                        doc_group := SChipBtn{text:"编组"}
                        doc_link := SChipBtn{text:"关联 STEP"}
                        doc_unlink := SChipBtn{text:"取消关联"}
                        doc_cancel := SChipBtn{text:"返回 Esc"}
                    }
                    doc_toolbar := View{
                        width:Fill, height: Fit, flow:Right,spacing:5
                        doc_new := SBtn{width: Fill,text:"新建"}
                        doc_open := SBtn{width: Fill,text:"打开"}
                        doc_save := SBtn{width: Fill,text:"保存"}
                        doc_branch := SBtn{width: Fill,text:"另存为"}
                        doc_take := SBtn{width: Fill,text:"快照"}
                        doc_close := SBtn{width: Fill,text:"关闭"}
                    }
                    doc_caption := SWrapMuted{text:"",draw_text +: {color:#xaebbd2, font_size:8.2}}
                    doc_entry := View{
                        width: Fill,height: Fit,flow: Right,spacing: 5,align:Align{y:0.5}
                        doc_field_title := SLabelMuted{text:""}
                        doc_input := TextInputFlat{width: Fill,height: 29,empty_text:""}
                        ref_read := SBtn{text:"读取路径"}
                        doc_submit := SEmeraldBtn{text:"确定"}
                    }
                    ref_files := View{
                        width:Fill, height:Fit, flow:Down, spacing:6
                        View{
                            width:Fill, height:Fit, flow:Right, spacing:5, align:Align{y:0.5}
                            ref_back := SChipBtn{text:"上一份"}
                            ref_name := SLabelBold{width:Fill,text:""}
                            ref_variant := SChipBtn{text:"切换配置"}
                            ref_forward := SChipBtn{text:"下一份"}
                            ref_detach := SChipBtn{text:"移除本份"}
                        }
                        ref_summary := SWrapMuted{text:""}
                    }
                    doc_group_actions := View{
                        width: Fill, height: Fit, flow: Right, spacing: 5
                        doc_group_lock := SChipBtn{width: Fill,text:"整体锁定"}
                        doc_group_flex := SChipBtn{width: Fill,text:"允许拆分"}
                        doc_group_split := SChipBtn{width: Fill,text:"拆为单件"}
                    }
                    doc_stages := View{
                        width:Fill, height: Fit, flow:Right,spacing:4
                        doc_1 := SChipBtn{width:Fill,text:"01 源模型"}
                        doc_2 := SChipBtn{width:Fill,text:"02 方案与快照"}
                        doc_3 := SChipBtn{width:Fill,text:"03 工艺调整"}
                        doc_4 := SChipBtn{width:Fill,text:"04 交付"}
                    }
                    doc_list := View{
                        width:Fill, height: Fit, flow: Down, spacing:4
                        $( $files := SRowBtn{text:""} )+
                        View{
                            width: Fill, height: Fit, flow:Right,spacing:6,align:Align{y:0.5}
                            doc_prev := SChipBtn{text:"◀"}
                            doc_page := SLabelMuted{text:"",width:Fill}
                            doc_next := SChipBtn{text:"▶"}
                        }
                    }
                    ref_locate := SBtn{width:Fill,text:"应用并定位零件"}
                    doc_inspect := SWrapMuted{text:"",draw_text +: {font_size:7.6}}
                    doc_actions := View{
                        width:Fill,height:Fit,flow:Right,spacing:6
                        doc_jump := SEmeraldBtn{width:Fill,text:"进入关联阶段"}
                        doc_copy := SBtn{text:"复制路径"}
                    }
                    doc_problem := SWrapMuted{text:"",draw_text +: {color:#xffac85,font_size:8.2}}
                }
            }

            mod.widgets.SolidUnits = RoundedView{
                width: Fill, height: Fill, visible: false
                align: Align{x: 0.5, y: 0.5}
                draw_bg +: { color: #x0c0e14c8, border_size: 0.0, border_radius: 0.0 }
                RoundedView{
                    width: 420, height: Fit, flow: Down
                    padding: Inset{left: 18, right: 18, top: 16, bottom: 16}
                    spacing: 12
                    draw_bg +: { color: #x232630, border_size: 1.2, border_color: #x4c5468, border_radius: 8.0 }
                    SLabelBold{ text: "确认 STL 源单位" }
                    lbl_stl_size := SWrapMuted{ text: "STL 不含单位标记" }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 7
                        btn_units_cancel := SBtn{ text: "取消" }
                        View{ width: Fill, height: 1 }
                        btn_units_m := SBtn{ text: "米" }
                        btn_units_cm := SBtn{ text: "厘米" }
                        btn_units_in := SBtn{ text: "英寸" }
                        btn_units_mm := SEmeraldBtn{ text: "毫米 (1∶1)" }
                    }
                }
            }

            mod.widgets.SolidCloseGuard = RoundedView{
                width: Fill
                height: Fill
                visible: false
                align: Align{x: 0.5, y: 0.5}
                draw_bg +: {
                    color: #x0c0e14c8
                    border_size: 0.0
                    border_radius: 0.0
                }
                RoundedView{
                    width: 410
                    height: Fit
                    flow: Down
                    padding: Inset{left: 18, right: 18, top: 16, bottom: 16}
                    spacing: 10
                    draw_bg +: {
                        color: #x232630
                        border_size: 1.2
                        border_color: #x4c5468
                        border_radius: 8.0
                    }
                    SLabelBold{
                        text: "存在未保存的工程变更"
                        draw_text +: { font_size: 11.2, color: #xf3f5fa }
                    }
                    SWrapMuted{
                        text: "当前批量、工艺分配或定型状态已变更。若保存失败，系统将严格保留已打开的工程，不会丢失您的工作。"
                        draw_text +: { font_size: 8.4 }
                    }
                    lbl_close_guard_err := SWrapMuted{
                        visible: false
                        text: ""
                        draw_text +: { color: #xff8f85, font_size: 8.2 }
                    }
                    View{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{y: 0.5}
                        spacing: 8
                        btn_guard_cancel := SBtn{ text: "取消返回" }
                        View{ width: Fill, height: 1 }
                        btn_guard_discard := SBtn{
                            text: "放弃修改"
                            draw_bg +: { color: #x3a2325, color_hover: #x4e2d30, border_color: #x8f4548 }
                            draw_text +: { color: #xffaaa2 }
                        }
                        btn_guard_save_proceed := SEmeraldBtn{ text: "保存并继续" }
                    }
                }
            }

            mod.widgets.SolidAgentSetup = RoundedView{
                width: Fill
                height: Fill
                visible: false
                align: Align{x: 0.5, y: 0.5}
                draw_bg +: {
                    color: #x0c0e14cc
                    border_size: 0.0
                    border_radius: 0.0
                }
                agent_setup_panel := RoundedView{
                    width: 640
                    height: Fit
                    flow: Down
                    padding: Inset{left: 18, right: 18, top: 15, bottom: 15}
                    spacing: 10
                    draw_bg +: {
                        color: #x22252b
                        border_size: 1.2
                        border_color: #x495262
                        border_radius: 10.0
                    }

                    // Modal Header
                    View{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{y: 0.5}
                        spacing: 8
                        SLabelBold{
                            text: "本地 Agent 探测与设置"
                            draw_text +: { font_size: 11.4, color: #xf3f5fa }
                        }
                        as_status_badge := RoundedView{
                            width: Fit
                            height: Fit
                            padding: Inset{left: 7, right: 7, top: 2, bottom: 2}
                            draw_bg +: {
                                color: #x1d2b24
                                border_size: 1.0
                                border_color: #x3c7656
                                border_radius: 9.0
                            }
                            lbl_as_status := SLabel{
                                text: "探测中…"
                                draw_text +: { color: #x73e3a4, font_size: 7.5 }
                            }
                        }
                        View{ width: Fill, height: 1 }
                        btn_as_reprobe := SChipBtn{ text: "↻ 重新探测" }
                        btn_as_close := SChipBtn{ text: "返回 Esc" }
                    }

                    SWrapMuted{
                        text: "自动探测本机已安装的 Codex、AGY (Antigravity) 与 Octos 运行时，直接复用各 CLI 本地登录态，Solid Studio 不保存任何 API Key 或令牌。"
                        draw_text +: { font_size: 8.0, color: #xa4b0c4 }
                    }

                    // Section 1: 3 Live-Probed Runtime Cards
                    SLabelBold{
                        text: "1. 本地运行时探测（点击选择）"
                        draw_text +: { font_size: 8.6, color: #xdde4f0 }
                    }
                    View{
                        width: Fill
                        height: Fit
                        flow: Right
                        spacing: 8

                        as_card_codex := SCard{
                            width: Fill
                            spacing: 4
                            padding: Inset{left: 9, right: 9, top: 8, bottom: 8}
                            btn_as_rt_codex := SVariantBtn{
                                width: Fill
                                text: "Codex · 探测中…"
                                padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                            }
                            lbl_as_rt_codex_sub := SLabelMuted{
                                width: Fill
                                text: "检测本地账号与模型…"
                                draw_text +: { font_size: 7.4 }
                            }
                        }

                        as_card_agy := SCard{
                            width: Fill
                            spacing: 4
                            padding: Inset{left: 9, right: 9, top: 8, bottom: 8}
                            btn_as_rt_agy := SVariantBtn{
                                width: Fill
                                text: "AGY · 探测中…"
                                padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                            }
                            lbl_as_rt_agy_sub := SLabelMuted{
                                width: Fill
                                text: "检测 ACP v1 会话…"
                                draw_text +: { font_size: 7.4 }
                            }
                        }

                        as_card_octos := SCard{
                            width: Fill
                            spacing: 4
                            padding: Inset{left: 9, right: 9, top: 8, bottom: 8}
                            btn_as_rt_octos := SVariantBtn{
                                width: Fill
                                text: "Octos · 探测中…"
                                padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                            }
                            lbl_as_rt_octos_sub := SLabelMuted{
                                width: Fill
                                text: "检测 OUP 3.0 路由…"
                                draw_text +: { font_size: 7.4 }
                            }
                        }
                    }

                    // Active Runtime Account & Transport Detail Card
                    as_account_box := SCard{
                        width: Fill
                        spacing: 5
                        padding: Inset{left: 11, right: 11, top: 9, bottom: 9}
                        draw_bg +: {
                            color: #x1c222b
                            border_color: #x394558
                            border_radius: 6.0
                        }
                        View{
                            width: Fill
                            height: Fit
                            flow: Right
                            align: Align{y: 0.5}
                            spacing: 8
                            lbl_as_acct_title := SLabelBold{
                                width: Fill
                                text: "正在探测本地账号…"
                                draw_text +: { font_size: 8.8, color: #x7fe5ad }
                            }
                            btn_as_login := SChipBtn{ text: "登录账号" }
                            btn_as_check := SChipBtn{ text: "重新验证" }
                        }
                        lbl_as_acct_detail := SWrapMuted{
                            text: ""
                            draw_text +: { font_size: 7.8, color: #xb7c2d6 }
                        }
                        lbl_as_transport := SLabelMuted{
                            width: Fill
                            text: ""
                            draw_text +: { font_size: 7.4, color: #x8ca0be }
                        }
                    }

                    // Octos-only Profile Selector & Inline Route Config Panel
                    as_octos_panel := SCard{
                        visible: false
                        width: Fill
                        spacing: 6
                        padding: Inset{left: 11, right: 11, top: 9, bottom: 9}
                        draw_bg +: {
                            color: #x1a2029
                            border_color: #x37475e
                            border_radius: 6.0
                        }
                        View{
                            width: Fill
                            height: Fit
                            flow: Right
                            align: Align{y: 0.5}
                            spacing: 6
                            lbl_as_op_hdr := SLabelBold{
                                width: Fill
                                text: "Octos Profile 选择"
                                draw_text +: { font_size: 8.4, color: #xdde6f5 }
                            }
                            btn_as_op_prev := SChipBtn{ text: "◀", padding: Inset{left: 5, right: 5, top: 2, bottom: 2} }
                            lbl_as_op_page := SLabelMuted{ text: "1/1", draw_text +: { font_size: 7.4 } }
                            btn_as_op_next := SChipBtn{ text: "▶", padding: Inset{left: 5, right: 5, top: 2, bottom: 2} }
                            btn_as_op_migrate := SChipBtn{
                                visible: false
                                text: "导入旧版 v2"
                                draw_bg +: { color: #x292418, border_color: #x8a6930 }
                                draw_text +: { color: #xffd488, font_size: 7.5 }
                            }
                            btn_as_op_route_toggle := SChipBtn{
                                text: "+ 配置路由"
                                draw_bg +: { color: #x1d2b3a, border_color: #x3f6fa3 }
                                draw_text +: { color: #x9ccbff, font_size: 7.5 }
                            }
                        }
                        View{
                            width: Fill
                            height: Fit
                            flow: Down
                            spacing: 4
                            View{
                                width: Fill
                                height: Fit
                                flow: Right
                                spacing: 6
                                btn_as_op_0 := SVariantBtn{ width: Fill, text: "local", padding: Inset{left: 8, right: 8, top: 4, bottom: 4} }
                                btn_as_op_1 := SVariantBtn{ width: Fill, text: "", padding: Inset{left: 8, right: 8, top: 4, bottom: 4} }
                            }
                            View{
                                width: Fill
                                height: Fit
                                flow: Right
                                spacing: 6
                                btn_as_op_2 := SVariantBtn{ width: Fill, text: "", padding: Inset{left: 8, right: 8, top: 4, bottom: 4} }
                                btn_as_op_3 := SVariantBtn{ width: Fill, text: "", padding: Inset{left: 8, right: 8, top: 4, bottom: 4} }
                            }
                        }
                        lbl_as_op_summary := SLabelMuted{
                            width: Fill
                            text: ""
                            draw_text +: { font_size: 7.4, color: #x94a8c7 }
                        }

                        // Collapsible Inline Octos Route Form (writes via OUP 3.0 `profile/llm/upsert`)
                        as_octos_route_form := RoundedView{
                            visible: false
                            width: Fill
                            height: Fit
                            flow: Down
                            spacing: 6
                            padding: Inset{left: 9, right: 9, top: 8, bottom: 8}
                            draw_bg +: {
                                color: #x161b23
                                border_size: 1.0
                                border_color: #x3d587a
                                border_radius: 5.0
                            }
                            View{
                                width: Fill
                                height: Fit
                                flow: Right
                                align: Align{y: 0.5}
                                spacing: 5
                                SLabelMuted{ text: "Provider", draw_text +: { font_size: 7.6 } }
                                btn_as_or_prov_0 := SChipBtn{ width: Fill, text: "OpenAI" }
                                btn_as_or_prov_1 := SChipBtn{ width: Fill, text: "OpenAI 兼容" }
                                btn_as_or_prov_2 := SChipBtn{ width: Fill, text: "Anthropic" }
                                btn_as_or_prov_3 := SChipBtn{ width: Fill, text: "Gemini" }
                            }
                            inp_as_or_url := TextInputFlat{
                                width: Fill
                                height: 27
                                empty_text: "Base URL（如 http://127.0.0.1:8000/v1，官方默认可留空）"
                            }
                            View{
                                width: Fill
                                height: Fit
                                flow: Right
                                spacing: 6
                                inp_as_or_model := TextInputFlat{
                                    width: Fill
                                    height: 27
                                    empty_text: "模型 ID（如 DeepSeek-V4.1-Flash）"
                                }
                                inp_as_or_key := TextInputFlat{
                                    width: Fill
                                    height: 27
                                    empty_text: "API Key（直写 ~/.octos，可留空）"
                                }
                            }
                            View{
                                width: Fill
                                height: Fit
                                flow: Right
                                align: Align{y: 0.5}
                                spacing: 6
                                SLabelMuted{
                                    width: Fill
                                    text: "直调 OUP profile/llm/upsert 写入 ~/.octos/octos.db，Studio 不留存密钥。"
                                    draw_text +: { font_size: 7.1 }
                                }
                                btn_as_or_cancel := SChipBtn{ text: "收起" }
                                btn_as_or_save := SEmeraldBtn{
                                    text: "写入 Octos 路由"
                                    padding: Inset{left: 9, right: 9, top: 4, bottom: 4}
                                }
                            }
                        }
                    }

                    // Section 2: Model, Reasoning Effort & Policy
                    SLabelBold{
                        text: "2. 实时模型、推理强度与权限策略"
                        draw_text +: { font_size: 8.6, color: #xdde4f0 }
                    }
                    View{
                        width: Fill
                        height: Fit
                        flow: Down
                        spacing: 5
                        View{
                            width: Fill
                            height: Fit
                            flow: Right
                            spacing: 6
                            btn_as_model_0 := SVariantBtn{ width: Fill, text: "默认模型" }
                            btn_as_model_1 := SVariantBtn{ width: Fill, text: "" }
                        }
                        View{
                            width: Fill
                            height: Fit
                            flow: Right
                            spacing: 6
                            btn_as_model_2 := SVariantBtn{ width: Fill, text: "" }
                            btn_as_model_3 := SVariantBtn{ width: Fill, text: "" }
                        }
                    }

                    View{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{y: 0.5}
                        spacing: 6
                        SLabelMuted{
                            text: "推理强度"
                            draw_text +: { font_size: 7.9 }
                        }
                        btn_as_effort_0 := SChipBtn{ width: Fill, text: "Low" }
                        btn_as_effort_1 := SChipBtn{ width: Fill, text: "Medium" }
                        btn_as_effort_2 := SChipBtn{ width: Fill, text: "High" }
                        btn_as_effort_3 := SChipBtn{ width: Fill, text: "XHigh" }
                    }

                    View{
                        width: Fill
                        height: Fit
                        flow: Right
                        spacing: 8
                        btn_as_policy_ui := SVariantBtn{
                            width: Fill
                            text: "仅控界面（推荐 · 禁止外部脚本）"
                        }
                        btn_as_policy_dev := SVariantBtn{
                            width: Fill
                            text: "改源码（允许编辑仓库 · 需审批）"
                        }
                    }

                    lbl_as_notice := SWrapMuted{
                        visible: false
                        text: ""
                        draw_text +: { font_size: 8.0, color: #xf5c981 }
                    }

                    // Footer
                    View{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{y: 0.5}
                        spacing: 8
                        lbl_as_footer_hint := SLabelMuted{
                            width: Fill
                            text: "仅保存运行时、模型与策略偏好，不含任何密钥。"
                            draw_text +: { font_size: 7.4 }
                        }
                        btn_as_cancel := SBtn{ text: "取消" }
                        btn_as_save := SEmeraldBtn{ text: "保存并切换 Agent" }
                    }
                }
            }
        }
    };
}

studio_dialogs_panel! {
    files: [doc_f0, doc_f1, doc_f2, doc_f3, doc_f4]
}
