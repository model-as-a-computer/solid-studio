use makepad_widgets::*;

macro_rules! studio_ship_panel {
    (
        left: [$($left:ident),+]
        right: [$($right:ident),+]
        rows: [$($rows:ident),+]
        categories: [$($categories:ident),+]
    ) => {
        pub(crate) const GATES: &[&[LiveId]] = &[$(ids!($left)),+, $(ids!($right)),+];
        pub(crate) const ROWS: &[&[LiveId]] = &[$(ids!($rows)),+];
        pub(crate) const CATEGORIES: &[&[LiveId]] = &[$(ids!($categories)),+];

        script_mod! {
            use mod.prelude.fab.*
            use mod.widgets.*

            mod.widgets.SolidShipping = ScrollYView{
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
                        $( $left := SLabelMuted{ width:Fill, text:"", draw_text +: {font_size: 7.2} } )+
                    }
                    View{
                        width: Fill, height:Fit, flow:Right, spacing:3
                        $( $right := SLabelMuted{ width:Fill, text:"", draw_text +: {font_size: 7.2} } )+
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
                    $( $rows := SRowBtn{ text: "", padding: Inset{left: 8, right: 8, top: 3, bottom: 3} } )+
                }

                // Hidden-compact verified deliverables detail
                ship_deliv_card := SCard{
                    spacing: 2
                    padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                    $( $categories := SWrapMuted{ text: "", draw_text +: { font_size: 7.3 } } )+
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
    };
}

studio_ship_panel! {
    left: [gate_0, gate_1, gate_2, gate_3]
    right: [gate_4, gate_5, gate_6, gate_7]
    rows: [ship_row_0, ship_row_1, ship_row_2, ship_row_3, ship_row_4, ship_row_5]
    categories: [lbl_ship_cat_0, lbl_ship_cat_1, lbl_ship_cat_2, lbl_ship_cat_3, lbl_ship_cat_4, lbl_ship_cat_5, lbl_ship_cat_6]
}
