//! Keep the chart, status strip and stage commands usable as the window
//! resizes. Dock preference is saved independently of the current width.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    pub width: f64,
    prefer_chat: bool,
    pub custom_chat_width: Option<f64>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            width: 1440.,
            prefer_chat: false,
            custom_chat_width: None,
        }
    }
}

impl Layout {
    /// ADR-16 specifies 336 px. At 1,024 px preserve the 692 px stage
    /// used by the narrow workflow. The compact controls start below it.
    fn chat_width(self) -> f64 {
        (self.width - 692.).clamp(332., 336.)
    }

    fn effective_chat_width(self, left_open: bool) -> f64 {
        match self.custom_chat_width {
            Some(custom) => {
                let left_w = if left_open { 308. } else { 0. };
                let max_w = (self.width - left_w - 400.).clamp(336., 760.);
                custom.clamp(280., max_w)
            }
            None => self.chat_width(),
        }
    }
    fn one_pane(self) -> bool {
        self.width < 1392.
    }
    fn panes(self, left: bool, right: bool, fullscreen: bool) -> (bool, bool) {
        if fullscreen {
            return (false, false);
        }
        if self.one_pane() && left && right {
            return (!self.prefer_chat, self.prefer_chat);
        }
        (left, right)
    }
}
impl App {
    pub(super) fn panes(&self) -> (bool, bool) {
        self.layout
            .panes(self.state.left_open, self.state.ai_open, self.state.fullscreen)
    }
    /// At full width both panels can be visible. If the window shrinks,
    /// preserve the panel the user was actually working in.
    pub(super) fn remember_dock(&mut self, cx: &mut Cx, event: &Event) {
        let Event::MouseDown(pointer) = event else {
            return;
        };
        if self.state.screen != ScreenMode::Workspace || self.panes() != (true, true) {
            return;
        }
        for (chat, id) in [(false, ids!(left_workbench)), (true, ids!(ai_dock))] {
            let area = self.ui.widget(cx, id).area();
            if area.is_valid(cx) && area.clipped_rect(cx).contains(pointer.abs) {
                self.layout.prefer_chat = chat;
                break;
            }
        }
    }

    pub(super) fn toggle_pane(&mut self, chat: bool) {
        let (left, right) = self.panes();
        self.state.fullscreen = false;
        if chat {
            self.state.ai_open = !right;
        } else {
            self.state.left_open = !left;
        }
        self.layout.prefer_chat = chat;
        self.state.save_ui_prefs_only();
    }
    pub(super) fn fit_top_bar(&self, cx: &mut Cx, hub: bool) {
        let compact = self.layout.one_pane();
        let tiny = self.layout.width < 1100.;
        let model = self.state.graph.is_some() && !hub;
        self.ui
            .widget(cx, ids!(btn_rollup_pill))
            .set_visible(cx, !compact);
        self.ui
            .widget(cx, ids!(proj_actions_wrap))
            .set_visible(cx, model && !tiny);
        for (id, short, long) in [
            (ids!(stage_btn_import), "1 装配", "1 Import · 装配"),
            (ids!(stage_btn_allocate), "2 分配", "2 Allocate · 成本分配"),
            (ids!(stage_btn_adapt), "3 改模", "3 Adapt · 工艺改模"),
            (ids!(stage_btn_ship), "4 交付", "4 Ship · 交付"),
            (ids!(btn_brand_hub), "❖ Studio", "❖ Solid Studio"),
        ] {
            self.ui
                .button(cx, id)
                .set_text(cx, if compact { short } else { long });
        }
    }
    pub(super) fn set_chat_dock_width_from_x(&mut self, cx: &mut Cx, abs_x: f64) {
        let (left, right) = self.panes();
        if !right {
            return;
        }
        let left_w = if left { 308. } else { 0. };
        let max_w = (self.layout.width - left_w - 400.).clamp(336., 760.);
        let desired = (self.layout.width - abs_x).clamp(280., max_w);
        self.layout.custom_chat_width = Some(desired);
        self.fit_stage(cx);
        self.ui.redraw(cx);
    }

    pub(super) fn reset_chat_dock_width(&mut self, cx: &mut Cx) {
        self.layout.custom_chat_width = None;
        self.fit_stage(cx);
        self.ui.redraw(cx);
    }

