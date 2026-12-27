use makepad_widgets::*;

macro_rules! studio_hub_panel {
    (
        cad: [$($cad:ident),+]
        projects: [$($projects:ident),+]
    ) => {
        pub(crate) const CAD: &[&[LiveId]] = &[$(ids!($cad)),+];
        pub(crate) const PROJECTS: &[&[LiveId]] = &[$(ids!($projects)),+];

        script_mod! {
            use mod.prelude.fab.*
            use mod.widgets.*

            mod.widgets.SolidHub = View{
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

                        $( $cad := SRowBtn{ text: "" } )+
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

                        $( $projects := SRowBtn{ text: "" } )+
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
        }
    };
}

studio_hub_panel! {
    cad: [btn_hub_cad_0, btn_hub_cad_1, btn_hub_cad_2, btn_hub_cad_3, btn_hub_cad_4, btn_hub_cad_5, btn_hub_cad_6, btn_hub_cad_7]
    projects: [btn_hub_proj_0, btn_hub_proj_1, btn_hub_proj_2, btn_hub_proj_3, btn_hub_proj_4, btn_hub_proj_5]
}
