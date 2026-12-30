//! Read the actually painted widgets during isolated JIT captures. The host's
//! remote protocol can send input but does not expose its accessibility tree
//! in this build. This observer has no way to invoke any application action.
use super::*;
use serde::Serialize;

#[derive(Serialize)]
struct Node {
    id: String,
    name: String,
    interactive: bool,
    disabled: bool,
    bounds: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    unclipped: Option<[f64; 4]>,
}

fn collect(ui: &WidgetRef, cx: &Cx, id: LiveId, nodes: &mut Vec<Node>) {
    if !ui.visible() {
        return;
    }
    let name = id.to_string();
    let area = ui.area();
    if area.is_valid(cx) && id != LiveId::empty() {
        let rect = area.clipped_rect(cx);
        if rect.size.x > 0. && rect.size.y > 0. {
            let actual = area.rect(cx);
            let clipped =
                (actual.size.x - rect.size.x).abs() > 0.5 || (actual.size.y - rect.size.y).abs() > 0.5;
            nodes.push(Node {
                id: name,
                name: ui.text(),
                interactive: ui.is_interactive(),
                disabled: ui.disabled(cx),
                bounds: [rect.pos.x, rect.pos.y, rect.size.x, rect.size.y],
                unclipped: clipped.then_some([actual.pos.x, actual.pos.y, actual.size.x, actual.size.y]),
            });
        }
    }
    ui.children(&mut |id, child| collect(&child, cx, id, nodes));
}

impl App {
    pub(super) fn observe_controls(&self, cx: &Cx) {
        let Some(root) = std::env::var_os("SOLID_CAPTURE_ROOT") else {
            return;
        };
        let dir = PathBuf::from(root);
        let request = dir.join("inspect.request");
        if !request.is_file() {
            return;
        }
        let mut nodes = Vec::new();
        let target = if self.state.stl_confirmation.is_some() {
            self.ui.widget(cx, ids!(stl_units_modal))
        } else if self.state.close_guard_open {
            self.ui.widget(cx, ids!(close_guard_modal))
        } else if self.quote.open() {
            self.ui.widget(cx, ids!(quote_modal))
        } else if self.documents.open() {
            self.ui.widget(cx, ids!(document_modal))
        } else {
            self.ui.clone()
        };
        collect(&target, cx, LiveId::empty(), &mut nodes);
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
        let need_3d = std::fs::read(&request)
            .is_ok_and(|b| b.starts_with(b"3d"));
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
        let modal = if self.state.stl_confirmation.is_some() {
            "stl_units"
        } else if self.state.close_guard_open {
            "close_guard"
        } else if self.quote.open() {
            "quote"
        } else if self.study.open() {
            "study"
        } else if self.documents.open() {
            "document"
        } else {
            ""
        };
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
            "part_show_all_units": self.state.part_show_all_units,
            "part_count": self.state.graph.as_ref().map_or(0, |g| g.parts.len()),
            "invalid_solids": self.state.graph.as_ref().map_or(0, |g| g.invalid_solids()),
            "modal": modal,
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
    /// Count emitted widget events. No field values, document paths or
    /// simulated selections are included in the interaction record.
    pub(super) fn observe_actions(&self, actions: &Actions) {
        use makepad_widgets::{button::ButtonAction, text_input::TextInputAction};
        if std::env::var_os("SOLID_CAPTURE_ROOT").is_none() {
            return;
        }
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
                        crate::model::CameraView::Orthographic | crate::model::CameraView::Perspective => {
                            "projection"
                        }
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
                eprintln!("[studio-control] {event} {id}");
            }
        }
    }
}
