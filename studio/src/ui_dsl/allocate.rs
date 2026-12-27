use makepad_widgets::*;

macro_rules! studio_allocate_panel {
    (
        card: [$($card:ident),+]
        name: [$($name:ident),+]
        process: [$($process:ident),+]
        price: [$($price:ident),+]
        subtitle: [$($subtitle:ident),+]
    ) => {
        type IdPath = &'static [LiveId];
        pub(crate) const CARDS: &[(IdPath, IdPath, IdPath, IdPath, IdPath)] = &[
            $((ids!($card), ids!($name), ids!($process), ids!($price), ids!($subtitle))),+
        ];
        pub(crate) const NAME: &[&[LiveId]] = &[$(ids!($name)),+];
        pub(crate) const PROCESS: &[&[LiveId]] = &[$(ids!($process)),+];

        script_mod! {
            use mod.prelude.fab.*
            use mod.widgets.*

            mod.widgets.SolidAllocation = ScrollYView{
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
                // Each row takes its color from the assigned process.
                $(
                    $card := SOptionCard{
                        padding: Inset{left: 7, right: 7, top: 4, bottom: 4}
                        spacing: 1
                        View{
                            width: Fill, height: Fit, flow: Right, align: Align{y: 0.5}, spacing: 4
                            $name := SAllocNameBtn{ text: "" }
                            $process := SChipBtn{ text: "", padding: Inset{left: 5, right: 5, top: 1, bottom: 1} }
                            $price := SLabelBold{ text: "¥0", draw_text +: { color: #x6ce4a0, font_size: 8.0 } }
                        }
                        $subtitle := SLabelMuted{ text: "", draw_text +: { font_size: 7.2 } }
                    }
                )+
            }
        }
    };
}

studio_allocate_panel! {
    card: [alloc_card_0, alloc_card_1, alloc_card_2, alloc_card_3, alloc_card_4, alloc_card_5]
    name: [alloc_name_0, alloc_name_1, alloc_name_2, alloc_name_3, alloc_name_4, alloc_name_5]
    process: [btn_alloc_proc_0, btn_alloc_proc_1, btn_alloc_proc_2, btn_alloc_proc_3, btn_alloc_proc_4, btn_alloc_proc_5]
    price: [alloc_cost_0, alloc_cost_1, alloc_cost_2, alloc_cost_3, alloc_cost_4, alloc_cost_5]
    subtitle: [alloc_sub_0, alloc_sub_1, alloc_sub_2, alloc_sub_3, alloc_sub_4, alloc_sub_5]
}
