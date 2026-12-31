use makepad_widgets::*;

macro_rules! studio_conversation_panel {
    (
        bubble: [$($bubble:ident),+]
        sender: [$($sender:ident),+]
        copy: [$($copy:ident),+]
        message: [$($message:ident),+]
    ) => {
        type IdPath = &'static [LiveId];
        pub(crate) const MESSAGES: &[(IdPath, IdPath, IdPath, IdPath)] = &[
            $((ids!($bubble), ids!($sender), ids!($copy), ids!($message))),+
        ];

        script_mod! {
            use mod.prelude.fab.*
            use mod.widgets.*

            mod.widgets.SChatMarkdown = mod.widgets.Markdown{
                width: Fill
                height: Fit
                selectable: true
                padding: Inset{left: 0, right: 0, top: 1, bottom: 1}
                font_size: 8.2
                font_color: #xdce1ec
                paragraph_spacing: 6
                pre_code_spacing: 4
                heading_base_scale: 1.24
                heading_margin: Inset{top: 0.45, bottom: 0.12}
                paragraph_margin: Inset{top: 0.22, bottom: 0.22}
                inline_code_padding: Inset{left: 3, right: 3, top: 1, bottom: 1}
                inline_code_margin: Inset{left: 1, right: 1, top: 0, bottom: 0}
                draw_text +: {
                    color: #xdce1ec
                }
                text_style_normal: theme.font_regular{ font_size: 8.2 }
                text_style_italic: theme.font_italic{ font_size: 8.2 }
                text_style_bold: theme.font_bold{ font_size: 8.2 }
                text_style_bold_italic: theme.font_bold_italic{ font_size: 8.2 }
                text_style_fixed: theme.font_code{ font_size: 7.7 }
                code_layout: Layout{
                    flow: Flow.Right{wrap: true}
                    padding: Inset{left: 7, right: 7, top: 5, bottom: 5}
                }
                quote_layout: Layout{
                    flow: Flow.Right{wrap: true}
                    padding: Inset{left: 8, right: 6, top: 4, bottom: 4}
                }
                list_item_layout: Layout{
                    flow: Flow.Right{wrap: true}
                    padding: Inset{left: 2, right: 0, top: 1, bottom: 1}
                }
                table_cell_layout: Layout{
                    flow: Flow.Right{wrap: true}
                    padding: Inset{left: 5, right: 5, top: 3, bottom: 3}
                }
                draw_block +: {
                    line_color: #x7ba8e8
                    sep_color: #x3a3e4c
                    quote_bg_color: #x1d222c
                    quote_fg_color: #xc8d0e0
                    code_color: #x181a21
                    selection_color: #x2c4870
                    table_header_bg_color: #x232a38
                    table_border_color: #x3c4152
                }
            }

            mod.widgets.SolidConversation = RoundedView{
                width: 336
                height: Fill
                flow: Down
                padding: Inset{left: 11, right: 11, top: 9, bottom: 9}
                spacing: 6
                draw_bg +: {
                    color: #x26272c
                    border_size: 1.0
                    border_color: #x373944
                    border_radius: 0.0
                }

                // Multi-Agent Assistant Header (Codex / AGY / Octos)
                View{
                    width: Fill
                    height: 26
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 4

                    connection_dot := SDot{ width: 7, height: 7, draw_bg +: { color: #x50c885, border_radius: 3.5 } }
                    btn_agent_setup := SChipBtn{
                        text: "⚙ Codex ▾"
                        padding: Inset{left: 7, right: 7, top: 2, bottom: 2}
                        draw_bg +: {
                            color: #x242b38
                            color_hover: #x2f394c
                            border_color: #x4c6896
                            border_radius: 5.0
                        }
                        draw_text +: { color: #xe8f0ff, font_size: 8.2 }
                    }

                    mcp_badge_wrap := RoundedView{
                        width: Fit, height: Fit, padding: Inset{left: 5, right: 5, top: 2, bottom: 2}
                        draw_bg +: { color: #x1d2b24, border_size: 1.0, border_color: #x3c7656, border_radius: 9.0 }
                        lbl_mcp_badge := SLabel{ text: "就绪", draw_text +: { color: #x73e3a4, font_size: 7.2 } }
                    }

                    View{ width: Fill, height: 1 }

                    btn_codex_mode := SChipBtn{
                        text: "仅控界面"
                        padding: Inset{left: 5, right: 5, top: 2, bottom: 2}
                        draw_bg +: { color: #x222a36, border_color: #x3e5576 }
                        draw_text +: { color: #x9cc2f5, font_size: 7.3 }
                    }
                    btn_ai_follow := SChipBtn{
                        text: "Follow"
                        padding: Inset{left: 5, right: 5, top: 2, bottom: 2}
                        draw_bg +: { color: #x233149, border_color: #x4b85e6 }
                        draw_text +: { color: #x8ebbff, font_size: 7.3 }
                    }
                    btn_ai_clear := SChipBtn{ text: "+", padding: Inset{left: 5, right: 5, top: 2, bottom: 2} }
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

                        $(
                            $bubble := SChatBubble{
                                View{
                                    width: Fill
                                    height: Fit
                                    flow: Right
                                    align: Align{y: 0.5}
                                    spacing: 4
                                    $sender := SLabelMuted{ text: "" }
                                    View{ width: Fill, height: 1 }
                                    $copy := SChipBtn{
                                        text: "❐"
                                        padding: Inset{left: 5, right: 5, top: 1, bottom: 1}
                                        draw_bg +: {
                                            color: #x232630
                                            color_hover: #x33394a
                                            border_color: #x353948
                                            border_radius: 3.0
                                        }
                                        draw_text +: {
                                            color: #x94a0b8
                                            color_hover: #xf4f7ff
                                            font_size: 7.6
                                        }
                                    }
                                }
                                $message := SChatMarkdown{ body: "" }
                            }
                        )+
                    }
                }

                opt_review_buttons := View{
                    visible: false width: Fill height: Fit flow: Right spacing: 5
                    btn_decline_plan := SChipBtn{text:"返回"}
                    btn_accept_plan := SChipBtn{text:"应用修改"}
                }

                // Conditional Autonomous 3-Plan Optimizer Cards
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

                // Interactive Agent Command / Patch Approval Card (bounded scroll so buttons NEVER clip)
                codex_approval_panel := SCard{
                    visible: false
                    width: Fill, height: Fit, flow: Down, spacing: 6
                    draw_bg +: { color: #x2c2219, border_color: #x9c6d33, border_radius: 6.0 }
                    lbl_codex_approval_title := SLabelBold{
                        width: Fill
                        text: "请求执行权限"
                        draw_text +: { color: #xffcf86, font_size: 8.2 }
                    }
                    RoundedView{
                        width: Fill
                        height: 108
                        padding: Inset{left: 6, right: 6, top: 4, bottom: 4}
                        draw_bg +: { color: #x1d1712, border_size: 1.0, border_color: #x5c4223, border_radius: 4.0 }
                        ScrollYView{
                            width: Fill
                            height: Fill
                            lbl_codex_approval_detail := SWrap{
                                text: ""
                                draw_text +: { color: #xe8dfd2, font_size: 7.7 }
                            }
                        }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 6
                        btn_codex_deny := SBtn{ text: "拒绝" }
                        View{ width: Fill, height: 1 }
                        btn_codex_approve_all := SChipBtn{
                            visible: false
                            text: "全部允许"
                            draw_bg +: { color: #x1c3326, border_color: #x3c8259 }
                            draw_text +: { color: #x83e8ae, font_size: 7.7 }
                        }
                        btn_codex_approve := SEmeraldBtn{ text: "允许本次" }
                    }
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

                // Screen Region Selection Attachments Bar (visible when 1+ regions pinned)
                screen_picks_bar := RoundedView{
                    visible: false
                    width: Fill
                    height: Fit
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 6
                    padding: Inset{left: 8, right: 6, top: 4, bottom: 4}
                    draw_bg +: {
                        color: #x172936
                        border_size: 1.0
                        border_color: #x3895bd
                        border_radius: 6.0
                    }
                    lbl_screen_picks := SWrap{
                        width: Fill
                        text: ""
                        draw_text +: { color: #x88e0ff, font_size: 7.7 }
                    }
                    btn_clear_picks := SChipBtn{
                        text: "清空"
                        padding: Inset{left: 5, right: 5, top: 2, bottom: 2}
                    }
                }

                // Screen-Awareness Toolbar (Screen Picker + Auto Screen Sync)
                View{
                    width: Fill
                    height: Fit
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 5

                    btn_ai_pick := SChipBtn{
                        text: "⌖ 选区提问"
                        padding: Inset{left: 7, right: 7, top: 3, bottom: 3}
                        draw_bg +: { color: #x19303d, border_color: #x399ec9 }
                        draw_text +: { color: #x88e2ff, font_size: 7.6 }
                    }
                    btn_ai_screen := SChipBtn{
                        text: "👁 读屏 ✓"
                        padding: Inset{left: 7, right: 7, top: 3, bottom: 3}
                        draw_bg +: { color: #x1c2e24, border_color: #x3d7d57 }
                        draw_text +: { color: #x7de8a8, font_size: 7.6 }
                    }
                    View{ width: Fill, height: 1 }
                    lbl_codex_thread := SLabelMuted{
                        text: "新会话"
                        draw_text +: { font_size: 7.2 }
                    }
                }

                // Live Agent Streaming / Tool Activity Bar (docked directly above composer)
                codex_activity_bar := RoundedView{
                    visible: false
                    width: Fill
                    height: Fit
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 6
                    padding: Inset{left: 8, right: 6, top: 4, bottom: 4}
                    draw_bg +: {
                        color: #x1a2636
                        border_size: 1.0
                        border_color: #x38669c
                        border_radius: 6.0
                    }
                    lbl_codex_activity := SLabel{
                        width: Fill
                        text: "思考中…"
                        draw_text +: { color: #x8ec8ff, font_size: 7.8 }
                    }
                    btn_ai_stop := SChipBtn{
                        text: "■ 停止"
                        padding: Inset{left: 6, right: 6, top: 2, bottom: 2}
                        draw_bg +: { color: #x382024, border_color: #x8f3f4a }
                        draw_text +: { color: #xffa8b2, font_size: 7.4 }
                    }
                }

                // Composer Input + Send Button
                View{
                    width: Fill
                    height: 34
                    flow: Right
                    align: Align{y: 0.5}
                    spacing: 5

                    ai_input := TextInputFlat{
                        width: Fill
                        height: 30
                        empty_text: "问当前助手、报 UX 问题，或发工艺指令…"
                    }
                    btn_ai_send := SEmeraldBtn{
                        text: "↑"
                        padding: Inset{left: 11, right: 11, top: 5, bottom: 5}
                    }
                }
            }
        }
    };
}

studio_conversation_panel! {
    bubble: [
        chat_bubble_0, chat_bubble_1, chat_bubble_2, chat_bubble_3, chat_bubble_4,
        chat_bubble_5, chat_bubble_6, chat_bubble_7, chat_bubble_8, chat_bubble_9
    ]
    sender: [
        chat_who_0, chat_who_1, chat_who_2, chat_who_3, chat_who_4,
        chat_who_5, chat_who_6, chat_who_7, chat_who_8, chat_who_9
    ]
    copy: [
        chat_copy_0, chat_copy_1, chat_copy_2, chat_copy_3, chat_copy_4,
        chat_copy_5, chat_copy_6, chat_copy_7, chat_copy_8, chat_copy_9
    ]
    message: [
        chat_txt_0, chat_txt_1, chat_txt_2, chat_txt_3, chat_txt_4,
        chat_txt_5, chat_txt_6, chat_txt_7, chat_txt_8, chat_txt_9
    ]
}
