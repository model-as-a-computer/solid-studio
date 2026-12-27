//! Absolute position track for the assembly section plane.
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    mod.draw.DrawSectionTrack = mod.std.set_type_default() do #(DrawSectionTrack::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn() {
            let p = self.pos * self.rect_size
            let mid = self.rect_size.y * 0.5
            let x = 7.0 + self.fraction * (self.rect_size.x - 14.0)
            let gold = vec3(1.0, 0.74, 0.35)
            let line = 1.0 - smoothstep(1.0, 1.9, abs(p.y - mid))
            let a = max(line, 1.0 - smoothstep(4.7, 5.8, length(p - vec2(x, mid))))
            let color = mix(gold, vec3(0.32, 0.35, 0.42), step(x + 5.0,p.x))
            return vec4(color*a,a)
        }
    }
    mod.widgets.SectionTrackBase = #(SectionTrack::register_widget(vm))
    mod.widgets.SectionTrack = set_type_default() do mod.widgets.SectionTrackBase{
        width: 148, height: 24
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
struct DrawSectionTrack {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    fraction: f32,
}

#[derive(Clone, Debug, Default)]
pub enum SectionAction {
    #[default]
    None,
    Move(f32, bool),
}

#[derive(Script, ScriptHook, Widget)]
pub struct SectionTrack {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[live]
    #[redraw]
    draw_track: DrawSectionTrack,
}

impl SectionTrack {
    pub fn sync(&mut self, cx: &mut Cx, value: f32) {
        if self.draw_track.fraction != value {
            self.draw_track.fraction = value;
            self.draw_track.area().redraw(cx);
        }
    }
}
impl Widget for SectionTrack {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        self.draw_track.draw_abs(cx, rect);
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let area = self.draw_track.area();
        let (x, finished) = match event.hits(cx, area) {
            Hit::FingerDown(fe) => (fe.abs.x, false),
            Hit::FingerMove(fe) => (fe.abs.x, false),
            Hit::FingerUp(fe) => (fe.abs.x, true),
            _ => return,
        };
        let rect = area.rect(cx);
        if rect.size.x <= 14. {
            return;
        }
        let ratio = ((x - rect.pos.x - 7.) / (rect.size.x - 14.) * 100.)
            .round()
            .clamp(1., 99.) as f32
            / 100.;
        cx.widget_action(self.widget_uid(), SectionAction::Move(ratio, finished));
    }
}