    pub(super) fn fit_stage(&self, cx: &mut Cx) {
        let (left, right) = self.panes();
        let chat = self.layout.effective_chat_width(left);
        self.ui
            .widget(cx, ids!(ai_dock_splitter))
            .set_visible(cx, right);
        if right {
            let width = Size::Fixed(chat);
            let mut dock = self.ui.widget(cx, ids!(ai_dock));
            script_apply_eval!(cx, dock, {width: #(width)});
        }
        let splitter_w = if right { 6. } else { 0. };
        let room =
            self.layout.width - if left { 308. } else { 0. } - if right { chat } else { 0. } - splitter_w;
        let stage = self.state.top_stage;
        let adapt = stage == TopStage::Adapt;
        let ship = stage == TopStage::Ship;
        self.ui
            .widget(cx, ids!(hud_crumb))
            .set_visible(cx, room >= 955. || !adapt && room >= 630.);
        if room < 920. && (adapt || ship || room < 742.) {
            self.ui.view(cx, ids!(stage_sub_pill)).set_visible(cx, false);
        }
        let short = room < 824.;
        if stage == TopStage::Allocate {
            let report = self.state.current_report("mdo_recommend_process_mix");
            let heading = match self.state.trade_plot().axis {
                TradeAxis::Score => "成本 × 综合评分",
                TradeAxis::Displacement => "成本 × 最大位移 (mm)",
                TradeAxis::Batch if report.is_some() || short => "50 → 5,000 台 · TCO",
                TradeAxis::Batch => "批量与工艺拐点 (50 → 5,000 台 · 单台摊销 TCO)",
            };
            self.ui.label(cx, ids!(cost_heading)).set_text(cx, heading);
            self.ui
                .widget(cx, ids!(trade_tabs))
                .set_visible(cx, report.is_some());
            self.ui.widget(cx, ids!(trade_disp)).set_visible(
                cx,
                report.is_some_and(|r| r["stiffness_frontier"].as_array().is_some_and(|v| !v.is_empty())),
            );
            self.ui
                .widget(cx, ids!(cost_key))
                .set_visible(cx, room >= 650. && report.is_none());
        }
        self.ui.widget(cx, ids!(cost_kpis)).set_visible(cx, room >= 610.);
        self.ui
            .widget(cx, ids!(review_pill_wrap))
            .set_visible(cx, room >= 670.);
        self.ui
            .widget(cx, ids!(lbl_review_summary))
            .set_visible(cx, room >= 575.);
        self.ui
            .widget(cx, ids!(lbl_status_right))
            .set_visible(cx, room >= 640.);
        self.ui.widget(cx, ids!(zoom_sum)).set_visible(cx, room >= 530.);
        if ship {
            let mut vp = self.ui.widget(cx, ids!(viewport_wrap));
            let width = if self.state.ship_view_mode == ShipViewMode::Dual3D2D
                && !self.state.fullscreen
                && self.state.virtual_layer().is_none()
            {
                Size::Fixed((room * 0.43).clamp(175., 326.))
            } else {
                Size::fill()
            };
            script_apply_eval!(cx,vp,{width:#(width)});
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_docks_leave_chart_width_and_keep_preferences() {
        for width in [
            1024., 1026., 1028., 1152., 1167., 1168., 1180., 1280., 1391., 1392., 1440., 1920.,
        ] {
            for prefer_chat in [true, false] {
                let layout = Layout {
                    width,
                    prefer_chat,
                    custom_chat_width: None,
                };
                if width >= 1028. {
                    assert_eq!(layout.chat_width(), 336.);
                }
                for left in [true, false] {
                    for right in [true, false] {
                        let (l, r) = layout.panes(left, right, false);
                        assert!(width - 308. * f64::from(l as u8) - layout.chat_width() * f64::from(r as u8) >= 692.);
                        assert_eq!(layout.panes(left, right, true), (false, false));
                        if width >= 1392. || !(left && right) {
                            assert_eq!((l, r), (left, right));
                        } else {
                            assert_eq!((l, r), (!prefer_chat, prefer_chat));
                        }
                    }
                }
            }
        }
    }
}
