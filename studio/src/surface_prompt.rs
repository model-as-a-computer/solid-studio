//! ADR-03. A real surface hit is a proposal until the user chooses a
//! constraint. Reprojection follows part motion and viewport changes.
use super::*;
use solid_geometry::Region;

pub(super) struct Proposal {
    part: String,
    source: String,
    revision: String,
    point: [f32; 3],
    radius: f32,
}

impl Proposal {
    fn current(&self, s: &StudioState) -> bool {
        s.screen == ScreenMode::Workspace
            && s.top_stage == TopStage::Import
            && s.selected_part_id == self.part
            && s.graph.as_ref().is_some_and(|g| g.source_path == self.source)
            && self.revision == s.engineering_fingerprint()
    }
}

const WIDTH: f32 = 238.;
const HEIGHT: f32 = 118.;

fn placement([x, y, w, h]: [f32; 4]) -> ([f32; 2], [f32; 4]) {
    let right = x < w * 0.5;
    let left = if right {
        (x + 66.).min(w - WIDTH - 10.)
    } else {
        (x - 66. - WIDTH).max(10.)
    };
    let end = if right { left } else { left + WIDTH };
    let ideal = if y < h * 0.5 { y + 28. } else { y - HEIGHT - 28. };
    let top = ideal.clamp(42., h - HEIGHT - 52.);
    ([left, top], [x, y, end, top + HEIGHT * 0.5])
}

impl App {
    pub(super) fn preview_surface(&mut self, cx: &mut Cx, part: String, point: [f32; 3]) {
        let Some(g) = &self.state.graph else {
            return;
        };
        let radius = self.state.spatial_radius_mm;
        self.surface = Some(Proposal {
            part: part.clone(),
            point,
            radius,
            source: g.source_path.clone(),
            revision: self.state.engineering_fingerprint(),
        });
        self.ui.text_input(cx, ids!(surface_note)).set_text(cx, "");
        let tag = truncate_label(&part, 18);
        let point = point.map(|x| if x.abs() < 0.005 { 0. } else { x });
        self.ui
            .label(cx, ids!(surface_anchor))
            .set_text(cx, &format!("@{tag}  ·  R{radius:.1} mm"));
        self.ui.label(cx, ids!(surface_position)).set_text(
            cx,
            &format!("X {:.2}     Y {:.2}     Z {:.2} mm", point[0], point[1], point[2]),
        );
    }

    pub(super) fn dismiss_surface(&mut self, cx: &mut Cx) {
        self.surface = None;
        if cx.has_key_focus(self.ui.widget(cx, ids!(surface_note)).area()) {
            cx.set_key_focus(Area::Empty);
        }
        self.ui.view(cx, ids!(surface_prompt)).set_visible(cx, false);
        let vp = self.ui.widget(cx, ids!(viewport_3d));
        if let Some(mut viewport) = vp.borrow_mut::<SolidViewport3D>() {
            viewport.prompt_link = None;
        };
    }

    pub(super) fn sync_surface(&mut self, cx: &mut Cx) {
        if self.surface.is_none() {
            return;
        }
        if self.surface.as_ref().is_some_and(|d| d.current(&self.state))
            && !self.state.close_guard_open
            && !self.documents.open()
            && !self.study.open()
        {
            self.position_surface(cx);
        } else {
            self.dismiss_surface(cx);
        }
    }

    pub(super) fn position_surface(&mut self, cx: &mut Cx) {
        let Some(d) = &self.surface else {
            return;
        };
        let vp = self.ui.widget(cx, ids!(viewport_3d));
        let Some(mut viewport) = vp.borrow_mut::<SolidViewport3D>() else {
            return;
        };
        let Some(at) = viewport.surface_screen(&d.part, d.point) else {
            drop(viewport);
            self.dismiss_surface(cx);
            return;
        };
        let ([left, top], line) = placement(at);
        viewport.prompt_link = Some(line);
        drop(viewport);
        let panel = self.ui.widget(cx, ids!(surface_prompt));
        if let Some(mut view) = panel.borrow_mut::<View>() {
            view.walk.margin.left = left as f64;
            view.walk.margin.top = top as f64;
        }
        panel.set_visible(cx, true);
        panel.redraw(cx);
    }

    pub(super) fn surface_action(&mut self, cx: &mut Cx, actions: &Actions) -> bool {
        let Some(d) = self.surface.as_ref() else {
            return false;
        };
        if self.ui.button(cx, ids!(surface_close)).clicked(actions) {
            self.dismiss_surface(cx);
            return true;
        }
        let options = [
            (ids!(surface_lock), Region::Interface),
            (ids!(surface_avoid), Region::Avoid),
            (ids!(surface_grow), Region::Grow),
            (ids!(surface_preserve), Region::Preserve),
            (ids!(surface_pin), Region::Note),
        ];
        let Some((_, kind)) = options
            .into_iter()
            .find(|(id, _)| self.ui.button(cx, *id).clicked(actions))
        else {
            return false;
        };
        if d.current(&self.state) {
            let note = self.ui.text_input(cx, ids!(surface_note)).text();
            let (brush, radius) = (self.state.datum_lock.brush, self.state.spatial_radius_mm);
            self.state.datum_lock.brush = kind;
            self.state.spatial_radius_mm = d.radius;
            self.state.drop_spatial_comment_pin(&d.part, d.point, Some(&note));
            self.state.datum_lock.brush = brush;
            self.state.spatial_radius_mm = radius;
        } else {
            self.state.push_receipt("选中件或设计已变化，请重新点选表面");
        }
        self.dismiss_surface(cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prompt_fits_viewport_and_ends_on_the_glass() {
        for w in [260., 460., 800., 1200.] {
            for h in [222., 320., 780.] {
                for x in [5., w * 0.5, w - 4.] {
                    for y in [4., h * 0.5, h - 4.] {
                        let ([l, t], [a, b, c, d]) = placement([x, y, w, h]);
                        assert!(l >= 10. && t >= 42. && l + WIDTH <= w - 10. && t + HEIGHT <= h - 52.);
                        assert_eq!([a, b], [x, y]);
                        assert!((c == l || c == l + WIDTH) && d == t + HEIGHT * 0.5);
                    }
                }
            }
        }
    }
}
