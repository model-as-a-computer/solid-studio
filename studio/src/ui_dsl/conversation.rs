use makepad_widgets::*;

macro_rules! studio_conversation_panel {
    (
        bubble: [$($bubble:ident),+]
        sender: [$($sender:ident),+]
        message: [$($message:ident),+]
    ) => {
        type IdPath = &'static [LiveId];
        pub(crate) const MESSAGES: &[(IdPath, IdPath, IdPath)] = &[
            $((ids!($bubble), ids!($sender), ids!($message))),+
        ];

        script_mod! {
            use mod.prelude.fab.*
            use mod.widgets.*

            mod.widgets.SolidConversation = RoundedView{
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

                        $(
                            $bubble := SChatBubble{
                                $sender := SLabelMuted{ text: "" }
                                $message := SWrap{ text: "" }
                            }
                        )+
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
    };
}

studio_conversation_panel! {
    bubble: [chat_bubble_0, chat_bubble_1, chat_bubble_2, chat_bubble_3, chat_bubble_4]
    sender: [chat_who_0, chat_who_1, chat_who_2, chat_who_3, chat_who_4]
    message: [chat_txt_0, chat_txt_1, chat_txt_2, chat_txt_3, chat_txt_4]
}
