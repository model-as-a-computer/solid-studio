//! The quotation is a read-only view. Neither its cursor nor its quantity
//! is persisted in the design or passed to the manufacturing commands.
use super::*;
use crate::ui_dsl::quote::ROWS;

#[derive(Default)]
pub(super) struct Panel {
    part: Option<String>,
    source: String,
    digest: String,
    project: Option<PathBuf>,
    quantity: String,
    table: Option<String>,
    feedback: String,
}

impl Panel {
    pub(super) fn open(&self) -> bool {
        self.part.is_some()
    }
}

fn presets() -> [(&'static [LiveId], u32); 4] {
    [
        (ids!(quote_20), 20),
        (ids!(quote_200), 200),
        (ids!(quote_2000), 2000),
        (ids!(quote_5000), 5000),
    ]
}

impl App {
    fn quote_start(&self) -> Option<&str> {
        let g = self.state.graph.as_ref()?;
        let id = self.state.selected_part_id.as_str();
        let p = if id.is_empty() {
            g.parts.first()
        } else {
            g.part_by_id(id)
        }?;
        Some(&p.part_id)
    }

    pub(super) fn open_quote(&mut self, cx: &mut Cx) {
        let Some(part) = self.quote_start().map(str::to_owned) else {
            return;
        };
        let Some(g) = self.state.graph.as_ref() else {
            return;
        };
        self.quote = Panel {
            part: Some(part),
            source: g.source_path.clone(),
            digest: g.loaded_source_sha256.clone(),
            project: self.state.active_project_dir.clone(),
            quantity: self.state.batch_qty.to_string(),
            ..Default::default()
        };
        cx.set_key_focus(Area::Empty);
        self.ui
            .text_input(cx, ids!(quote_quantity))
            .set_text(cx, &self.quote.quantity);
        self.sync_quote(cx);
    }

    pub(super) fn close_quote(&mut self, cx: &mut Cx) {
        self.quote = Panel::default();
        cx.set_key_focus(Area::Empty);
        self.ui.view(cx, ids!(quote_modal)).set_visible(cx, false);
        self.ui.redraw(cx);
    }

    pub(super) fn sync_quote(&mut self, cx: &mut Cx) {
        let workspace = self.state.screen != ScreenMode::Hub && self.state.graph.is_some();
        let toggle = self.ui.button(cx, ids!(btn_quote));
        toggle.set_visible(cx, workspace);
        toggle.set_enabled(cx, workspace && self.quote_start().is_some());
        let Some(id) = self.quote.part.as_deref() else {
            return;
        };
        if !workspace
            || self.state.stl_confirmation.is_some()
            || self.state.close_guard_open
            || self.study.open()
            || self.documents.open()
            || self.quote.project != self.state.active_project_dir
            || !self.state.graph.as_ref().is_some_and(|g| {
                self.quote.source == g.source_path && self.quote.digest == g.loaded_source_sha256
            })
        {
            self.close_quote(cx);
            return;
        }
        let Some(sheet) = self.state.quote_sheet(id, &self.quote.quantity) else {
            self.close_quote(cx);
            return;
        };
        self.ui.view(cx, ids!(quote_modal)).set_visible(cx, true);
        let can_step = self.state.graph.as_ref().is_some_and(|g| g.parts.len() > 1);
        for button in [ids!(quote_prev), ids!(quote_next)] {
            self.ui.button(cx, button).set_enabled(cx, can_step);
        }
        if sheet.clipboard != self.quote.table {
            self.quote.feedback.clear();
        }
        self.quote.table = sheet.clipboard;
        self.ui
            .button(cx, ids!(quote_copy))
            .set_enabled(cx, self.quote.table.is_some());
        let hint = if !self.quote.feedback.is_empty() {
            &self.quote.feedback
        } else if self.quote.table.is_some() {
            "复制后可粘贴到 Excel 或 Numbers，保留五种工艺的明细。"
        } else {
            "暂无可复制的报价。"
        };
        for (key, text) in [
            (ids!(lbl_quote_title), sheet.title.as_str()),
            (ids!(lbl_quote_size), &sheet.detail),
            (ids!(lbl_quote_basis), &sheet.basis),
            (ids!(lbl_quote_note), &sheet.note),
            (ids!(lbl_quote_copy), hint),
        ] {
            self.ui.label(cx, key).set_text(cx, text);
        }
        let accent = if sheet.warning {
            vec4(1., 0.78, 0.48, 1.)
        } else {
            vec4(0.55, 0.91, 0.73, 1.)
        };
        Self::style_text_color(cx, &self.ui.widget(cx, ids!(lbl_quote_basis)), accent);
        for (key, n) in presets() {
            Self::style_layer_toggle(
                cx,
                &self.ui.widget(cx, key),
                self.quote.quantity.trim().parse::<u32>() == Ok(n),
            );
        }
        for (keys, row) in ROWS.iter().zip(sheet.rows) {
            for (key, text) in keys[1..].iter().zip([
                row.process,
                row.unit,
                row.lot,
                row.tool,
                row.difference,
                row.condition,
            ]) {
                self.ui.label(cx, key).set_text(cx, &text);
            }
            let (bg, outline) = if row.selected {
                (vec4(0.105, 0.205, 0.197, 1.), vec4(0.24, 0.51, 0.40, 1.))
            } else {
                (vec4(0.145, 0.161, 0.196, 1.), vec4(0.20, 0.22, 0.27, 1.))
            };
            Self::style_box(cx, &self.ui.widget(cx, keys[0]), bg, outline);
        }
    }

    pub(super) fn quote_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if self.ui.button(cx, ids!(quote_close)).clicked(actions) {
            self.close_quote(cx);
            return;
        }
        let input = self.ui.text_input(cx, ids!(quote_quantity));
        let mut changed = false;
        if let Some(value) = input.changed(actions) {
            self.quote.quantity = value;
            changed = true;
        }
        let qty = if self.ui.button(cx, ids!(quote_reset)).clicked(actions) {
            Some(self.state.batch_qty)
        } else {
            presets()
                .into_iter()
                .find_map(|(key, n)| self.ui.button(cx, key).clicked(actions).then_some(n))
        };
        if let Some(n) = qty {
            self.quote.quantity = n.to_string();
            input.set_text(cx, &self.quote.quantity);
            changed = true;
        }
        let prev = self.ui.button(cx, ids!(quote_prev)).clicked(actions);
        if prev || self.ui.button(cx, ids!(quote_next)).clicked(actions) {
            if let (Some(g), Some(id)) = (&self.state.graph, self.quote.part.as_deref()) {
                let Some(i) = g.parts.iter().position(|p| p.part_id == id) else {
                    self.close_quote(cx);
                    return;
                };
                let count = g.parts.len();
                let step = if prev { count - 1 } else { 1 };
                self.quote.part = Some(g.parts[(i + step) % count].part_id.clone());
                changed = true;
            }
        }
        if changed {
            self.sync_quote(cx);
        }
        if self.ui.button(cx, ids!(quote_copy)).clicked(actions) {
            if let Some(text) = self.quote.table.as_deref() {
                self.quote.feedback = match file_menu::copy_text(cx, text) {
                    Ok(()) => "已复制 5 条记录，可粘贴到表格。".into(),
                    Err(_) => "复制失败，请重试。".into(),
                };
                self.sync_quote(cx);
            }
        }
    }

    pub(super) fn quote_event(&mut self, cx: &mut Cx, event: &Event) -> bool {
        if let Event::KeyDown(k) = event {
            if k.key_code == KeyCode::Escape {
                self.close_quote(cx);
                return true;
            }
        }
        if event.requires_visibility()
            || matches!(
                event,
                Event::KeyDown(_)
                    | Event::KeyUp(_)
                    | Event::TextInput(_)
                    | Event::MouseUp(_)
                    | Event::Drop(_)
                    | Event::Drag(_)
            )
        {
            self.ui
                .widget(cx, ids!(quote_modal))
                .handle_event(cx, event, &mut Scope::empty());
            return true;
        }
        false
    }
}
