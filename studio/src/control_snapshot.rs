//! Read the actually painted Makepad widgets for both isolated E2E captures
//! and live Codex screen awareness / interactive region picking.
use super::*;
use crate::screen_capture::{ScreenSelection, UiNode};

pub(crate) fn collect_ui_nodes(ui: &WidgetRef, cx: &Cx, id: LiveId, nodes: &mut Vec<UiNode>) {
    if !ui.visible() {
        return;
    }
    let name = id.to_string();
    // Never include the screen picker overlay itself when inspecting the underlying app UI.
    if name == "screen_picker_overlay" {
        return;
    }
    let area = ui.area();
    if area.is_valid(cx) && id != LiveId::empty() {
        let rect = area.clipped_rect(cx);
        if rect.size.x > 0. && rect.size.y > 0. {
            let actual = area.rect(cx);
            let clipped = (actual.size.x - rect.size.x).abs() > 0.5
                || (actual.size.y - rect.size.y).abs() > 0.5;
            nodes.push(UiNode {
                id: name,
                name: ui.text(),
                interactive: ui.is_interactive(),
                disabled: ui.disabled(cx),
                bounds: [rect.pos.x, rect.pos.y, rect.size.x, rect.size.y],
                unclipped: clipped
                    .then_some([actual.pos.x, actual.pos.y, actual.size.x, actual.size.y]),
            });
        }
    }
    ui.children(&mut |id, child| collect_ui_nodes(&child, cx, id, nodes));
}

impl App {
    pub(crate) fn active_modal_widget(&self, cx: &Cx) -> Option<(String, WidgetRef)> {
        if self.state.stl_confirmation.is_some() {
            Some(("stl_units".into(), self.ui.widget(cx, ids!(stl_units_modal))))
        } else if self.state.close_guard_open {
            Some(("close_guard".into(), self.ui.widget(cx, ids!(close_guard_modal))))
        } else if self.agent_setup_open {
            Some(("agent_setup".into(), self.ui.widget(cx, ids!(agent_setup_modal))))
        } else if self.quote.open() {
            Some(("quote".into(), self.ui.widget(cx, ids!(quote_modal))))
        } else if self.study.open() {
            Some(("study".into(), self.ui.widget(cx, ids!(study_modal))))
        } else if self.documents.open() {
            Some(("document".into(), self.ui.widget(cx, ids!(document_modal))))
        } else {
            None
        }
    }

    pub(crate) fn snapshot_visible_ui(&self, cx: &Cx) -> Vec<UiNode> {
        let mut nodes = Vec::new();
        let target = self
            .active_modal_widget(cx)
            .map(|(_, w)| w)
            .unwrap_or_else(|| self.ui.clone());
        collect_ui_nodes(&target, cx, LiveId::empty(), &mut nodes);
        nodes
    }

