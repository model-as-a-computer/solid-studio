use makepad_widgets::*;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*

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
            color_disabled: #x1d1f26
            color_2_disabled: #x1d1f26
            border_size: 1.0
            border_color: #x454854
            border_color_hover: #x5a5e6d
            border_color_disabled: #x2b2e38
            border_color_2_disabled: #x2b2e38
            border_radius: 3.5
        }
        draw_text +: {
            color: #xd8dce6
            color_hover: #xffffff
            color_down: #xffffff
            color_focus: #xd8dce6
            color_disabled: #x5c6170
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
            color_disabled: #x1d1f26
            color_2_disabled: #x1d1f26
            border_size: 1.0
            border_color: #x353742
            border_color_hover: #x4e5263
            border_color_disabled: #x2b2e38
            border_color_2_disabled: #x2b2e38
            border_radius: 3.5
        }
        draw_text +: {
            color: #xdce0ea
            color_hover: #xffffff
            color_disabled: #x5c6170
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

    let SDarkInput = TextInput{
        width: Fill
        height: 23
        margin: 0
        padding: Inset{left: 6, right: 6, top: 3, bottom: 3}
        draw_bg +: {
            color: #x191a1f
            color_hover: #x1f2128
            color_focus: #x1e222b
            color_down: #x191a1f
            color_empty: #x191a1f
            color_disabled: #x16171c
            color_2: #x191a1f
            color_2_hover: #x1f2128
            color_2_focus: #x1e222b
            color_2_down: #x191a1f
            color_2_empty: #x191a1f
            color_2_disabled: #x16171c
            border_size: 1.0
            border_color: #x343640
            border_color_hover: #x464a58
            border_color_focus: #x4f84c4
            border_color_down: #x4f84c4
            border_color_empty: #x343640
            border_color_disabled: #x282a32
            border_color_2: #x343640
            border_color_2_hover: #x464a58
            border_color_2_focus: #x4f84c4
            border_color_2_down: #x4f84c4
            border_color_2_empty: #x343640
            border_color_2_disabled: #x282a32
            border_radius: 4.0
        }
        draw_text +: {
            color: #xe8ebf2
            color_hover: #xe8ebf2
            color_focus: #xffffff
            color_empty: #x73798c
            color_empty_hover: #x888fa4
            color_empty_focus: #x888fa4
            color_disabled: #x5c6170
            text_style: theme.font_regular{ font_size: 7.7 }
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

    mod.widgets.SLabel = SLabel
    mod.widgets.SLabelDim = SLabelDim
    mod.widgets.SLabelMuted = SLabelMuted
    mod.widgets.SLabelBold = SLabelBold
    mod.widgets.SWrap = SWrap
    mod.widgets.SWrapMuted = SWrapMuted
    mod.widgets.SBtn = SBtn
    mod.widgets.STabBtn = STabBtn
    mod.widgets.SProcessTab = SProcessTab
    mod.widgets.SGlass = SGlass
    mod.widgets.SCard = SCard
    mod.widgets.SEmeraldBtn = SEmeraldBtn
    mod.widgets.SChipBtn = SChipBtn
    mod.widgets.SRowBtn = SRowBtn
    mod.widgets.SVariantBtn = SVariantBtn
    mod.widgets.SScrubSeg = SScrubSeg
    mod.widgets.SAllocNameBtn = SAllocNameBtn
    mod.widgets.SOptionCard = SOptionCard
    mod.widgets.SDarkInput = SDarkInput
    mod.widgets.SDot = SDot
    mod.widgets.SReceiptPill = SReceiptPill
    mod.widgets.SChatBubble = SChatBubble
}
