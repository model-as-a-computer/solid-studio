//! Interactive Makepad full-window screen region & widget picker overlay (`⌖ 选区提问`).
//!
//! Lets the user point-and-click any Makepad UI widget / 3D part or drag a marquee
//! rectangle directly on top of the live Solid Studio window without disturbing
//! underlying state, then attaches the exact bounds, widget IDs, 3D hit info, and
//! annotated/cropped PNGs to the persistent Codex assistant thread.

use crate::screen_capture::UiNode;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    mod.draw.DrawPickerVeil = mod.std.set_type_default() do #(DrawPickerVeil::script_shader(vm)){
        ..mod.draw.DrawQuad

        pixel: fn() {
            let p = self.pos * self.rect_size
            let veil = vec4(0.03, 0.05, 0.09, 0.36)
            if self.u_flags.x < 0.5 {
                return vec4(veil.xyz * veil.w, veil.w)
            }
            let x0 = self.u_sel.x
            let y0 = self.u_sel.y
            let x1 = x0 + self.u_sel.z
            let y1 = y0 + self.u_sel.w
            let inside = p.x >= x0 && p.x <= x1 && p.y >= y0 && p.y <= y1
            let dx = min(abs(p.x - x0), abs(p.x - x1))
            let dy = min(abs(p.y - y0), abs(p.y - y1))
            let border = inside && (dx <= 2.2 || dy <= 2.2)
            if border {
                let accent = mix(vec3(0.22, 0.74, 0.97), vec3(0.20, 0.83, 0.60), self.u_flags.y)
                return vec4(accent, 1.0)
            }
            if inside {
                let tint = mix(vec3(0.22, 0.74, 0.97), vec3(0.20, 0.83, 0.60), self.u_flags.y)
                let a = 0.09
                return vec4(tint * a, a)
            }
            return vec4(veil.xyz * veil.w, veil.w)
        }
    }

    mod.draw.DrawPickerBox = mod.std.set_type_default() do #(DrawPickerBox::script_shader(vm)){
        ..mod.draw.DrawQuad

        pixel: fn() {
            let p = self.pos * self.rect_size
            let rad = self.u_params.x
            let bw = self.u_params.y
            let half = self.rect_size * 0.5
            let q = abs(p - half) - (half - vec2(rad, rad))
            let d = length(max(q, vec2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - rad
            let fill_a = 1.0 - smoothstep(-0.7, 0.7, d)
            if bw > 0.05 {
                let inner_a = 1.0 - smoothstep(-0.7, 0.7, d + bw)
                let border_a = clamp(fill_a - inner_a, 0.0, 1.0)
                let rgb = mix(self.u_color.xyz, self.u_border.xyz, border_a)
                let a = max(self.u_color.w * fill_a, self.u_border.w * border_a)
                return vec4(rgb * a, a)
            }
            let a = self.u_color.w * fill_a
            return vec4(self.u_color.xyz * a, a)
        }
    }

    mod.widgets.ScreenPickerOverlayBase = #(ScreenPickerOverlay::register_widget(vm))
    mod.widgets.ScreenPickerOverlay = set_type_default() do mod.widgets.ScreenPickerOverlayBase{
        width: Fill
        height: Fill
        draw_text +: {
            color: #xeef4ff
            text_style: theme.font_bold{ font_size: 8.6 }
        }
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawPickerVeil {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    u_sel: Vec4f,
    #[live]
    u_flags: Vec4f,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawPickerBox {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    u_color: Vec4f,
    #[live]
    u_border: Vec4f,
    #[live]
    u_params: Vec4f,
}

#[derive(Clone, Debug, Default)]
pub enum ScreenPickerAction {
    #[default]
    None,
    HoverAt(Vec2d),
    PickedPoint {
        abs: Vec2d,
        widget: Option<UiNode>,
        keep_open: bool,
    },
    PickedRegion {
        rect: [f64; 4],
        keep_open: bool,
    },
}

#[derive(Script, ScriptHook, Widget)]
pub struct ScreenPickerOverlay {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[live]
    #[redraw]
    draw_veil: DrawPickerVeil,
    #[live]
    #[redraw]
    draw_box: DrawPickerBox,
    #[live]
    #[redraw]
    draw_text: DrawText,
    #[rust]
    active: bool,
    #[rust]
    nodes: Vec<UiNode>,
    #[rust]
    pinned_rects: Vec<[f64; 4]>,
    #[rust]
    hover_widget: Option<UiNode>,
    #[rust]
    hover_3d_label: Option<String>,
    #[rust]
    drag_start: Option<Vec2d>,
    #[rust]
    drag_cur: Vec2d,
    #[rust]
    is_marquee: bool,
    #[rust]
    last_rect: Rect,
}

fn is_container_id(id: &str) -> bool {
    matches!(
        id,
        "main_window"
            | "body"
            | "studio"
            | "root_main_col"
            | "workspace_screen"
            | "hub_screen"
            | "stage_col"
            | "screen_picker_overlay"
    )
}

/// Find the deepest (smallest-area) visible UI widget containing `pt`, skipping
/// full-window layout shells so hovering highlights actual controls/cards.
pub fn best_widget_at(nodes: &[UiNode], pt: Vec2d, win_size: Vec2d) -> Option<UiNode> {
    let win_area = (win_size.x * win_size.y).max(1.0);
    let mut best: Option<(&UiNode, f64)> = None;
    for n in nodes {
        if is_container_id(&n.id) {
            continue;
        }
        let [x, y, w, h] = n.bounds;
        if w < 4.0 || h < 4.0 {
            continue;
        }
        if pt.x < x || pt.x > x + w || pt.y < y || pt.y > y + h {
            continue;
        }
        let area = w * h;
        if area > win_area * 0.72 && n.id != "viewport_3d" {
            continue;
        }
        // Strongly prefer interactive or named leaf widgets over unnamed layout wrappers.
        let penalty = if n.interactive {
            1.0
        } else if !n.name.trim().is_empty() {
            1.2
        } else {
            2.4
        };
        let score = area * penalty;
        if best.is_none_or(|(_, s)| score < s) {
            best = Some((n, score));
        }
    }
    best.map(|(n, _)| n.clone())
}

/// Collect all visible non-container widgets overlapping `rect`, sorted smallest-first.
pub fn widgets_in_rect(nodes: &[UiNode], rect: [f64; 4], win_size: Vec2d) -> Vec<UiNode> {
    let win_area = (win_size.x * win_size.y).max(1.0);
    let [rx, ry, rw, rh] = rect;
    let rx2 = rx + rw;
    let ry2 = ry + rh;
    let mut hits: Vec<UiNode> = nodes
        .iter()
        .filter(|n| {
            if is_container_id(&n.id) {
                return false;
            }
            let [x, y, w, h] = n.bounds;
            if w < 4.0 || h < 4.0 || (w * h > win_area * 0.72 && n.id != "viewport_3d") {
                return false;
            }
            let ix0 = x.max(rx);
            let iy0 = y.max(ry);
            let ix1 = (x + w).min(rx2);
            let iy1 = (y + h).min(ry2);
            ix1 > ix0 + 1.0 && iy1 > iy0 + 1.0
        })
        .cloned()
        .collect();
    hits.sort_by(|a, b| {
        let aa = a.bounds[2] * a.bounds[3];
        let bb = b.bounds[2] * b.bounds[3];
        aa.partial_cmp(&bb).unwrap_or(std::cmp::Ordering::Equal)
    });
    hits.truncate(16);
    hits
}

impl ScreenPickerOverlay {
    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn open(&mut self, cx: &mut Cx, nodes: Vec<UiNode>, pinned_rects: Vec<[f64; 4]>) {
        self.active = true;
        self.nodes = nodes;
        self.pinned_rects = pinned_rects;
        self.hover_widget = None;
        self.hover_3d_label = None;
        self.drag_start = None;
        self.is_marquee = false;
        self.redraw(cx);
    }

    pub fn update_pinned(&mut self, cx: &mut Cx, pinned_rects: Vec<[f64; 4]>) {
        self.pinned_rects = pinned_rects;
        if self.active {
            self.redraw(cx);
        }
    }

    pub fn set_hover_3d_label(&mut self, cx: &mut Cx, label: Option<String>) {
        if self.hover_3d_label != label {
            self.hover_3d_label = label;
            if self.active {
                self.redraw(cx);
            }
        }
    }

    pub fn close(&mut self, cx: &mut Cx) {
        if !self.active {
            return;
        }
        self.active = false;
        self.drag_start = None;
        self.is_marquee = false;
        self.hover_widget = None;
        self.hover_3d_label = None;
        self.redraw(cx);
    }

    fn current_marquee_rect(&self) -> Option<[f64; 4]> {
        if !self.is_marquee {
            return None;
        }
        let s = self.drag_start?;
        let x0 = s.x.min(self.drag_cur.x);
        let y0 = s.y.min(self.drag_cur.y);
        let w = (self.drag_cur.x - s.x).abs().max(4.0);
        let h = (self.drag_cur.y - s.y).abs().max(4.0);
        Some([x0, y0, w, h])
    }

    fn active_highlight_rect(&self) -> Option<([f64; 4], bool)> {
        if let Some(m) = self.current_marquee_rect() {
            return Some((m, true));
        }
        self.hover_widget.as_ref().map(|w| (w.bounds, false))
    }

    fn hud_caption(&self) -> String {
        if let Some([_, _, w, h]) = self.current_marquee_rect() {
            return format!(
                "⌖ 框选区域 {:.0} × {:.0} px · 松开添加到 Codex 输入框 · Shift 连续多选 · Esc 取消",
                w, h
            );
        }
        if let Some(label) = &self.hover_3d_label {
            return format!(
                "⌖ 3D 零件 [{label}] · 单击锁定或拖拽框选局部 · Shift 多选 · Esc 退出"
            );
        }
        if let Some(w) = &self.hover_widget {
            let txt = w.name.trim();
            if txt.is_empty() {
                format!(
                    "⌖ 控件 [{}] ({:.0}×{:.0}) · 单击锁定或拖拽框选 · Esc 退出",
                    w.id, w.bounds[2], w.bounds[3]
                )
            } else {
                let short: String = txt.chars().take(18).collect();
                format!(
                    "⌖ 控件 [{}] \"{short}\" · 单击锁定或拖拽框选 · Esc 退出",
                    w.id
                )
            }
        } else {
            "⌖ 屏幕选区模式 · 单击任意控件/3D零件 或 拖拽框选区域向 Codex 提问 · Esc 退出".into()
        }
    }
}

impl Widget for ScreenPickerOverlay {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        if !self.active {
            return DrawStep::done();
        }
        let rect = cx.walk_turtle(walk);
        self.last_rect = rect;

        if let Some(([sx, sy, sw, sh], dragging)) = self.active_highlight_rect() {
            self.draw_veil.u_sel = vec4(
                (sx - rect.pos.x) as f32,
                (sy - rect.pos.y) as f32,
                sw as f32,
                sh as f32,
            );
            self.draw_veil.u_flags = vec4(1.0, if dragging { 1.0 } else { 0.0 }, 0.0, 0.0);
        } else {
            self.draw_veil.u_sel = vec4(0.0, 0.0, 0.0, 0.0);
            self.draw_veil.u_flags = vec4(0.0, 0.0, 0.0, 0.0);
        }
        self.draw_veil.draw_abs(cx, rect);

        // Draw subtle outlines for already-pinned selections in this turn
        for (i, &[px, py, pw, ph]) in self.pinned_rects.iter().enumerate() {
            let color = match i % 3 {
                0 => vec4(0.22, 0.74, 0.97, 0.95),
                1 => vec4(0.20, 0.83, 0.60, 0.95),
                _ => vec4(0.98, 0.75, 0.14, 0.95),
            };
            self.draw_box.u_color = vec4(color.x, color.y, color.z, 0.10);
            self.draw_box.u_border = color;
            self.draw_box.u_params = vec4(3.0, 2.0, 0.0, 0.0);
            self.draw_box.draw_abs(
                cx,
                Rect {
                    pos: dvec2(px, py),
                    size: dvec2(pw, ph),
                },
            );
        }

        // Top floating HUD instruction pill
        let caption = self.hud_caption();
        let visual_units: f64 = caption
            .chars()
            .map(|c| if c.is_ascii() { 6.6 } else { 11.4 })
            .sum();
        let pill_w = (visual_units + 32.0).clamp(320.0, (rect.size.x - 40.0).max(320.0));
        let pill_h = 30.0;
        let pill_x = rect.pos.x + (rect.size.x - pill_w) * 0.5;
        let pill_y = rect.pos.y + 46.0;
        self.draw_box.u_color = vec4(0.07, 0.10, 0.16, 0.94);
        self.draw_box.u_border = if self.is_marquee {
            vec4(0.20, 0.83, 0.60, 0.95)
        } else {
            vec4(0.22, 0.74, 0.97, 0.95)
        };
        self.draw_box.u_params = vec4(15.0, 1.4, 0.0, 0.0);
        self.draw_box.draw_abs(
            cx,
            Rect {
                pos: dvec2(pill_x, pill_y),
                size: dvec2(pill_w, pill_h),
            },
        );
        self.draw_text
            .draw_abs(cx, dvec2(pill_x + 16.0, pill_y + 8.5), &caption);

        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        if !self.active {
            return;
        }
        match event.hits(cx, self.draw_veil.area()) {
            Hit::FingerHoverIn(fe) | Hit::FingerHoverOver(fe) => {
                cx.set_cursor(MouseCursor::Crosshair);
                self.hover_widget = best_widget_at(&self.nodes, fe.abs, self.last_rect.size);
                cx.widget_action(self.widget_uid(), ScreenPickerAction::HoverAt(fe.abs));
                self.redraw(cx);
            }
            Hit::FingerDown(fe) => {
                cx.set_cursor(MouseCursor::Crosshair);
                self.drag_start = Some(fe.abs);
                self.drag_cur = fe.abs;
                self.is_marquee = false;
                self.hover_widget = best_widget_at(&self.nodes, fe.abs, self.last_rect.size);
                self.redraw(cx);
            }
            Hit::FingerMove(fe) => {
                if let Some(start) = self.drag_start {
                    self.drag_cur = fe.abs;
                    let dist = ((fe.abs.x - start.x).powi(2) + (fe.abs.y - start.y).powi(2)).sqrt();
                    if dist >= 8.0 {
                        self.is_marquee = true;
                        self.hover_3d_label = None;
                    } else {
                        self.hover_widget = best_widget_at(&self.nodes, fe.abs, self.last_rect.size);
                    }
                    self.redraw(cx);
                }
            }
            Hit::FingerUp(fe) => {
                let keep_open = fe.modifiers.shift;
                if let Some(rect) = self.current_marquee_rect() {
                    self.drag_start = None;
                    self.is_marquee = false;
                    cx.widget_action(
                        self.widget_uid(),
                        ScreenPickerAction::PickedRegion { rect, keep_open },
                    );
                } else {
                    self.drag_start = None;
                    self.is_marquee = false;
                    let widget = best_widget_at(&self.nodes, fe.abs, self.last_rect.size);
                    cx.widget_action(
                        self.widget_uid(),
                        ScreenPickerAction::PickedPoint {
                            abs: fe.abs,
                            widget,
                            keep_open,
                        },
                    );
                }
                self.redraw(cx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(id: &str, name: &str, interactive: bool, bounds: [f64; 4]) -> UiNode {
        UiNode {
            id: id.into(),
            name: name.into(),
            interactive,
            disabled: false,
            bounds,
            unclipped: None,
        }
    }

    #[test]
    fn prefers_innermost_interactive_widget_over_outer_panels() {
        let nodes = vec![
            mk("main_window", "", true, [0.0, 0.0, 1440.0, 900.0]),
            mk("top_bar", "", false, [0.0, 0.0, 1440.0, 40.0]),
            mk("stage_btn_import", "1 Import · 装配", true, [420.0, 7.0, 120.0, 26.0]),
        ];
        let hit = best_widget_at(&nodes, dvec2(460.0, 20.0), dvec2(1440.0, 900.0)).unwrap();
        assert_eq!(hit.id, "stage_btn_import");

        let found = widgets_in_rect(&nodes, [400.0, 0.0, 200.0, 40.0], dvec2(1440.0, 900.0));
        assert_eq!(found[0].id, "stage_btn_import");
    }
}