    pub(crate) fn build_codex_screen_context(
        &self,
        cx: &Cx,
        selections: &[ScreenSelection],
    ) -> serde_json::Value {
        let nodes = self.snapshot_visible_ui(cx);
        let ctx = self.state.context();
        let mut zoom_ids: Vec<String> = ctx.ids.into_iter().collect();
        zoom_ids.sort();
        let modal = self
            .active_modal_widget(cx)
            .map(|(m, _)| m)
            .unwrap_or_default();

        let clipped_widgets: Vec<&UiNode> = nodes
            .iter()
            .filter(|n| n.unclipped.is_some() && !n.name.trim().is_empty())
            .take(12)
            .collect();

        let active_part = self.state.active_part().map(|p| {
            serde_json::json!({
                "part_id": p.part_id,
                "display_name": p.display_name,
                "process": p.assigned_process.display_label(),
                "volume_cm3": (p.metrics.volume_cm3 * 100.0).round() / 100.0,
                "printable_solid": p.metrics.printable_solid(),
                "dims_mm": p.metrics.bbox_size_mm,
            })
        });

        let parts_brief: Vec<serde_json::Value> = self
            .state
            .graph
            .as_ref()
            .map(|g| {
                g.parts
                    .iter()
                    .take(64)
                    .map(|p| {
                        serde_json::json!({
                            "id": p.part_id,
                            "proc": p.assigned_process.short_tag(),
                            "ok": p.metrics.printable_solid(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        serde_json::json!({
            "window_logical_size": [self.layout.width.max(1440.0), self.last_window_height.max(900.0)],
            "screen": format!("{:?}", self.state.screen),
            "modal": modal,
            "top_stage": format!("{:?}", self.state.top_stage),
            "import_panel": format!("{:?}", self.state.brief.view.panel),
            "zoom_level": ctx.level,
            "zoom_title": ctx.title,
            "zoom_sibling": self.state.zoom_sibling_status(),
            "zoom_ids_count": zoom_ids.len(),
            "selected_part_id": self.state.selected_part_id,
            "selected_part_ids_3d": self.state.subsystem_selecting().then_some(&self.state.sub_editor.selected),
            "active_part": active_part,
            "parts": parts_brief,
            "expanded_unit_id": self.state.expanded_unit_id,
            "adapt_scope": format!("{:?}", self.state.adapt_scope),
            "adapt_sub_tab": format!("{:?}", self.state.adapt_sub_tab),
            "adapt_process": format!("{:?}", self.state.adapt_process),
            "mold_sub_mode": format!("{:?}", self.state.mold.sub_mode),
            "cnc_sub_mode": format!("{:?}", self.state.cnc.sub_mode),
            "sla_sub_mode": format!("{:?}", self.state.sla.sub_mode),
            "ship_view": format!("{:?}", self.state.ship_view_mode),
            "batch_qty": self.state.batch_qty,
            "assembly_name": self.state.graph.as_ref().map(|g| g.assembly_name.as_str()).unwrap_or(""),
            "source_path": self.state.graph.as_ref().map(|g| g.source_path.as_str()).unwrap_or(""),
            "part_count": self.state.graph.as_ref().map_or(0, |g| g.parts.len()),
            "invalid_solids": self.state.graph.as_ref().map_or(0, |g| g.invalid_solids()),
            "unit_tco": self.state.unit_budget_label(),
            "tooling_budget": self.state.tooling_budget_label(),
            "engine_error": self.state.engine_error_text(),
            "receipts": self.state.receipts,
            "recent_actions": self.recent_actions,
            "clipped_text_widgets": clipped_widgets,
            "selections": selections,
        })
    }

    pub(super) fn observe_controls(&self, cx: &Cx) {
        let Some(root) = std::env::var_os("SOLID_CAPTURE_ROOT") else {
            return;
        };
        let dir = PathBuf::from(root);
        let request = dir.join("inspect.request");
        if !request.is_file() {
            return;
        }
        let nodes = self.snapshot_visible_ui(cx);
        let vp_bounds = nodes
            .iter()
            .find(|n| n.id == "viewport_3d")
            .map(|n| n.bounds)
            .unwrap_or([0.0, 0.0, 1000.0, 700.0]);
        let blocked: Vec<[f64; 4]> = nodes
            .iter()
            .filter(|n| {
                n.interactive
                    && !matches!(n.id.as_str(), "viewport_3d" | "main_window" | "body")
                    && !(n.bounds[2] >= vp_bounds[2] * 0.85 && n.bounds[3] >= vp_bounds[3] * 0.85)
            })
            .map(|n| n.bounds)
            .collect();
        let need_3d = std::fs::read(&request).is_ok_and(|b| b.starts_with(b"3d"));
        let (parts_3d, zoom_settled) = self
            .ui
            .widget(cx, ids!(viewport_3d))
            .borrow::<SolidViewport3D>()
            .map(|vp| {
                let pts = if need_3d {
                    vp.capture_part_targets(&blocked)
                } else {
                    Vec::new()
                };
                (pts, vp.is_zoom_settled())
            })
            .unwrap_or_else(|| (Vec::new(), true));
        let ctx = self.state.context();
        let mut zoom_ids: Vec<String> = ctx.ids.into_iter().collect();
        zoom_ids.sort();
        let modal = self
            .active_modal_widget(cx)
            .map(|(m, _)| m)
            .unwrap_or_default();
        let scene_state = serde_json::json!({
            "screen": format!("{:?}", self.state.screen),
            "top_stage": format!("{:?}", self.state.top_stage),
            "import_panel": format!("{:?}", self.state.brief.view.panel),
            "zoom_level": ctx.level,
            "zoom_title": ctx.title,
            "zoom_ids": zoom_ids,
            "zoom_busy": self.state.brief.busy(),
            "zoom_settled": zoom_settled,
            "zoom_sibling": self.state.zoom_sibling_status(),
            "brief_message": self.state.brief.message,
            "selected_part_id": self.state.selected_part_id,
            "selected_part_ids_3d": self.state.subsystem_selecting().then_some(&self.state.sub_editor.selected),
            "expanded_unit_id": self.state.expanded_unit_id,
            "adapt_scope": format!("{:?}", self.state.adapt_scope),
            "adapt_sub_tab": format!("{:?}", self.state.adapt_sub_tab),
            "adapt_process": format!("{:?}", self.state.adapt_process),
            "mold_sub_mode": format!("{:?}", self.state.mold.sub_mode),
            "cnc_sub_mode": format!("{:?}", self.state.cnc.sub_mode),
            "sla_sub_mode": format!("{:?}", self.state.sla.sub_mode),
            "ship_view": format!("{:?}", self.state.ship_view_mode),
            "surface_open": self.surface.is_some(),
            "ai_open": self.state.ai_open,
            "left_open": self.state.left_open,
            "fullscreen": self.state.fullscreen,
            "batch_qty": self.state.batch_qty,
            "color_mode": self.state.graph.as_ref().map(|g| format!("{:?}", g.color_mode)),
            "fea_load_kg": self.state.fea_load_kg,
            "part_show_all_units": self.state.part_show_all_units,
            "part_count": self.state.graph.as_ref().map_or(0, |g| g.parts.len()),
            "invalid_solids": self.state.graph.as_ref().map_or(0, |g| g.invalid_solids()),
            "modal": modal,
            "agent_runtime": self.state.codex_bridge.active_runtime_name(),
            "agent_model": self.state.codex_bridge.model,
            "octos_profile": self.state.codex_bridge.octos_profile,
            "parts_3d": parts_3d,
        });
        if let Ok(sbytes) = serde_json::to_vec(&scene_state) {
            let stmp = dir.join("scene_state.tmp");
            if std::fs::write(&stmp, sbytes).is_ok() {
                let _ = std::fs::rename(stmp, dir.join("scene_state.json"));
            }
        }
        let _ = std::fs::remove_file(request);
        if let Ok(data) = serde_json::to_vec(&nodes) {
            let next = dir.join("inspected.tmp");
            if std::fs::write(&next, data).is_ok() {
                let _ = std::fs::rename(next, dir.join("inspected.json"));
            }
        }
    }
}

fn widget_name(root: &WidgetRef, uid: WidgetUid) -> Option<String> {
    let mut found = None;
    root.children(&mut |id, child| {
        if found.is_some() {
            return;
        }
        if child.widget_uid() == uid {
            found = Some(id.to_string());
        } else if child.visible() {
            found = widget_name(&child, uid);
        }
    });
    found
}

impl App {
    /// Record emitted widget events both into the lightweight in-memory recent-action
    /// ring buffer (for Codex context) and to stderr when `SOLID_CAPTURE_ROOT` is set.
    pub(super) fn observe_actions(&mut self, actions: &Actions) {
        use makepad_widgets::{button::ButtonAction, text_input::TextInputAction};
        let log_capture = std::env::var_os("SOLID_CAPTURE_ROOT").is_some();
        for action in actions {
            let Some(a) = action.as_widget_action() else {
                continue;
            };
            let event = if matches!(a.cast::<ButtonAction>(), ButtonAction::Clicked(_)) {
                "click"
            } else if matches!(a.cast::<TextInputAction>(), TextInputAction::KeyFocus) {
                "focus"
            } else if matches!(a.cast::<TextInputAction>(), TextInputAction::Changed(_)) {
                "change"
            } else if matches!(a.cast::<SectionAction>(), SectionAction::Move(..)) {
                "section"
            } else if matches!(a.cast::<TcoChartAction>(), TcoChartAction::BatchSelected(_)) {
                "quantity"
            } else if matches!(a.cast::<TcoChartAction>(), TcoChartAction::MixSelected(..)) {
                "frontier"
            } else {
                match a.cast::<Viewport3DAction>() {
                    Viewport3DAction::CameraView(view) => match view {
                        crate::model::CameraView::Home => "reset",
                        crate::model::CameraView::Orthographic
                        | crate::model::CameraView::Perspective => "projection",
                        _ => "viewcube",
                    },
                    Viewport3DAction::CameraChanged { .. } => "camera",
                    Viewport3DAction::PartClicked {
                        double_click: true, ..
                    } => "open",
                    Viewport3DAction::PartClicked { .. } => "pick",
                    Viewport3DAction::BeadLayerChanged { .. } => "fdm",
                    Viewport3DAction::SlaLayerChanged { .. } => "resin",
                    Viewport3DAction::MotionFrame(_) => "joint",
                    Viewport3DAction::SnapFrame(_) => "clip",
                    Viewport3DAction::WallPicked { .. } => "load",
                    Viewport3DAction::GateMoved { finished: true, .. } => "gate",
                    Viewport3DAction::SpatialPinDropped { .. } => "pin",
                    _ => continue,
                }
            };
            if let Some(id) = widget_name(&self.ui, a.widget_uid) {
                if log_capture {
                    eprintln!("[studio-control] {event} {id}");
                }
                if event != "camera" && event != "change" {
                    let entry = format!("{event} {id}");
                    if self.recent_actions.back().map(String::as_str) != Some(entry.as_str()) {
                        self.recent_actions.push_back(entry);
                        while self.recent_actions.len() > 12 {
                            self.recent_actions.pop_front();
                        }
                    }
                }
            }
        }
    }
}
