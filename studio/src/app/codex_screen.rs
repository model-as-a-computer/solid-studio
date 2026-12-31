//! Coordinates Makepad screen-region picking (`⌖ 选区提问`), native GPU frame
//! capture (`Cx::capture_next_frame_to_file`), PNG callout annotation/cropping,
//! and dispatching multimodal turns to the persistent `CodexBridge`.

use super::*;
use crate::codex_bridge::CodexTurnRequest;
use crate::screen_capture::{
    self, ScreenSelection, SelectionKind, UiNode,
};
use crate::screen_picker::{self, ScreenPickerAction, ScreenPickerOverlay};

pub(super) struct PendingCodexCapture {
    pub capture_id: u64,
    pub raw_png: PathBuf,
    pub out_dir: PathBuf,
    pub started_at: f64,
    pub prompt: String,
    pub screen_context_json: String,
    pub selections: Vec<ScreenSelection>,
    pub window_logical_size: [f64; 2],
}

impl App {
    pub(super) fn screen_picker_open(&self, cx: &Cx) -> bool {
        self.ui
            .widget(cx, ids!(screen_picker_overlay))
            .borrow::<ScreenPickerOverlay>()
            .is_some_and(|p| p.is_active())
    }

    pub(super) fn toggle_screen_picker(&mut self, cx: &mut Cx) {
        if self.screen_picker_open(cx) {
            self.close_screen_picker(cx);
        } else {
            self.open_screen_picker(cx);
        }
    }

    pub(super) fn open_screen_picker(&mut self, cx: &mut Cx) {
        let nodes = self.snapshot_visible_ui(cx);
        let pinned: Vec<[f64; 4]> = self.screen_selections.iter().map(|s| s.rect).collect();
        let ov = self.ui.widget(cx, ids!(screen_picker_overlay));
        if let Some(mut picker) = ov.borrow_mut::<ScreenPickerOverlay>() {
            picker.open(cx, nodes, pinned);
        };
        self.sync_ui(cx);
    }

    pub(super) fn close_screen_picker(&mut self, cx: &mut Cx) {
        let ov = self.ui.widget(cx, ids!(screen_picker_overlay));
        if let Some(mut picker) = ov.borrow_mut::<ScreenPickerOverlay>() {
            picker.close(cx);
        };
        cx.set_cursor(MouseCursor::Default);
    }

    pub(super) fn handle_screen_picker_actions(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let ov_uid = self.ui.widget(cx, ids!(screen_picker_overlay)).widget_uid();
        let mut handled = false;
        for action in actions {
            let Some(wa) = action.as_widget_action() else {
                continue;
            };
            if wa.widget_uid != ov_uid {
                continue;
            }
            match wa.cast::<ScreenPickerAction>() {
                ScreenPickerAction::HoverAt(abs) => {
                    let part_label = self.pick_3d_at(cx, abs).map(|(p, _)| p);
                    let ov = self.ui.widget(cx, ids!(screen_picker_overlay));
                    if let Some(mut picker) = ov.borrow_mut::<ScreenPickerOverlay>() {
                        picker.set_hover_3d_label(cx, part_label);
                    };
                    handled = true;
                }
                ScreenPickerAction::PickedPoint {
                    abs,
                    widget,
                    keep_open,
                } => {
                    let sel = self.build_point_selection(cx, abs, widget);
                    self.push_screen_selection(cx, sel, keep_open);
                    handled = true;
                }
                ScreenPickerAction::PickedRegion { rect, keep_open } => {
                    let sel = self.build_region_selection(cx, rect);
                    self.push_screen_selection(cx, sel, keep_open);
                    handled = true;
                }
                ScreenPickerAction::None => {}
            }
        }
        handled
    }

    fn pick_3d_at(&self, cx: &Cx, abs: Vec2d) -> Option<(String, Option<[f32; 3]>)> {
        let vp_ref = self.ui.widget(cx, ids!(viewport_3d));
        let vp = vp_ref.borrow::<SolidViewport3D>()?;
        vp.pick_part_info(abs)
    }

