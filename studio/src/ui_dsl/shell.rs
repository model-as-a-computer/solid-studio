use makepad_widgets::*;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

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

            top_bar := RoundedView{
                width: Fill
                height: 40
                flow: Right
                align: Align{y: 0.5}
                padding: Inset{left: 10, right: 10}
                spacing: 5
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

                btn_quote := SBtn{
                    visible:false, text:"工艺报价"
                    padding: Inset{left:7,right:7,top:3,bottom:3}
                    draw_bg +: { color:#x1c322f, color_hover:#x26483d, border_color:#x416f61, border_radius:4.0 }
                    draw_text +: { color:#x8ce7ba, text_style:theme.font_bold{font_size:8.3} }
                }
                btn_left_toggle := SBtn{
                    text: "◧ 工作台"
                    padding: Inset{left: 8, right: 8, top: 3, bottom: 3}
                    draw_bg +: { color: #x25324a, border_color: #x4b85e6, border_radius: 4.0 }
                    draw_text +: { color: #x8ebbff, text_style: theme.font_regular{ font_size: 8.0 } }
                }

                btn_ai_toggle := SBtn{
                    text: "✦ Codex"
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

            hub_screen := SolidHub{}
            workspace_screen := View{
                width: Fill
                height: Fill
                flow: Right
                spacing: 0
                visible: false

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

                    imp_tabs := SolidIntakeTabs{}
                    imp_intake := SolidGoals{}
                    imp_paint := SolidZones{}
                    wb_import := SolidParts{}
                    wb_allocate := SolidAllocation{}
                    wb_adapt := SolidEngineering{}
                    wb_ship := SolidShipping{}
                }
                stage_col := SolidStage{}
                ai_dock_splitter := DockSplitter{}
                ai_dock := SolidConversation{}
            }
        }

        quote_modal := SolidQuote{}
        study_modal := SolidStudy{}
        document_modal := SolidDocument{}
        agent_setup_modal := SolidAgentSetup{}
        stl_units_modal := SolidUnits{}
        close_guard_modal := SolidCloseGuard{}
        screen_picker_overlay := ScreenPickerOverlay{}
    }
}
