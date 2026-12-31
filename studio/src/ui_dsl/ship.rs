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

                // Phase 5: Interactive 2D GD&T + Section A-A Drawing Exporter (PDF + DXF)
                ship_gdt_card := SCard{
                    spacing: 4
                    padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                    draw_bg +: { color: #x1c2530, border_color: #x3c6da8 }
                    SLabelBold{ text: "2D 工程图 · 三视图 + 剖视图 A-A + GD&T", draw_text +: { color: #x8cc8ff, font_size: 7.9 } }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 3
                        btn_gdt_ra16 := SChipBtn{ width: Fill, text: "Ra 1.6" }
                        btn_gdt_ra32 := SChipBtn{ width: Fill, text: "Ra 3.2" }
                        btn_gdt_ra63 := SChipBtn{ width: Fill, text: "Ra 6.3" }
                        btn_gdt_sec_x := SChipBtn{ text: "剖X" }
                        btn_gdt_sec_y := SChipBtn{ text: "剖Y" }
                        btn_gdt_sec_z := SChipBtn{ text: "剖Z" }
                    }
                    btn_ship_export_gdt := SChipBtn{
                        width: Fill
                        text: "📐 导出三视图+剖视+GD&T (A3 PDF + DXF)"
                    }
                    lbl_ship_gdt_summary := SWrapMuted{
                        visible: false
                        text: ""
                        draw_text +: { color: #x9fcaf7, font_size: 7.2 }
                    }
                }

                // Phase 5: Full-Format CAD Interop & One-Click Complete Factory Variant Pack
                ship_interop_card := SCard{
                    spacing: 4
                    padding: Inset{left: 8, right: 8, top: 5, bottom: 5}
                    draw_bg +: { color: #x1b2724, border_color: #x337660 }
                    SLabelBold{ text: "全格式 CAD 互操作与工厂变体包", draw_text +: { color: #x73e3a4, font_size: 7.9 } }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 3
                        btn_exp_glb := SChipBtn{ width: Fill, text: "GLB 整机" }
                        btn_exp_obj := SChipBtn{ width: Fill, text: "OBJ 整机" }
                        btn_exp_igs := SChipBtn{ width: Fill, text: "IGES" }
                        btn_exp_step := SChipBtn{ width: Fill, text: "STEP" }
                    }
                    btn_exp_factory_pack := SChipBtn{
                        width: Fill
                        text: "📦 打包完整工厂包 (URDF+STEP+GD&T+DXF+NC+3MF)"
                        draw_bg +: { color: #x193125, color_hover: #x224433, border_color: #x3b8c60 }
                        draw_text +: { color: #x73e3a4 }
                    }
                    lbl_ship_interop_summary := SWrapMuted{
                        visible: false
                        text: ""
                        draw_text +: { color: #x98dcc3, font_size: 7.2 }
                    }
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

                    // Phase 5: Real Direct LAN / HTTP 3D Printer Link (Klipper / OctoPrint / Bambu LAN)
                    SLabelBold{ text: "局域网实机直连 (Klipper / OctoPrint / Bambu LAN)", draw_text +: { color: #x9ecbff, font_size: 7.5 } }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 3
                        btn_lan_klipper := SChipBtn{ width: Fill, text: "Klipper" }
                        btn_lan_octo := SChipBtn{ width: Fill, text: "OctoPrint" }
                        btn_lan_bambu := SChipBtn{ width: Fill, text: "Bambu LAN" }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 3
                        lan_printer_host := TextInputFlat{ width: Fill, height: 24, empty_text: "IP:端口 (如 192.168.1.50:7125)" }
                        lan_printer_key := TextInputFlat{ width: 92, height: 24, empty_text: "Key/Access" }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 4
                        btn_lan_probe := SChipBtn{ width: Fill, text: "🔗 测试连接" }
                        btn_lan_send := SChipBtn{ width: Fill, text: "🚀 直连发送打印机" }
                    }
                    View{
                        width: Fill, height: Fit, flow: Right, spacing: 3
                        btn_lan_telemetry := SChipBtn{ width: Fill, text: "📡 实时遥测", padding: Inset{left: 3, right: 3, top: 2.5, bottom: 2.5} }
                        btn_lan_pause := SChipBtn{ text: "⏸", padding: Inset{left: 5, right: 5, top: 2.5, bottom: 2.5} }
                        btn_lan_resume := SChipBtn{ text: "▶", padding: Inset{left: 5, right: 5, top: 2.5, bottom: 2.5} }
                        btn_lan_cancel := SChipBtn{ text: "■", padding: Inset{left: 5, right: 5, top: 2.5, bottom: 2.5} }
                    }
                    lbl_lan_status := SWrapMuted{
                        text: "未连接（支持局域网实机状态查询与 .gcode/.3mf 直传）"
                        draw_text +: { color: #xb2c8e8, font_size: 7.1 }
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
    rows: [ship_row_0, ship_row_1, ship_row_2, ship_row_3, ship_row_4, ship_row_5, ship_row_6, ship_row_7]
    categories: [lbl_ship_cat_0, lbl_ship_cat_1, lbl_ship_cat_2, lbl_ship_cat_3, lbl_ship_cat_4, lbl_ship_cat_5, lbl_ship_cat_6]
}
