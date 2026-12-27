//! Universal Makepad Splash UI layout (`script_mod!`) for `solid-studio` v2.1
//! (`ADR-16` Plan B 3-Pane Decoupling + `ADR-17` 4 Standalone Process Stages + `ADR-18` 2 Allocate).
//!
//! Zero product-specific text, zero dev jargon, zero statically pinned tables in Right Octos dock.

use makepad_widgets::*;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

    // ---- Shared Fab v2.1 Typography & Surfaces ----

    let SLabel = Label{
        padding: 0
        margin: 0
        width: Fit
        height: Fit
        draw_text +: {
            color: #xf3f4f6
            text_style: theme.font_regular{ font_size: 8.8 }
        }
    }

    let SLabelDim = SLabel{
        draw_text +: {
            color: #xb4b8c4
            text_style: theme.font_regular{ font_size: 8.2 }
        }
    }

    let SLabelMuted = SLabel{
        draw_text +: {
            color: #x8e93a2
            text_style: theme.font_regular{ font_size: 7.7 }
        }
    }

    let SLabelBold = SLabel{
        draw_text +: {
            color: #xf3f4f6
            text_style: theme.font_bold{ font_size: 9.0 }
        }
    }

    let SWrap = Label{
        padding: 0
        margin: 0
        width: Fill
        height: Fit
        draw_text +: {
            color: #xd6dae6
            text_style: theme.font_regular{ font_size: 8.3, line_spacing: 1.32 }
        }
    }

    let SWrapMuted = Label{
        padding: 0
        margin: 0
        width: Fill
        height: Fit
        draw_text +: {
            color: #x9ca1b0
            text_style: theme.font_regular{ font_size: 7.7, line_spacing: 1.26 }
        }
    }

    let SBtn = ButtonFlat{
        margin: 0
        padding: Inset{left: 9, right: 9, top: 4, bottom: 4}
        draw_bg +: {
            color: #x31323a
            color_hover: #x3c3e48
            color_down: #x27282f
            color_focus: #x31323a
            border_size: 1.0
            border_color: #x454854
            border_color_hover: #x5a5e6d
            border_radius: 3.5
        }
        draw_text +: {
            color: #xd8dce6
            color_hover: #xffffff
            color_down: #xffffff
            color_focus: #xd8dce6
            text_style: theme.font_regular{ font_size: 8.4 }
        }
    }

    let STabBtn = SBtn{
        padding: Inset{left: 10, right: 10, top: 4, bottom: 4}
        draw_bg +: {
            color: #x00000000
            color_hover: #x33353e
            color_down: #x282930
            color_focus: #x00000000
            border_size: 1.0
            border_color: #x00000000
            border_color_hover: #x454754
            border_radius: 3.0
        }
        draw_text +: {
            color: #x969aa8
            color_hover: #xf3f4f6
            text_style: theme.font_regular{ font_size: 8.4 }
        }
    }

    let SProcessTab = STabBtn{
        width: Fill
        draw_bg +: {
            color_disabled: #x202127
            color_2_disabled: #x202127
            border_color_disabled: #x303238
            border_color_2_disabled: #x303238
        }
        draw_text +: { color_disabled: #x808591 }
    }

    let SGlass = RoundedView{
        width: Fit
        height: Fit
        draw_bg +: {
            color: #x202128ea
            border_size: 1.0
            border_color: #x434654
            border_radius: 5.5
        }
    }

    let SCard = RoundedView{
        width: Fill
        height: Fit
        flow: Down
        padding: Inset{left: 10, right: 10, top: 8, bottom: 8}
        spacing: 5
        draw_bg +: {
            color: #x2c2d34
            border_size: 1.0
            border_color: #x3d3f4a
            border_radius: 5.0
        }
    }

    let SEmeraldBtn = SBtn{
        padding: Inset{left: 12, right: 12, top: 6, bottom: 6}
        draw_bg +: {
            color: #x48bd7c
            color_disabled: #x303239
            color_2_disabled: #x303239
            border_color_disabled: #x40424a
            border_color_2_disabled: #x40424a
            color_hover: #x58ce8c
            color_down: #x3ba56a
            color_focus: #x48bd7c
            border_size: 1.0
            border_color: #x6de2a0
            border_radius: 4.0
        }
        draw_text +: {
            color: #x0a1c12
            color_disabled: #x9499a5
            color_hover: #x07150d
            color_down: #x07150d
            color_focus: #x0a1c12
            text_style: theme.font_bold{ font_size: 8.8 }
        }
    }

    let SChipBtn = SBtn{
        padding: Inset{left: 8, right: 8, top: 3, bottom: 3}
        draw_bg +: {
            color: #x292b33
            color_hover: #x353844
            border_color: #x424655
            border_radius: 3.5
        }
        draw_text +: {
            color: #xc6ccda
            text_style: theme.font_regular{ font_size: 7.8 }
        }
    }

    let SRowBtn = ButtonFlat{
        width: Fill
        height: Fit
        margin: 0
        padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
        align: Align{x: 0.0, y: 0.5}
        draw_bg +: {
            color: #x272830
            color_hover: #x333540
            color_down: #x23242b
            color_focus: #x272830
            border_size: 1.0
            border_color: #x353742
            border_color_hover: #x4e5263
            border_radius: 3.5
        }
        draw_text +: {
            color: #xdce0ea
            color_hover: #xffffff
            text_style: theme.font_regular{ font_size: 8.1 }
        }
    }

    let SVariantBtn = ButtonFlat{
        width: Fill
        height: Fit
        margin: 0
        padding: Inset{left: 9, right: 9, top: 6, bottom: 6}
        align: Align{x: 0.0, y: 0.5}
        draw_bg +: {
            color: #x26272f
            color_hover: #x31333e
            color_down: #x22232a
            color_focus: #x26272f
            border_size: 1.0
            border_color: #x3a3d49
            border_color_hover: #x55596a
            border_radius: 4.5
        }
        draw_text +: {
            color: #xe0e4ee
            color_hover: #xffffff
            text_style: theme.font_regular{ font_size: 8.0 }
        }
    }

    let SScrubSeg = ButtonFlat{
        width: 22
        height: 16
        margin: 0
        padding: 0
        text: ""
        draw_bg +: {
            color: #x383b48
            color_hover: #x50c885
            color_down: #x42b878
            border_size: 0.0
            border_radius: 2.0
        }
    }

    let SAllocNameBtn = ButtonFlat{
        width: Fill
        height: Fit
        margin: 0
        padding: Inset{left: 2, right: 4, top: 2, bottom: 2}
        align: Align{x: 0.0, y: 0.5}
        draw_bg +: {
            color: #x00000000
            color_hover: #x343744
            color_down: #x292b36
            color_focus: #x00000000
            border_size: 0.0
            border_radius: 3.0
        }
        draw_text +: {
            color: #xf3f4f6
            color_hover: #xffffff
            text_style: theme.font_bold{ font_size: 8.1 }
        }
    }

    let SOptionCard = RoundedView{
        width: Fill
        height: Fit
        flow: Down
        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
        spacing: 2
        draw_bg +: {
            color: #x282931
            border_size: 1.0
            border_color: #x3e404c
            border_radius: 4.5
        }
    }

    let SDot = RoundedView{
        width: 7
        height: 7
        draw_bg +: {
            color: #x42b878
            border_radius: 3.5
        }
    }

    let SReceiptPill = RoundedView{
        width: Fill
        height: Fit
        padding: Inset{left: 9, right: 9, top: 5, bottom: 5}
        draw_bg +: {
            color: #x1b2b22
            border_size: 1.0
            border_color: #x3a7c56
            border_radius: 4.0
        }
    }

    let SChatBubble = RoundedView{
        width: Fill
        height: Fit
        flow: Down
        padding: Inset{left: 9, right: 9, top: 7, bottom: 7}
        spacing: 3
        draw_bg +: {
            color: #x2c2e36
            border_size: 1.0
            border_color: #x3e414d
            border_radius: 4.5
        }
    }

    // ---- Main Root Widget ----

    mod.widgets.SolidStudioRoot = View{
        width: Fill
        height: Fill
        flow: Overlay
        spacing: 0
        padding: 0

        root_main_col := View{
            width: Fill
            height: Fill
            flow: Down
            spacing: 0
            padding: 0

        // ============================================================
        // 1. TOP BAR (40px — ADR-18 4-Stage Primary Axis + Pane Toggles)
        // ============================================================
        top_bar := RoundedView{
            width: Fill
            height: 40
            flow: Right
            align: Align{y: 0.5}
            padding: Inset{left: 10, right: 10}
            spacing: 8
            draw_bg +: {
                color: #x242427
                border_size: 1.0
                border_color: #x34363e
                border_radius: 0.0
            }

            btn_brand_hub := SBtn{
                text: "❖ Solid Studio"
                padding: Inset{left: 9, right: 9, top: 4, bottom: 4}
                draw_bg +: { color: #x2c2d34, border_color: #x42444f, border_radius: 4.0 }
                draw_text +: { color: #xf3f4f6, text_style: theme.font_bold{ font_size: 9.0 } }
            }

            btn_document := SChipBtn{
                text:"项目文件 ▾"
                padding: Inset{left:9,right:9,top:4,bottom:4}
                draw_bg +: {color:#x1d1e23,border_color:#x363842}
                draw_text +: {color:#xdbdee8,font_size:8.2}
            }

            proj_actions_wrap := View{
                width: Fit
                height: Fit
                visible: false
                flow: Right
                align: Align{y: 0.5}
                spacing: 4
                btn_proj_save := SChipBtn{ text: "保存" }
                btn_proj_undo := SChipBtn{ text: "↩" }
                btn_proj_save_as := SChipBtn{ text: "另存为" }
                btn_proj_close := SChipBtn{ text: "关闭" }
            }

            View{ width: Fill, height: 1 }

            // Realigned ADR-18 4-Stage Primary Axis
            stage_tabs_wrap := RoundedView{
                width: Fit
                height: 26
                flow: Right
                align: Align{y: 0.5}
                padding: Inset{left: 3, right: 3}
                spacing: 2
                draw_bg +: { color: #x1b1c20, border_size: 1.0, border_color: #x32343d, border_radius: 4.0 }
                stage_btn_import := STabBtn{ text: "1 Import · 装配" }
                stage_btn_allocate := STabBtn{ text: "2 Allocate · 成本分配" }
                stage_btn_adapt := STabBtn{ text: "3 Adapt · 工艺改模" }
                stage_btn_ship := STabBtn{ text: "4 Ship · 交付" }
            }

            View{ width: Fill, height: 1 }

            btn_rollup_pill := SBtn{
                text: "● 等待载入模型"
                padding: Inset{left: 9, right: 9, top: 3, bottom: 3}
                draw_bg +: { color: #x1d2d24, border_color: #x3d7d57, border_radius: 10.0 }
                draw_text +: { color: #x6be29e, text_style: theme.font_bold{ font_size: 8.1 } }
            }

            btn_left_toggle := SBtn{
                text: "◧ 工作台"
                padding: Inset{left: 8, right: 8, top: 3, bottom: 3}
                draw_bg +: { color: #x25324a, border_color: #x4b85e6, border_radius: 4.0 }
                draw_text +: { color: #x8ebbff, text_style: theme.font_regular{ font_size: 8.0 } }
            }

            btn_ai_toggle := SBtn{
                text: "✦ Octos"
                padding: Inset{left: 8, right: 8, top: 3, bottom: 3}
                draw_bg +: { color: #x25324a, border_color: #x4e85e8, border_radius: 4.0 }
                draw_text +: { color: #x8ebbff, text_style: theme.font_regular{ font_size: 8.0 } }
            }

            btn_deliver_top := SBtn{
                text: "Deliver"
                padding: Inset{left: 9, right: 9, top: 3, bottom: 3}
                draw_bg +: { color: #x2c2e35, border_color: #x464854, border_radius: 4.0 }
                draw_text +: { color: #xe2e6f0 }
            }
        }

        // ============================================================
        // 2. UNIVERSAL PROJECT HUB SCREEN (Zero Dev Jargon)
        // ============================================================
        hub_screen := View{
            width: Fill
            height: Fill
            flow: Down
            padding: Inset{left: 36, right: 36, top: 26, bottom: 26}
            spacing: 16

            View{
                width: Fill
                height: Fit
                flow: Down
                spacing: 5
                SLabelBold{
                    text: "通用硬件生成式设计工作台 · Solid Studio v3.0"
                    draw_text +: { font_size: 16.0 }
                }
                SLabelDim{
                    text: "拖入一个 URDF（STL 网格）、STEP / STP、STL、3MF 模型或 .solidproj 工程。暂不支持原生 SLDASM / SLDPRT 和仅含打印指令的归档。"
                    draw_text +: { font_size: 9.2 }
                }
            }

            SCard{
                flow: Down
                spacing: 6
                padding: Inset{left: 14, right: 14, top: 12, bottom: 10}

                View{
                    width: Fill
                    height: Fit
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 10
                    SLabelBold{ text: "导入任意模型" }
                    hub_cad_input := TextInputFlat{
                        width: Fill
                        height: 30
                        empty_text: "粘贴模型或工程路径（支持 ~/），按回车载入…"
                    }
                    btn_hub_load := SEmeraldBtn{ text: "载入模型" }
                    btn_hub_browse := SBtn{
                        text: "浏览文件..."
                        padding: Inset{left: 11, right: 11, top: 6, bottom: 6}
                    }
                    btn_hub_units := SBtn{ text: "STL · mm" }
                    btn_hub_synthetic := SBtn{
                        text: "生成通用 3 件测试装配 (.stl)"
                        padding: Inset{left: 11, right: 11, top: 6, bottom: 6}
                    }
                }

                lbl_hub_status := SLabel{
                    visible: false
                    text: ""
                    draw_text +: { color: #xf5b041, text_style: theme.font_regular{ font_size: 8.3 } }
                }
            }

            View{
                width: Fill
                height: Fill
                flow: Right
                spacing: 16

                SCard{
                    width: Fill
                    height: Fill
                    spacing: 7
                    padding: Inset{left: 14, right: 14, top: 12, bottom: 12}

                    View{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{y: 0.5}
                        SLabelBold{ text: "本地可直接载入的装配体与模型" }
                        View{ width: Fill, height: 1 }
                        lbl_hub_cad_count := SLabelMuted{ text: "0 个模型" }
                    }
                    SWrapMuted{ text: "自动发现工作区内可直接载入的装配体与零件文件；点击任意条目即刻进入 3D 拆解与全局成本工艺分配。" }

                    btn_hub_cad_0 := SRowBtn{ text: "" }
                    btn_hub_cad_1 := SRowBtn{ text: "" }
                    btn_hub_cad_2 := SRowBtn{ text: "" }
                    btn_hub_cad_3 := SRowBtn{ text: "" }
                    btn_hub_cad_4 := SRowBtn{ text: "" }
                    btn_hub_cad_5 := SRowBtn{ text: "" }
                    btn_hub_cad_6 := SRowBtn{ text: "" }
                    btn_hub_cad_7 := SRowBtn{ text: "" }
                }

                SCard{
                    width: Fill
                    height: Fill
                    spacing: 7
                    padding: Inset{left: 14, right: 14, top: 12, bottom: 12}

                    View{
                        width: Fill
                        height: Fit
                        flow: Right
                        align: Align{y: 0.5}
                        spacing: 8
                        lbl_hub_proj_title := SLabelBold{ text: "工作区已有设计工程" }
                        View{ width: Fill, height: 1 }
                        lbl_hub_proj_count := SLabelMuted{ text: "0 个工程" }
                        btn_hub_new_proj := SEmeraldBtn{
                            text: "＋ 新建工程"
                            padding: Inset{left: 9, right: 9, top: 3, bottom: 3}
                        }
                        btn_hub_browse_proj := SBtn{
                            text: "选择工程..."
                            padding: Inset{left: 9, right: 9, top: 3, bottom: 3}
                        }
                    }
                    lbl_hub_directory := SWrapMuted{ text: "" }
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 6
                        hub_project_search := TextInput{
                            width: Fill
                            height: 26
                            empty_text: "搜索工程名或目录名"
                            padding: Inset{left: 8, right: 6, top: 4, bottom: 4}
                            draw_bg +: { color: #x191a1f, border_size: 1.0, border_color: #x343640, border_radius: 4.0 }
                            draw_text +: { color: #xe8ebf2, text_style: theme.font_regular{ font_size: 8.1 } }
                        }
                        btn_hub_clear_search := SChipBtn{ text: "清除" }
                        btn_hub_refresh := SChipBtn{ text: "刷新" }
                    }
                    lbl_hub_empty := SWrapMuted{ text: "" }

                    btn_hub_proj_0 := SRowBtn{ text: "" }
                    btn_hub_proj_1 := SRowBtn{ text: "" }
                    btn_hub_proj_2 := SRowBtn{ text: "" }
                    btn_hub_proj_3 := SRowBtn{ text: "" }
                    btn_hub_proj_4 := SRowBtn{ text: "" }
                    btn_hub_proj_5 := SRowBtn{ text: "" }
                    hub_project_pages := View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 8
                        lbl_hub_page := SLabelMuted{ text: "" }
                        View{ width: Fill, height: 1 }
                        btn_hub_prev := SChipBtn{ text: "上一页" }
                        btn_hub_next := SChipBtn{ text: "下一页" }
                    }
                }
            }
        }

        // ============================================================
        // 3. ADR-16 PLAN B 3-PANE DECOUPLED WORKSPACE
        //    [Left Workbench 308px] | [Center Pure 3D Stage Fill] | [Right Pure Octos Chat 336px]
        // ============================================================
        workspace_screen := View{
            width: Fill
            height: Fill
            flow: Right
            spacing: 0
            visible: false

            // --------------------------------------------------------
            // LEFT PANE: Dedicated Collapsible Design Workbench (308px)
            // --------------------------------------------------------
            left_workbench := RoundedView{
                width: 308
                height: Fill
                flow: Down
                padding: Inset{left: 10, right: 10, top: 8, bottom: 8}
                spacing: 7
                draw_bg +: {
                    color: #x25262b
                    border_size: 1.0
                    border_color: #x373944
                    border_radius: 0.0
                }

                // Workbench Header
                View{
                    width: Fill
                    height: 24
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 6
                    lbl_wb_title := SLabelBold{ text: "设计探索台 · 装配与单元" }
                    View{ width: Fill, height: 1 }
                    btn_wb_lock := SChipBtn{ text: "🔒 锁定单元", visible: true }
                    btn_wb_collapse := SChipBtn{ text: "<", padding: Inset{left: 6, right: 6, top: 2, bottom: 2} }
                }

                // === 1 IMPORT WORKBENCH PANEL (LD-16) ===
                imp_tabs := View{
                    width:Fill height:Fit flow:Right spacing:4
                    imp_goals := SChipBtn{width:Fill text:"目标"}
                    imp_assets := SChipBtn{width:Fill text:"装配树"}
                    imp_zones := SChipBtn{width:Fill text:"区域"}
                    imp_force := SChipBtn{width:Fill text:"受力"}
                    imp_dfm := SChipBtn{width:Fill text:"DFM"}
                }
                imp_intake := ScrollYView{
                    width:Fill height:Fill flow:Down spacing:9
                    SCard{
                        spacing:6
                        View{
                            width:Fill height:Fit flow:Right align:Align{y:0.5} spacing:5
                            SLabelBold{width:Fill text:"01    核心目标"}
                            imp_parse := SChipBtn{width:72 text:"提取参数"}
                            imp_reset := SChipBtn{width:48 text:"重置"}
                        }
                        imp_purpose := TextInputFlat{width:Fill height:28 empty_text:"目标说明，如加长前臂或更新舵机"}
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
                    imp_solve := SEmeraldBtn{width:Fill text:"确认目标并生成多工艺方案"}
                    imp_keep := SBtn{width:Fill text:"仅确认目标"}
                    imp_references := SBtn{width:Fill text:"比对旧版装配与 BOM"}
                }

                imp_paint := ScrollYView{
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
                wb_import := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 5

                    SCard{
                        spacing: 3
                        padding: Inset{left: 9, right: 9, top: 6, bottom: 6}
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            SLabelDim{ text: "整机定型进展汇总" }
                            View{ width: Fill, height: 1 }
                            lbl_imp_prog := SLabelBold{ text: "0/0 (0%)", draw_text +: { color: #x6ce4a0 } }
                        }
                        lbl_imp_meta := SLabelMuted{ text: "0 组制造单元 · 0 组不可分" }
                    }

                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                        SLabelBold{ text: "装配树与不可分整体", draw_text +: { font_size: 8.3 } }
                        View{ width: Fill, height: 1 }
                        unit_hint := SLabelMuted{ text: "任意件可独立打开" }
                        unit_pages := View{
                            width:Fit height:Fit flow:Right spacing:3 align:Align{y:0.5} visible:false
                            unit_prev := SChipBtn{text:"◀"}
                            unit_number := SLabelMuted{text:"1 / 2"}
                            unit_next := SChipBtn{text:"▶"}
                        }
                    }

                    unit_btn_0 := SRowBtn{ text: "" }
                    unit_btn_1 := SRowBtn{ text: "" }
                    unit_btn_2 := SRowBtn{ text: "" }
                    unit_btn_3 := SRowBtn{ text: "" }
                    unit_btn_4 := SRowBtn{ text: "" }

                    // Filterable + Paginated 8-Row Part Browser (handles 28-part to 131+-part assemblies cleanly!)
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                        part_filter_input := TextInput{
                            width: Fill
                            height: 23
                            empty_text: "过滤部件名…"
                            padding: Inset{left: 6, right: 6, top: 3, bottom: 3}
                            draw_bg +: { color: #x191a1f, border_size: 1.0, border_color: #x343640, border_radius: 4.0 }
                            draw_text +: { color: #xe8ebf2, text_style: theme.font_regular{ font_size: 7.7 } }
                        }
                        btn_parts_scope := SChipBtn{ text: "全部", padding: Inset{left: 5, right: 5, top: 2.5, bottom: 2.5} }
                        btn_parts_prev := SChipBtn{ text: "◀", padding: Inset{left: 5, right: 5, top: 2.5, bottom: 2.5} }
                        lbl_parts_page := SLabelMuted{ text: "1-8/8", draw_text +: { font_size: 7.4 } }
                        btn_parts_next := SChipBtn{ text: "▶", padding: Inset{left: 5, right: 5, top: 2.5, bottom: 2.5} }
                    }
                    part_btn_0 := SRowBtn{ text: "", padding: Inset{left: 7, right: 7, top: 2.5, bottom: 2.5} }
                    part_btn_1 := SRowBtn{ text: "", padding: Inset{left: 7, right: 7, top: 2.5, bottom: 2.5} }
                    part_btn_2 := SRowBtn{ text: "", padding: Inset{left: 7, right: 7, top: 2.5, bottom: 2.5} }
                    part_btn_3 := SRowBtn{ text: "", padding: Inset{left: 7, right: 7, top: 2.5, bottom: 2.5} }
                    part_btn_4 := SRowBtn{ text: "", padding: Inset{left: 7, right: 7, top: 2.5, bottom: 2.5} }
                    part_btn_5 := SRowBtn{ text: "", padding: Inset{left: 7, right: 7, top: 2.5, bottom: 2.5} }
                    part_btn_6 := SRowBtn{ text: "", padding: Inset{left: 7, right: 7, top: 2.5, bottom: 2.5} }
                    part_btn_7 := SRowBtn{ text: "", padding: Inset{left: 7, right: 7, top: 2.5, bottom: 2.5} }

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
                        lbl_fea_weakest := SLabelDim{ text: "最薄弱部件 · 峰值 0 MPa", draw_text +: { font_size: 7.6 } }
                        btn_fea_upgrade_cnc := SChipBtn{
                            width: Fill
                            text: "⚡ 一键 CNC 金属强化高危件"
                            padding: Inset{left: 6, right: 6, top: 3.5, bottom: 3.5}
                            draw_bg +: { color: #x1d314a, color_hover: #x264264, border_color: #x4b8ef0 }
                            draw_text +: { color: #x8ec2ff }
                        }
                    }

                    btn_jump_tiny := SChipBtn{
                        width: Fill
                        text: "🔍 直达最小标准件 / 垫片"
                        padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                        draw_bg +: { color: #x1d2b24, color_hover: #x263a30, border_color: #x3c7656 }
                        draw_text +: { color: #x73e3a4 }
                    }
                }

                // === 2 ALLOCATE WORKBENCH PANEL (LD-20 6-Color Process Advisor + SLS/MJF) ===
                wb_allocate := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 5
                    visible: false

                    // 1. 4 Universal Business Inputs (Zero Product Hardcoding · 0 Locked Default)
                    SCard{
                        spacing: 4
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            SLabelDim{ text: "目标批量与工况" }
                            View{ width: Fill, height: 1 }
                            lbl_alloc_batch := SLabelBold{ text: "200 台", draw_text +: { color: #x6ce4a0 } }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 3
                            btn_batch_50 := SChipBtn{ width: Fill, text: "50 台" }
                            btn_batch_200 := SChipBtn{ width: Fill, text: "200 台" }
                            btn_batch_1000 := SChipBtn{ width: Fill, text: "1,000 台" }
                            btn_batch_5000 := SChipBtn{ width: Fill, text: "5,000 台" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            btn_adv_scenario := SChipBtn{ width: Fill, text: "工况：承重悬臂 ▾" }
                            btn_adv_surface := SChipBtn{ width: Fill, text: "外观：消费级 ▾" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            adv_budget := TextInput{
                                width: Fill, height: 23, empty_text: "预算 ¥/台"
                                padding: Inset{left: 5, right: 4, top: 3, bottom: 3}
                                draw_bg +: { color: #x191a1f, border_size: 1.0, border_color: #x343640, border_radius: 4.0 }
                                draw_text +: { color: #xe8ebf2, text_style: theme.font_regular{ font_size: 7.7 } }
                            }
                            adv_scale := TextInput{
                                width: Fill, height: 23, empty_text: "放量台数"
                                padding: Inset{left: 5, right: 4, top: 3, bottom: 3}
                                draw_bg +: { color: #x191a1f, border_size: 1.0, border_color: #x343640, border_radius: 4.0 }
                                draw_text +: { color: #xe8ebf2, text_style: theme.font_regular{ font_size: 7.7 } }
                            }
                            btn_adv_lock := SChipBtn{ text: "排除当前件" }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 6
                            lbl_alloc_budget := SLabelMuted{ text: "目标预算 ✓", draw_text +: { color: #x6ce4a0 } }
                            View{ width: Fill, height: 1 }
                            lbl_alloc_safety := SLabelMuted{ text: "锁定 0 件 · 零预约束", draw_text +: { color: #x7bc2ff } }
                        }
                    }

                    // 2. 6-Dim Coupled Process Score Matrix + Apply 6-Color Recommendation
                    SCard{
                        spacing: 4
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        draw_bg +: { color: #x1d252b, border_color: #x2e6c6c }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            SLabelBold{ text: "六维联合工艺评估", draw_text +: { color: #x64e8e6, font_size: 8.0 } }
                            View{ width: Fill, height: 1 }
                            lbl_adv_score := SLabelBold{ text: "综合 94 / 100 ★", draw_text +: { color: #x6ce4a0, font_size: 8.1 } }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            lbl_dim_0 := SLabelMuted{ width: Fill, text: "力学强度 94", draw_text +: { color: #x9be8bf, font_size: 7.4 } }
                            lbl_dim_1 := SLabelMuted{ width: Fill, text: "细节精度 92", draw_text +: { color: #x8ec8ff, font_size: 7.4 } }
                            lbl_dim_2 := SLabelMuted{ width: Fill, text: "装配兼容 95", draw_text +: { color: #x73e6e4, font_size: 7.4 } }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            lbl_dim_3 := SLabelMuted{ width: Fill, text: "全期成本 93", draw_text +: { color: #x9be8bf, font_size: 7.4 } }
                            lbl_dim_4 := SLabelMuted{ width: Fill, text: "交付速度 91", draw_text +: { color: #xf4c47a, font_size: 7.4 } }
                            lbl_dim_5 := SLabelMuted{ width: Fill, text: "防废品率 96", draw_text +: { color: #x9be8bf, font_size: 7.4 } }
                        }
                        btn_adv_apply_mix := SEmeraldBtn{
                            width: Fill
                            text: "★ 按约束计算并应用工艺"
                            padding: Inset{left: 8, right: 8, top: 4, bottom: 4}
                            draw_text +: { font_size: 7.9 }
                        }
                    }

                    SCard{
                        spacing: 2
                        padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                        lbl_adv_elim_hdr := SLabelBold{ text: "工艺约束", draw_text +: { font_size: 7.8 } }
                        lbl_adv_elim_0 := SLabelMuted{ text: "", draw_text +: { font_size: 7.2 } }
                        lbl_adv_elim_1 := SLabelMuted{ text: "", draw_text +: { font_size: 7.2 } }
                    }

                    // Strategy Switcher + 6-Color Cost Ledger Header
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 3
                        btn_strat_zero := SChipBtn{ width: Fill, text: "零开模" }
                        btn_strat_hybrid := SChipBtn{ width: Fill, text: "推荐组合" }
                        btn_strat_steel := SChipBtn{ width: Fill, text: "注塑优先" }
                    }

                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                        SLabelBold{ text: "制造单元 · 按成本排序", draw_text +: { font_size: 7.9 } }
                        View{ width: Fill, height: 1 }
                        lbl_alloc_parts_cnt := SLabelMuted{ text: "全机联动" }
                        lbl_alloc_top2 := SLabelMuted{ text: "", draw_text +: { color: #x73e3a4 } }
                    }

                    alloc_pages := View{
                        width:Fill height:Fit flow:Right align:Align{y:0.5} spacing:6 visible:false
                        alloc_prev := SChipBtn{text:"◀ 上页"}
                        View{width:Fill height:1}
                        alloc_number := SLabelMuted{text:"1 / 2"}
                        View{width:Fill height:1}
                        alloc_next := SChipBtn{text:"下页 ▶"}
                    }
                    // 6-Color Live Cost Ledger Rows (Mold / CNC / SLS [新] / FDM / SLA / Hardware)
                    alloc_card_0 := SOptionCard{
                        padding: Inset{left: 7, right: 7, top: 4, bottom: 4}
                        spacing: 1
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            alloc_name_0 := SAllocNameBtn{ text: "" }
                            btn_alloc_proc_0 := SChipBtn{ text: "注塑", padding: Inset{left: 5, right: 5, top: 1, bottom: 1} }
                            alloc_cost_0 := SLabelBold{ text: "¥0", draw_text +: { color: #x6ce4a0, font_size: 8.0 } }
                        }
                        alloc_sub_0 := SLabelMuted{ text: "", draw_text +: { font_size: 7.2 } }
                    }
                    alloc_card_1 := SOptionCard{
                        padding: Inset{left: 7, right: 7, top: 4, bottom: 4}
                        spacing: 1
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            alloc_name_1 := SAllocNameBtn{ text: "" }
                            btn_alloc_proc_1 := SChipBtn{ text: "CNC", padding: Inset{left: 5, right: 5, top: 1, bottom: 1} }
                            alloc_cost_1 := SLabelBold{ text: "¥0", draw_text +: { color: #x7bc2ff, font_size: 8.0 } }
                        }
                        alloc_sub_1 := SLabelMuted{ text: "", draw_text +: { font_size: 7.2 } }
                    }
                    alloc_card_2 := SOptionCard{
                        padding: Inset{left: 7, right: 7, top: 4, bottom: 4}
                        spacing: 1
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            alloc_name_2 := SAllocNameBtn{ text: "" }
                            btn_alloc_proc_2 := SChipBtn{ text: "SLS", padding: Inset{left: 5, right: 5, top: 1, bottom: 1} }
                            alloc_cost_2 := SLabelBold{ text: "¥0", draw_text +: { color: #x5ce8e6, font_size: 8.0 } }
                        }
                        alloc_sub_2 := SLabelMuted{ text: "", draw_text +: { font_size: 7.2 } }
                    }
                    alloc_card_3 := SOptionCard{
                        padding: Inset{left: 7, right: 7, top: 4, bottom: 4}
                        spacing: 1
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            alloc_name_3 := SAllocNameBtn{ text: "" }
                            btn_alloc_proc_3 := SChipBtn{ text: "FDM", padding: Inset{left: 5, right: 5, top: 1, bottom: 1} }
                            alloc_cost_3 := SLabelBold{ text: "¥0", draw_text +: { color: #xf0a04b, font_size: 8.0 } }
                        }
                        alloc_sub_3 := SLabelMuted{ text: "", draw_text +: { font_size: 7.2 } }
                    }
                    alloc_card_4 := SOptionCard{
                        padding: Inset{left: 7, right: 7, top: 4, bottom: 4}
                        spacing: 1
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            alloc_name_4 := SAllocNameBtn{ text: "" }
                            btn_alloc_proc_4 := SChipBtn{ text: "SLA", padding: Inset{left: 5, right: 5, top: 1, bottom: 1} }
                            alloc_cost_4 := SLabelBold{ text: "¥0", draw_text +: { color: #xb488f5, font_size: 8.0 } }
                        }
                        alloc_sub_4 := SLabelMuted{ text: "", draw_text +: { font_size: 7.2 } }
                    }
                    alloc_card_5 := SOptionCard{
                        padding: Inset{left: 7, right: 7, top: 4, bottom: 4}
                        spacing: 1
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            alloc_name_5 := SAllocNameBtn{ text: "" }
                            btn_alloc_proc_5 := SChipBtn{ text: "外购", padding: Inset{left: 5, right: 5, top: 1, bottom: 1} }
                            alloc_cost_5 := SLabelBold{ text: "¥0", draw_text +: { color: #xaab0be, font_size: 8.0 } }
                        }
                        alloc_sub_5 := SLabelMuted{ text: "", draw_text +: { font_size: 7.2 } }
                    }
                }

                // === 3 ADAPT WORKBENCH PANEL (v3.0: 4 Engineering Sub-Tabs + 5 Standalone Process Stages!) ===
                wb_adapt := View{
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

                    // 5-Process Independent Option Switcher (shown in ProcessSim sub-tab!)
                    adapt_proc_tabs := RoundedView{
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
                    lbl_process_unavailable := SLabelDim{
                        visible: false
                        width: Fill
                        padding: Inset{left: 3, right: 3}
                        text: ""
                        draw_text +: { color: #xc1b8a5 }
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
                            btn_mold_ma := SVariantBtn{ text: "M-A 保留侧孔 + 2 组侧滑块" }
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
                            lbl_clear_0 := SWrapMuted{ text: "" }
                            lbl_clear_1 := SWrapMuted{ text: "" }
                            lbl_clear_2 := SWrapMuted{ text: "" }
                            lbl_clear_3 := SWrapMuted{ text: "" }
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

                // === 4 SHIP WORKBENCH PANEL (LD-24: 8/8 Gate + 6 Factory Packs + Release Guard) ===
                wb_ship := ScrollYView{
                    width: Fill
                    height: Fill
                    flow: Down
                    spacing: 5
                    visible: false

                    SCard{
                        spacing: 3
                        padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                        draw_bg +: { color: #x1d2b23, border_color: #x3a7654 }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            lbl_ship_hdr := SLabelBold{ text: "等待交付校验", draw_text +: { color: #x73e3a4, font_size: 8.3 } }
                            View{ width: Fill, height: 1 }
                            lbl_ship_total_badge := SLabelMuted{ text: "待生成", draw_text +: { color: #x73e3a4 } }
                        }
                        lbl_ship_sub := SWrapMuted{ text: "点击下方任一工厂包即可在右侧实时预览该工艺代表零件的 ISO 2D 公差工程图。", draw_text +: { color: #xbce4cc, font_size: 7.4 } }
                        View{
                            width: Fill, height:Fit, flow:Right, spacing:3
                            gate_0 := SLabelMuted{ width:Fill, text:"", draw_text +: {font_size: 7.2} }
                            gate_1 := SLabelMuted{ width:Fill, text:"", draw_text +: {font_size: 7.2} }
                            gate_2 := SLabelMuted{ width:Fill, text:"", draw_text +: {font_size: 7.2} }
                            gate_3 := SLabelMuted{ width:Fill, text:"", draw_text +: {font_size: 7.2} }
                        }
                        View{
                            width: Fill, height:Fit, flow:Right, spacing:3
                            gate_4 := SLabelMuted{ width:Fill, text:"", draw_text +: {font_size: 7.2} }
                            gate_5 := SLabelMuted{ width:Fill, text:"", draw_text +: {font_size: 7.2} }
                            gate_6 := SLabelMuted{ width:Fill, text:"", draw_text +: {font_size: 7.2} }
                            gate_7 := SLabelMuted{ width:Fill, text:"", draw_text +: {font_size: 7.2} }
                        }
                        ship_detail := SWrapMuted{ text:"", draw_text +: {color:#xffbf75, font_size:7.4} }
                        lbl_ship_yield_cost := SLabelBold{ text: "等待装配结果", draw_text +: { color: #x8cc2ff, font_size: 7.8 } }
                    }

                    // 6 Factory-Direct Supplier Buckets (click to switch right live 2D Blueprint!)
                    View{
                        width: Fill
                        height: Fit
                        flow: Down
                        spacing: 3
                        SLabelBold{ text: "当前工艺与采购清单（点击查看图纸）", draw_text +: { font_size: 7.8 } }
                        ship_row_0 := SRowBtn{ text: "", padding: Inset{left: 8, right: 8, top: 3, bottom: 3} }
                        ship_row_1 := SRowBtn{ text: "", padding: Inset{left: 8, right: 8, top: 3, bottom: 3} }
                        ship_row_2 := SRowBtn{ text: "", padding: Inset{left: 8, right: 8, top: 3, bottom: 3} }
                        ship_row_3 := SRowBtn{ text: "", padding: Inset{left: 8, right: 8, top: 3, bottom: 3} }
                        ship_row_4 := SRowBtn{ text: "", padding: Inset{left: 8, right: 8, top: 3, bottom: 3} }
                        ship_row_5 := SRowBtn{ text: "", padding: Inset{left: 8, right: 8, top: 3, bottom: 3} }
                    }

                    // Hidden-compact verified deliverables detail
                    ship_deliv_card := SCard{
                        spacing: 2
                        padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                        lbl_ship_cat_0 := SWrapMuted{ text: "", draw_text +: { font_size: 7.3 } }
                        lbl_ship_cat_1 := SWrapMuted{ text: "", draw_text +: { font_size: 7.3 } }
                        lbl_ship_cat_2 := SWrapMuted{ text: "", draw_text +: { font_size: 7.3 } }
                        lbl_ship_cat_3 := SWrapMuted{ text: "", draw_text +: { font_size: 7.3 } }
                        lbl_ship_cat_4 := SWrapMuted{ text: "", draw_text +: { font_size: 7.3 } }
                        lbl_ship_cat_5 := SWrapMuted{ text: "", draw_text +: { font_size:7.3 } }
                        lbl_ship_cat_6 := SWrapMuted{ text: "", draw_text +: { font_size:7.3 } }
                        lbl_ship_export_detail := SWrapMuted{ text: "", draw_text +: { font_size: 7.1 } }
                    }

                    ship_robot_card := SCard{
                        spacing: 5
                        padding: Inset{left:8,right:8,top:7,bottom:7}
                        draw_bg +: {color:#x222733,border_color:#x3f5882}
                        lbl_ship_robot := SWrapMuted{text:"", draw_text +: {font_size:7.6,color:#xbcd4ff}}
                        View{
                            width: Fill,height:Fit,flow:Right,spacing:5
                            btn_ship_criteria := SBtn{width:Fill,text:"验收要求"}
                            btn_ship_robot := SBtn{width:Fill,text:"导出仿真 URDF"}
                        }
                    }
                    // Live 3D Printer Dispatch Queue Cockpit (P1-16 #3 Ack Status)
                    ship_printer_card := SCard{
                        spacing: 4
                        padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                        draw_bg +: { color: #x222733, border_color: #x3f5882 }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}
                            SLabelBold{ text: "3D 打印机任务队列", draw_text +: { color: #x8cc2ff, font_size: 8.0 } }
                            View{ width: Fill, height: 1 }
                            lbl_print_status := SLabelBold{ text: "待下发", draw_text +: { color: #x949ba8, font_size: 7.4 } }
                        }
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 3
                            btn_prn_bambu := SChipBtn{ width: Fill, text: "Bambu X1C" }
                            btn_prn_form4 := SChipBtn{ width: Fill, text: "Form 4" }
                            btn_prn_union := SChipBtn{ width: Fill, text: "联泰 SLA" }
                        }
                        lbl_print_detail := SWrapMuted{ text: "本地仿真与实体机回执严格区分显示。", draw_text +: { font_size: 7.2 } }
                        virtual_bar := View{
                            visible: false
                            width:Fill, height:Fit, flow:Right, spacing:4
                            btn_virtual_run := SBtn{width:Fill,text:"开始虚拟打印 · 20×"}
                            btn_virtual_pause := SBtn{width:Fill,text:"暂停"}
                            btn_virtual_end := SBtn{width:Fill,text:"快进至结束"}
                            btn_virtual_stop := SBtn{width:Fill,text:"停止"}
                        }
                        btn_ship_dispatch_print := SBtn{
                            width: Fill
                            text: "🖨️ 校验并下发打印队列"
                            padding: Inset{left: 8, right: 8, top: 4, bottom: 4}
                            draw_bg +: {
                                color: #x1d3352
                                color_hover: #x274570
                                border_color: #x4d8be6
                                border_radius: 4.0
                            }
                            draw_text +: { color: #xaad2ff, text_style: theme.font_bold{ font_size: 7.8 } }
                        }
                    }

                    View{ width: 1, height: 2 }
                    // P1-16 #7 Explicit sign-off gate before full production release!
                    btn_ship_commit_all := SBtn{
                        width: Fill
                        text: "确认全部零件工艺 · 仍需独立校验"
                        padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                        draw_bg +: { color: #x25324a, color_hover: #x304261, border_color: #x4d8be6, border_radius: 4.5 }
                        draw_text +: { color: #x9ecbff, text_style: theme.font_bold{ font_size: 7.9 } }
                    }
                    btn_ship_export := SEmeraldBtn{ width: Fill, text: "✓ 一键导出交付包" }
                }
            }

            // --------------------------------------------------------
            // CENTER PANE: Pure Unobstructed Metal 3D Stage + Docked TCO Cockpit (2 Allocate) + ReviewStrip
            // --------------------------------------------------------
            stage_col := View{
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
                                btn_mv_1 := SScrubSeg{}
                                btn_mv_2 := SScrubSeg{}
                                btn_mv_3 := SScrubSeg{}
                                btn_mv_4 := SScrubSeg{}
                                btn_mv_5 := SScrubSeg{}
                                btn_mv_6 := SScrubSeg{}
                                btn_mv_7 := SScrubSeg{}
                                btn_mv_8 := SScrubSeg{}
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

            // --------------------------------------------------------
            // RIGHT PANE: 100% PURE Collapsible Octos Multi-Turn Chat (up to 336px)
            // ZERO statically pinned tables, ZERO 2x2 option cards, ZERO delivery grids!
            // --------------------------------------------------------
            ai_dock := RoundedView{
                width: 336
                height: Fill
                flow: Down
                padding: Inset{left: 11, right: 11, top: 9, bottom: 9}
                spacing: 7
                draw_bg +: {
                    color: #x26272c
                    border_size: 1.0
                    border_color: #x373944
                    border_radius: 0.0
                }

                // Pure Octos Header
                View{
                    width: Fill
                    height: 26
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 6

                    connection_dot := SDot{ width: 7, height: 7, draw_bg +: { color: #x50c885, border_radius: 3.5 } }
                    octos_title := SLabelBold{ text: "Octos", draw_text +: { font_size: 9.4 } }

                    mcp_badge_wrap := RoundedView{
                        width: Fit, height: Fit, padding: Inset{left: 7, right: 7, top: 2, bottom: 2}
                        draw_bg +: { color: #x1d2b24, border_size: 1.0, border_color: #x3c7656, border_radius: 9.0 }
                        lbl_mcp_badge := SLabel{ text: "实时协同", draw_text +: { color: #x73e3a4, font_size: 7.4 } }
                    }

                    View{ width: Fill, height: 1 }

                    btn_ai_follow := SChipBtn{
                        text: "Follow"
                        draw_bg +: { color: #x233149, border_color: #x4b85e6 }
                        draw_text +: { color: #x8ebbff }
                    }
                    btn_ai_clear := SChipBtn{ text: "+", padding: Inset{left: 6, right: 6, top: 2, bottom: 2} }
                }

                // Long engineering replies scroll with the conversation. Action buttons
                // and the composer remain reachable even when a reply spans many lines.
                conversation_scroll := ScrollYView{
                    width: Fill height: Fill
                    flow: Down spacing: 7
                    padding: Inset{right: 9}
                    receipt_0 := SReceiptPill{
                        visible: false
                        lbl_receipt_0 := SWrap{ text: "", draw_text +: { color: #x74eba6, font_size: 7.9 } }
                    }
                    receipt_1 := SReceiptPill{
                        visible: false
                        lbl_receipt_1 := SWrap{ text: "", draw_text +: { color: #x74eba6, font_size: 7.9 } }
                    }

                    opt_review := View{
                        visible: false width: Fill height: Fit
                        flow: Down
                        lbl_opt_review := SWrap{text:""}
                    }
                    chat_history := View{
                        width: Fill
                        height: Fit
                        flow: Down
                        spacing: 7

                        chat_bubble_0 := SChatBubble{
                            chat_who_0 := SLabelMuted{ text: "Octos" }
                            chat_txt_0 := SWrap{ text: "" }
                        }
                        chat_bubble_1 := SChatBubble{
                            chat_who_1 := SLabelMuted{ text: "你" }
                            chat_txt_1 := SWrap{ text: "" }
                        }
                        chat_bubble_2 := SChatBubble{
                            chat_who_2 := SLabelMuted{ text: "Octos" }
                            chat_txt_2 := SWrap{ text: "" }
                        }
                        chat_bubble_3 := SChatBubble{
                            chat_who_3 := SLabelMuted{ text: "你" }
                            chat_txt_3 := SWrap{ text: "" }
                        }
                        chat_bubble_4 := SChatBubble{
                            chat_who_4 := SLabelMuted{ text: "Octos" }
                            chat_txt_4 := SWrap{ text: "" }
                        }
                    }
                }

                opt_review_buttons := View{
                    visible: false width: Fill height: Fit flow: Right spacing: 5
                    btn_decline_plan := SChipBtn{text:"返回"}
                    btn_accept_plan := SChipBtn{text:"应用修改"}
                }

                // v2.4 Conditional Octos Autonomous 3-Plan Optimizer Cards (hidden until optimizer runs!)
                opt_plans_card := RoundedView{
                    width: Fill
                    height: Fit
                    visible: false
                    flow: Down
                    padding: Inset{left: 8, right: 8, top: 6, bottom: 6}
                    spacing: 4
                    draw_bg +: {
                        color: #x1d2633
                        border_size: 1.0
                        border_color: #x3c6da8
                        border_radius: 5.0
                    }
                    lbl_opt_plans_hdr := SLabelBold{
                        text: "✦ AI 自主寻优 · 查看差异后确认"
                        draw_text +: { color: #x8cc2ff, font_size: 7.9 }
                    }
                    btn_opt_plan_0 := SVariantBtn{ text: "应用方案 A", padding: Inset{left: 8, right: 8, top: 4, bottom: 4} }
                    btn_opt_plan_1 := SVariantBtn{ text: "应用方案 B ★", padding: Inset{left: 8, right: 8, top: 4, bottom: 4} }
                    btn_opt_plan_2 := SVariantBtn{ text: "应用方案 C", padding: Inset{left: 8, right: 8, top: 4, bottom: 4} }
                }

                proposal_panel := SCard{
                    visible: false
                    width: Fill, height: Fit, flow: Down, spacing: 5
                    SLabelBold{ text: "待确认 · 变更预览" }
                    proposal_detail := SWrap{ text: "" }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 8
                        btn_reject_proposal := SBtn{ text: "放弃" }
                        btn_accept_proposal := SEmeraldBtn{ text: "确认应用" }
                    }
                }
                // 3 Context-Aware Quick-Action Chips
                View{
                    width: Fill
                    height: Fit
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 5
                    btn_chip_0 := SChipBtn{ text: "拉到 1,000 台" }
                    btn_chip_1 := SChipBtn{ text: "演练注塑倒模" }
                    btn_chip_2 := SChipBtn{ text: "五轴 CNC 切削" }
                }

                // Pure Composer Input + Send Button
                View{
                    width: Fill
                    height: 34
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 5

                    ai_input := TextInputFlat{
                        width: Fill
                        height: 30
                        empty_text: "发指令调批量、换工艺或演练倒模/五轴/SLA..."
                    }
                    btn_ai_send := SEmeraldBtn{
                        text: "↑"
                        padding: Inset{left: 11, right: 11, top: 5, bottom: 5}
                    }
                }
            }
        }
        }

        // ============================================================
        // P1-16 #1 UNSAVED CLOSE / SWITCH GUARD MODAL (Save-Failure Safe!)
        // ============================================================
        study_modal := RoundedView{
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

        document_modal := RoundedView{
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
                    doc_f0 := SRowBtn{text:""}
                    doc_f1 := SRowBtn{text:""}
                    doc_f2 := SRowBtn{text:""}
                    doc_f3 := SRowBtn{text:""}
                    doc_f4 := SRowBtn{text:""}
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
        stl_units_modal := RoundedView{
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

        close_guard_modal := RoundedView{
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
    }
}
