//! Read-only per-member quotation. Reuse each row's IDs in the controller.
use makepad_widgets::*;

macro_rules! studio_quote_panel {
    (
        row: [$($row:ident),+]
        process: [$($process:ident),+]
        unit: [$($unit:ident),+]
        lot: [$($lot:ident),+]
        tool: [$($tool:ident),+]
        delta: [$($delta:ident),+]
        status: [$($status:ident),+]
    ) => {
        pub(crate) const ROWS: &[ [&[LiveId];7] ] = &[
            $([ids!($row),ids!($process),ids!($unit),ids!($lot),ids!($tool),ids!($delta),ids!($status)]),+
        ];

        script_mod!{
            use mod.prelude.fab.*
            use mod.widgets.*

            let QName = View{width:88,height:Fit,flow:Right,align:Align{y:0.5}}
            let QMoney = View{width:110,height:Fit,flow:Right,align:Align{x:1.,y:0.5}}
            let QTotal = QMoney{width:134}
            let QFlag = View{width:Fill,height:Fit,flow:Right,align:Align{x:1.,y:0.5}}
            let QCell = SLabel{draw_text +:{font_size:9.7}}
            let QCaption = SLabelDim{draw_text +:{font_size:8.8,color:#xb5bfd0}}
            let QLine = RoundedView{
                height:39,width:Fill,flow:Right,spacing:6
                padding:Inset{left:12,right:12}
                align:Align{y:0.5}
                draw_bg +:{color:#x252932,border_size:1.,border_color:#x333844,border_radius:5.}
            }

            mod.widgets.SolidQuote = RoundedView{
                width:Fill,height:Fill,visible:false,align:Align{x:0.5,y:0.5}
                draw_bg +:{color:#x080b12c8,border_size:0.,border_radius:0.}
                quote_panel := RoundedView{
                    width:752,height:Fit,flow:Down,spacing:10,padding:18
                    draw_bg +:{color:#x1c1f26,border_size:1.,border_color:#x485462,border_radius:10.}
                    View{
                        width:Fill,height:Fit,flow:Right,align:Align{y:0.5},spacing:12
                        SLabelBold{text:"工艺报价" draw_text +:{font_size:13.}}
                        lbl_quote_basis := SLabel{text:"" draw_text +:{font_size:9.2,color:#x8ce7ba}}
                        View{width:Fill,height:1}
                        SLabelDim{text:"人民币  CNY    ·    参考估算"}
                        quote_close := SBtn{text:"关闭   Esc"}
                    }
                    SCard{
                        width:Fill,spacing:6,padding:10
                        draw_bg +:{color:#x15181f,border_color:#x303540}
                        View{
                            width:Fill,height:Fit,flow:Right,align:Align{y:0.5},spacing:8
                            quote_prev := SBtn{text:"‹  上一件"}
                            lbl_quote_title := SLabelBold{width:Fill,text:"" draw_text +:{font_size:10.1}}
                            lbl_quote_size := SLabelDim{text:""}
                            quote_next := SBtn{text:"下一件  ›"}
                        }
                        View{
                            width:Fill,height:Fit,flow:Right,align:Align{y:0.5},spacing:7
                            SLabel{text:"试算数量"}
                            quote_quantity := TextInputFlat{
                                width:98,height:29,margin:0,empty_text:"件数"
                            }
                            SLabelDim{text:"件"}
                            quote_20 := SBtn{text:"20"}
                            quote_200 := SBtn{text:"200"}
                            quote_2000 := SBtn{text:"2,000"}
                            quote_5000 := SBtn{text:"5,000"}
                            View{width:Fill,height:1}
                            quote_reset := SBtn{text:"恢复项目批量"}
                        }
                    }
                    View{
                        width:Fill,height:Fit,flow:Down,spacing:4
                        QLine{
                            height:27,draw_bg +:{color:#x1c1f26,border_size:0.}
                            QName{QCaption{text:"工艺"}}
                            QMoney{QCaption{text:"单价 / 件"}}
                            QTotal{QCaption{text:"整批合计"}}
                            QMoney{QCaption{text:"其中模费"}}
                            QMoney{QCaption{text:"较当前 / 件"}}
                            QFlag{QCaption{text:"初筛"}}
                        }
                        $(
                            $row := QLine{
                                QName{ $process := SLabelBold{text:"" draw_text +:{font_size:9.7}} }
                                QMoney{ $unit := QCell{text:""} }
                                QTotal{ $lot := SLabelBold{text:"" draw_text +:{font_size:10.3,color:#x92e4be}} }
                                QMoney{ $tool := QCell{text:"" draw_text +:{color:#xb8c8df}} }
                                QMoney{ $delta := QCell{text:""} }
                                QFlag{ $status := QCaption{text:""} }
                            }
                        )+
                    }
                    lbl_quote_note := SWrap{text:"" draw_text +:{font_size:8.8}}
                    SWrapMuted{text:"整批合计已含模费，批量折扣按工艺计算。未计换机和改造费用，实际价格以供应商报价为准。"}
                    View{
                        width:Fill,height:Fit,flow:Right,spacing:9,align:Align{y:0.5}
                        lbl_quote_copy := SLabelDim{width:Fill,text:""}
                        quote_copy := SEmeraldBtn{text:"复制报价表"}
                    }
                }
            }
        }
    }
}

studio_quote_panel! {
    row: [q_fdm, q_mold, q_cnc, q_sla, q_sls]
    process: [q_fdm_proc, q_mold_proc, q_cnc_proc, q_sla_proc, q_sls_proc]
    unit: [q_fdm_unit, q_mold_unit, q_cnc_unit, q_sla_unit, q_sls_unit]
    lot: [q_fdm_lot, q_mold_lot, q_cnc_lot, q_sla_lot, q_sls_lot]
    tool: [q_fdm_tool, q_mold_tool, q_cnc_tool, q_sla_tool, q_sls_tool]
    delta: [q_fdm_delta, q_mold_delta, q_cnc_delta, q_sla_delta, q_sls_delta]
    status: [q_fdm_state, q_mold_state, q_cnc_state, q_sla_state, q_sls_state]
}