    fn build_point_selection(
        &self,
        cx: &Cx,
        abs: Vec2d,
        widget: Option<UiNode>,
    ) -> ScreenSelection {
        let index = self.screen_selections.len() + 1;
        let nodes = self.snapshot_visible_ui(cx);
        let win_size = self.current_window_logical_size();
        // Check if click landed on an actual 3D part inside viewport_3d
        let on_viewport = widget
            .as_ref()
            .is_none_or(|w| w.id == "viewport_3d");
        if on_viewport {
            if let Some((part_id, world_pt)) = self.pick_3d_at(cx, abs) {
                let rect = [
                    (abs.x - 56.0).max(0.0),
                    (abs.y - 44.0).max(0.0),
                    112.0,
                    88.0,
                ];
                let hit_widgets = screen_picker::widgets_in_rect(&nodes, rect, win_size);
                return ScreenSelection {
                    index,
                    kind: SelectionKind::Part3D,
                    rect,
                    primary_label: format!("3D:{part_id}"),
                    hit_widgets,
                    hit_3d_part: Some(part_id),
                    hit_3d_world: world_pt,
                };
            }
        }
        if let Some(w) = widget {
            let label = if w.name.trim().is_empty() {
                w.id.clone()
            } else {
                let short: String = w.name.trim().chars().take(12).collect();
                format!("{} \"{short}\"", w.id)
            };
            let rect = w.bounds;
            return ScreenSelection {
                index,
                kind: SelectionKind::Widget,
                rect,
                primary_label: label,
                hit_widgets: vec![w],
                hit_3d_part: None,
                hit_3d_world: None,
            };
        }
        let rect = [
            (abs.x - 48.0).max(0.0),
            (abs.y - 36.0).max(0.0),
            96.0,
            72.0,
        ];
        ScreenSelection {
            index,
            kind: SelectionKind::Region,
            rect,
            primary_label: format!("点 ({:.0},{:.0})", abs.x, abs.y),
            hit_widgets: screen_picker::widgets_in_rect(&nodes, rect, win_size),
            hit_3d_part: None,
            hit_3d_world: None,
        }
    }

    fn build_region_selection(&self, cx: &Cx, rect: [f64; 4]) -> ScreenSelection {
        let index = self.screen_selections.len() + 1;
        let nodes = self.snapshot_visible_ui(cx);
        let win_size = self.current_window_logical_size();
        let hit_widgets = screen_picker::widgets_in_rect(&nodes, rect, win_size);
        let center = dvec2(rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5);
        let hit_3d = self.pick_3d_at(cx, center);
        let primary_label = if let Some(first) = hit_widgets
            .iter()
            .find(|n| n.interactive && n.id != "viewport_3d")
            .or_else(|| hit_widgets.first())
        {
            if first.id == "viewport_3d" {
                if let Some((part, _)) = &hit_3d {
                    format!("区域({part})")
                } else {
                    format!("3D区域 {:.0}×{:.0}", rect[2], rect[3])
                }
            } else {
                format!("{} +{:.0}×{:.0}", first.id, rect[2], rect[3])
            }
        } else {
            format!("区域 {:.0}×{:.0}", rect[2], rect[3])
        };
        ScreenSelection {
            index,
            kind: SelectionKind::Region,
            rect,
            primary_label,
            hit_widgets,
            hit_3d_part: hit_3d.as_ref().map(|(p, _)| p.clone()),
            hit_3d_world: hit_3d.and_then(|(_, pt)| pt),
        }
    }

    fn push_screen_selection(&mut self, cx: &mut Cx, mut sel: ScreenSelection, keep_open: bool) {
        if self.screen_selections.len() >= 4 {
            self.screen_selections.remove(0);
            for (i, s) in self.screen_selections.iter_mut().enumerate() {
                s.index = i + 1;
            }
        }
        sel.index = self.screen_selections.len() + 1;
        let label = sel.chip_label();
        self.screen_selections.push(sel);
        self.state.ai_open = true;
        if keep_open {
            let pinned: Vec<[f64; 4]> = self.screen_selections.iter().map(|s| s.rect).collect();
            let ov = self.ui.widget(cx, ids!(screen_picker_overlay));
            if let Some(mut picker) = ov.borrow_mut::<ScreenPickerOverlay>() {
                picker.update_pinned(cx, pinned);
            };
        } else {
            self.close_screen_picker(cx);
            cx.set_key_focus(self.ui.widget(cx, ids!(ai_input)).area());
        }
        let rt_name = self.state.codex_bridge.active_runtime_name();
        self.state.push_receipt(format!("⌖ 已添加屏幕选区 {label}，输入问题后回车发给 {rt_name}"));
        self.sync_ui(cx);
    }

    fn current_window_logical_size(&self) -> Vec2d {
        dvec2(
            self.layout.width.max(1440.0),
            self.last_window_height.max(900.0),
        )
    }

