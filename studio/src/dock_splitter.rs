//! Draggable vertical splitter bar for sliding/resizing the right-hand Codex dock.
//!
//! Hovering shows a crisp blue grip highlight and `ColResize` cursor; dragging
//! smoothly resizes the dock width; double-clicking resets to the default width.

use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.widgets.DrawSplitterBar = #(DrawSplitterBar::script_shader(vm)) {
        ..mod.draw.DrawQuad
        u_state: vec4(0.0, 0.0, 0.0, 0.0)

        pixel: fn() {
            let p = self.pos * self.rect_size
            let strength = max(self.u_state.x * 0.75, self.u_state.y)
            let bg = vec4(0.145, 0.150, 0.172, 1.0)
            let idle_line = vec4(0.24, 0.25, 0.30, 1.0)
            let active_line = vec4(0.32, 0.56, 0.96, 1.0)
            let line_col = mix(idle_line, active_line, strength)

            let cx = self.rect_size.x * 0.5
            let half_w = mix(0.6, 1.2, strength)
            let on_line = step(abs(p.x - cx), half_w)

            let pill_half_h = 18.0
            let cy = self.rect_size.y * 0.5
            let pill_half_w = mix(1.2, 1.8, strength)
            let on_pill = step(abs(p.x - cx), pill_half_w) * step(abs(p.y - cy), pill_half_h)
            let pill_col = mix(vec4(0.45, 0.48, 0.56, 1.0), vec4(0.56, 0.78, 1.0, 1.0), strength)

            let col = mix(bg, line_col, on_line)
            return mix(col, pill_col, on_pill)
        }
    }

    mod.widgets.DockSplitterBase = #(DockSplitter::register_widget(vm))
    mod.widgets.DockSplitter = set_type_default() do mod.widgets.DockSplitterBase{
        width: 6
        height: Fill
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawSplitterBar {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    u_state: Vec4f,
}

#[derive(Clone, Debug, Default)]
pub enum DockSplitterAction {
    #[default]
    None,
    DragToX(f64),
    Reset,
}

#[derive(Script, ScriptHook, Widget)]
pub struct DockSplitter {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_bar: DrawSplitterBar,
    #[rust]
    hovering: bool,
    #[rust]
    dragging: bool,
    #[rust]
    last_down_time: f64,
}

impl Widget for DockSplitter {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let uid = self.widget_uid();
        match event.hits(cx, self.draw_bar.area()) {
            Hit::FingerHoverIn(_) => {
                self.hovering = true;
                cx.set_cursor(MouseCursor::ColResize);
                self.draw_bar.redraw(cx);
            }
            Hit::FingerHoverOut(_) => {
                self.hovering = false;
                if !self.dragging {
                    cx.set_cursor(MouseCursor::Default);
                }
                self.draw_bar.redraw(cx);
            }
            Hit::FingerDown(fe) => {
                let now = fe.time;
                let is_double = fe.tap_count >= 2
                    || (self.last_down_time > 0.0 && (now - self.last_down_time) < 0.35);
                if is_double {
                    self.last_down_time = 0.0;
                    self.dragging = false;
                    cx.widget_action(uid, DockSplitterAction::Reset);
                } else {
                    self.last_down_time = now;
                    self.dragging = true;
                    cx.set_cursor(MouseCursor::ColResize);
                }
                self.draw_bar.redraw(cx);
            }
            Hit::FingerMove(fe) => {
                if self.dragging {
                    cx.set_cursor(MouseCursor::ColResize);
                    cx.widget_action(uid, DockSplitterAction::DragToX(fe.abs.x));
                }
            }
            Hit::FingerUp(_) => {
                if self.dragging {
                    self.dragging = false;
                    if !self.hovering {
                        cx.set_cursor(MouseCursor::Default);
                    }
                    self.draw_bar.redraw(cx);
                }
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        self.draw_bar.u_state = vec4(
            if self.hovering { 1.0 } else { 0.0 },
            if self.dragging { 1.0 } else { 0.0 },
            0.0,
            0.0,
        );
        self.draw_bar.draw_abs(cx, rect);
        DrawStep::done()
    }

    fn is_interactive(&self) -> bool {
        true
    }
}