    /// Unified composer submit handler:
    /// - Deterministic local CAD commands (without screen picks) execute instantly at 0ms.
    /// - Everything else (natural questions, UX bug reports, `ask`/`codex`, or any message
    ///   with `⌖ 选区` attachments) captures the current screen + Makepad UI tree and streams
    ///   directly to the persistent `codex app-server` thread.
    pub(super) fn submit_composer_text(&mut self, cx: &mut Cx, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.screen_selections.is_empty() && self.state.try_run_local_command(trimmed) {
            return;
        }

        // Strip optional explicit prefix (`ask ` / `咨询 ` / `codex `) cleanly.
        let clean_prompt = trimmed
            .strip_prefix("ask ")
            .or_else(|| trimmed.strip_prefix("ASK "))
            .or_else(|| trimmed.strip_prefix("咨询 "))
            .or_else(|| trimmed.strip_prefix("codex "))
            .or_else(|| trimmed.strip_prefix("/codex "))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(trimmed)
            .to_string();

        // Always hide picker overlay before capturing the frame so the veil never obscures the PNG.
        self.close_screen_picker(cx);
        self.cancel_pending_tool_capture(cx, "superseded by new prompt");
        if let Some(prev) = self.pending_codex_capture.take() {
            cx.cancel_frame_capture(prev.capture_id);
        }

        let selections = std::mem::take(&mut self.screen_selections);
        let user_display = if selections.is_empty() {
            clean_prompt.clone()
        } else {
            let tags = selections
                .iter()
                .map(|s| format!("[⌖ {}]", s.chip_label()))
                .collect::<Vec<_>>()
                .join(" ");
            format!("{tags}\n{clean_prompt}")
        };
        self.state.push_chat(true, user_display);

        let ctx_val = self.build_codex_screen_context(cx, &selections);
        let ctx_json = serde_json::to_string_pretty(&ctx_val).unwrap_or_else(|_| "{}".into());

        let want_image = self.state.codex_bridge.screen_sync || !selections.is_empty();
        if want_image {
            let out_dir = screen_capture::fresh_capture_dir();
            let raw_png = out_dir.join("raw_window.png");
            let capture_id = cx.capture_next_frame_to_file(raw_png.clone());
            let win_size = self.current_window_logical_size();
            self.state
                .begin_codex_stream_reply("正在截取当前屏幕与控件树…");
            self.pending_codex_capture = Some(PendingCodexCapture {
                capture_id,
                raw_png,
                out_dir,
                started_at: Cx::monotonic_now(),
                prompt: clean_prompt,
                screen_context_json: ctx_json,
                selections,
                window_logical_size: [win_size.x, win_size.y],
            });
        } else {
            let rt_name = self.state.codex_bridge.active_runtime_name();
            self.state
                .begin_codex_stream_reply(&format!("{rt_name} 思考中…"));
            let cwd = paths::resolve_codex_cwd();
            self.state.codex_bridge.send_turn(
                CodexTurnRequest {
                    prompt: clean_prompt,
                    screen_context_json: Some(ctx_json),
                    images: Vec::new(),
                },
                cwd,
            );
        }
    }

    pub(super) fn poll_pending_codex_capture(&mut self, cx: &mut Cx) -> bool {
        let Some(pending) = self.pending_codex_capture.as_ref() else {
            return false;
        };
        let ready = screen_capture::is_complete_png(&pending.raw_png);
        let timed_out = (Cx::monotonic_now() - pending.started_at) >= 1.2;
        if !ready && !timed_out {
            return false;
        }
        let Some(pending) = self.pending_codex_capture.take() else {
            return false;
        };
        if !ready {
            cx.cancel_frame_capture(pending.capture_id);
        }
        let images = if ready {
            screen_capture::prepare_turn_images(
                &pending.raw_png,
                &pending.out_dir,
                pending.window_logical_size,
                &pending.selections,
            )
        } else {
            Vec::new()
        };
        let rt_name = self.state.codex_bridge.active_runtime_name();
        let status = if images.is_empty() {
            format!("{rt_name} 思考中…（文字上下文）")
        } else if pending.selections.is_empty() {
            format!("{rt_name} 正在查看当前屏幕并思考…")
        } else {
            format!("{rt_name} 正在查看选区标注图并分析…")
        };
        self.state.set_codex_stream_placeholder(&status);
        let cwd = paths::resolve_codex_cwd();
        self.state.codex_bridge.send_turn(
            CodexTurnRequest {
                prompt: pending.prompt,
                screen_context_json: Some(pending.screen_context_json),
                images,
            },
            cwd,
        );
        true
    }
}
