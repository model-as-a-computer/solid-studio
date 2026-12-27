//! The field renderer and the picking ray use the same affine transform.
//! Gate anchors always refer to input triangles, never the display subdivision.
use super::*;
use crate::state::{FillField, FillPreview};
use std::sync::Arc;

fn local(p: [f32; 3], origin: [f32; 3], scale: f32) -> [f32; 3] {
    [
        (p[0] - origin[0]) / scale,
        (p[2] - origin[2]) / scale,
        (origin[1] - p[1]) / scale,
    ]
}

fn diff(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

// Show the intersection in the part's normalized display space. Keeping
// a fixed display linewidth independent of the analysis mesh avoids fat
// bands on large triangles. This width is never a physical measurement.
fn trace_distance(q: [f32; 3], a: [f32; 3], b: [f32; 3], normal: [f32; 3]) -> f32 {
    let tangent = cross3(diff(b, a), normal);
    let length = vec3_len(tangent);
    if length < 1e-10 {
        return 2.;
    }
    dot3(diff(q, a), tangent) / (length * 0.012)
}

type Meeting = solid_moldflow::surface_fill::Meeting;

/// Consume only this triangle's traces, keeping the following cell intact.
/// A partial junction cannot support a three-way fan.
fn cell_traces<'a>(pending:&mut &'a [Meeting], cell:usize) -> &'a [Meeting] {
    let n=pending.iter().take_while(|line|line.triangle==cell).count();
    let (lines,tail)=pending.split_at(n);
    *pending=tail;
    lines
}

#[test]
fn meeting_pair_does_not_consume_the_next_cell() {
    let line=|triangle|Meeting{triangle,gates:[0,1],endpoints_mm:[[0.;3];2]};
    let data=[line(1),line(1),line(2)];
    let mut pending=data.as_slice();
    assert!(cell_traces(&mut pending,0).is_empty());
    assert_eq!(cell_traces(&mut pending,1).len(),2);
    assert_eq!(cell_traces(&mut pending,2),&data[2..]);
    assert!(pending.is_empty());
}

impl SolidViewport3D {
    pub(super) fn sync_fill(&mut self, cx: &mut Cx, preview: Option<&Arc<FillPreview>>, field: FillField) {
        let Some(p) = preview else {
            self.flow_preview = None;
            self.flow_geom = None;
            return;
        };
        if self.flow_field == field && self.flow_preview.as_ref().is_some_and(|old| Arc::ptr_eq(old, p)) {
            return;
        }
        let (min, max, _) = p.range(field);
        let channel = match field {
            FillField::Arrival => 0,
            FillField::Temperature => 1,
            FillField::Pressure => 2,
            FillField::VentReview | FillField::Meetings => 0,
        };
        let solution = p.selected();
        let total = solution.metrics.arrival_max_s as f32;
        let mut v = Vec::with_capacity(24 * p.surface.triangles.len());
        let mut indices = Vec::with_capacity(3 * p.surface.triangles.len());
        let mut traces = solution.fronts.meetings.as_slice();
        if !total.is_finite() || total<=0. || solution.scalars.len()!=p.surface.nodes.len()
            || p.surface.triangles.iter().flatten().any(|&i| i as usize >= p.surface.nodes.len()) {
            self.flow_preview=None;
            self.flow_geom=None;
            return;
        }
        let to_local = |point| local(point, self.active_origin_mm, self.active_part_mm_per_unit);
        for (cell, tri) in p.surface.triangles.iter().enumerate() {
            let points = tri.map(|i| {
                local(
                    p.surface.nodes[i as usize],
                    self.active_origin_mm,
                    self.active_part_mm_per_unit,
                )
            });
            let [a, b, c] = points;
            let cr = cross3(
                [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
            );
            let n = cr.map(|x| x / vec3_len(cr).max(1e-12));
            let mut emit = |q: [f32; 3], value: f32, time: f32| {
                indices.push((v.len() / 8) as u32);
                v.extend_from_slice(&[q[0], q[1], q[2], value, n[0], n[1], n[2], time / total]);
            };
            if field == FillField::Meetings {
                let times = tri.map(|i| solution.scalars[i as usize][0]);
                let lines=cell_traces(&mut traces,cell);
                if let [first,_,_] = lines {
                    // Three fronts. Draw a fan around their shared junction
                    // and preserve the original triangle's arrival plane.
                    let center = to_local(first.endpoints_mm[1]);
                    let mut sum = 0.;
                    for j in 0..3 {
                        let u = points[(j + 1) % 3];
                        let w = points[(j + 2) % 3];
                        sum += times[j] * vec3_len(cross3(diff(u, center), diff(w, center)));
                    }
                    let at = sum / vec3_len(cr).max(1e-12);
                    for (j, line) in lines.iter()
                        .enumerate()
                    {
                        let cut = to_local(line.endpoints_mm[0]);
                        for k in [j, (j + 1) % 3] {
                            emit(points[k], trace_distance(points[k], cut, center, n), times[k]);
                        }
                        emit(center, 0., at);
                    }
                } else if let [first] = lines {
                    let [x, y] = first.endpoints_mm.map(to_local);
                    for (q, t) in points.into_iter().zip(times) {
                        emit(q, trace_distance(q, x, y, n), t);
                    }
                } else {
                    for (q,t) in points.into_iter().zip(times) { emit(q,2.,t); }
                }
            } else {
                for (j, &i) in tri.iter().enumerate() {
                    let row = solution.scalars[i as usize];
                    let value = (row[channel] - min) / (max - min).max(1e-8);
                    emit(points[j], value, row[0]);
                }
            }
        }
        let geom = self.flow_geom.get_or_insert_with(|| Geometry::new(cx));
        geom.update(cx, indices, v);
        self.flow_preview = Some(p.clone());
        self.flow_field = field;
    }
    pub(super) fn draw_fill(&mut self, cx: &mut Cx2d, t: f32) {
        let geom = self.flow_geom.as_ref().or(self.active_part_geom.as_ref());
        if let Some(g) = geom {
            self.draw_solid.model = Mat4f::identity();
            self.draw_solid.u_color = vec4(0.5, 0.58, 0.68, 1.);
            self.draw_solid.u_flags = if self.flow_geom.is_some() {
                vec4(4., 0., 2., 0.)
            } else {
                vec4(0., 0., 0., 0.)
            };
            self.draw_solid.u_cut = vec4(0., 10., 0., 0.);
            let layer = match self.flow_field {
                FillField::Meetings => 1.,
                FillField::VentReview => 2.,
                _ => 0.,
            };
            self.draw_solid.u_extra = vec4(t, layer, 0., 0.);
            self.draw_solid.draw(cx, g);
        }
    }
    pub(super) fn draw_fill_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        let Some(p) = self.flow_preview.as_ref() else {
            return;
        };
        let t = self.mold_state.phase_t;
        let (min, max, unit) = p.range(self.flow_field);
        let ox = rect.pos.x as f32;
        let oy = rect.pos.y as f32;
        let mut labels = vec![];
        let v = &mut self.draw_vec;
        v.begin();
        let r = p.selected();
        let m = &r.metrics;
        let lx = ox + 14.;
        let ly = oy + rect.size.y as f32 - 126.;
        draw_legend_box(v, lx, ly, 248., 66.);
        let kind = match self.flow_field {
            FillField::Arrival => "到达时间",
            FillField::Temperature => "前沿温度",
            FillField::Pressure => "终态腔压",
            FillField::Meetings => "汇合线",
            FillField::VentReview => "晚填",
        };
        labels.push((
            lx + 10.,
            ly + 8.,
            match self.flow_field {
                FillField::Meetings => format!("G{} · {kind} {max:.2} mm · 红线", p.layout.selected),
                FillField::VentReview => {
                    format!("G{} · {kind} {min:.3}–{max:.3} s · 橙至红", p.layout.selected)
                }
                _ => format!("G{} · {kind} · {min:.2} – {max:.2} {unit}", p.layout.selected),
            },
            0x83eeef,
            8.,
        ));
        labels.push((
            lx + 10.,
            ly + 26.,
            format!(
                "表面 {:.1}% · {:.3} s · 锁模 {:.2} t",
                p.percentage(t),
                m.arrival_max_s * t as f64,
                m.clamp_t
            ),
            0xd4d8e4,
            7.6,
        ));
        labels.push((
            lx + 10.,
            ly + 44.,
            if self.flow_field == FillField::VentReview {
                "V 标出末填点（含背面）· 旋转查看".into()
            } else {
                "拖动编号圆点调整浇口 · 其余区域旋转".into()
            },
            0xd4d8e4,
            7.6,
        ));
        if self.flow_field == FillField::VentReview {
            // The last point may be on the back. Keep leaders in screen
            // space and always make the depth-independent markers explicit.
            let mut places: Vec<(f32, f32)> = Vec::new();
            for (i, zone) in r.fronts.vent_review.iter().take(16).enumerate() {
                let q = local(zone.point_mm, self.active_origin_mm, self.active_part_mm_per_unit);
                let Some((x, y, _)) = project_to_screen(q, view, proj, rect) else {
                    continue;
                };
                let w = rect.size.x as f32;
                let h = rect.size.y as f32;
                if !(ox + 5. ..ox + w - 5.).contains(&x) || !(oy + 36. ..oy + h - 35.).contains(&y) {
                    continue;
                }
                let right = if x > ox + w * 0.5 { 1. } else { -1. };
                let down = if y > oy + h * 0.5 { 1. } else { -1. };
                let mut choice = None;
                for (k, l) in [(1., 1.), (1., -1.), (-1., 1.), (-1., -1.), (1.8, 0.), (-1.8, 0.)] {
                    let a = x + 35. * right * k;
                    let b = y + 24. * down * l;
                    if !(ox + 20. ..ox + w - 20.).contains(&a)
                        || !(oy + 46. ..oy + h - 52.).contains(&b)
                        || (a < lx + 269. && b > ly - 15. && b < ly + 81.)
                    {
                        continue;
                    }
                    if places
                        .iter()
                        .any(|(u, w)| (a - u).abs() < 38. && (b - w).abs() < 23.)
                    {
                        continue;
                    }
                    choice = Some((a, b));
                    break;
                }
                let hue = if t * m.arrival_max_s as f32 >= zone.arrival_s {
                    0xff845b
                } else {
                    0xf5bf78
                };
                v.clear();
                v.circle(x, y, 4.);
                v.set_color_hex(0x322228, 0.95);
                v.fill();
                v.clear();
                v.circle(x, y, 4.);
                v.set_color_hex(hue, 1.0);
                v.stroke(1.65);
                if let Some((a, b)) = choice {
                    places.push((a, b));
                    v.clear();
                    v.move_to(x, y);
                    v.line_to(a, b);
                    v.set_color_hex(hue, 0.96);
                    v.stroke(1.5);
                    v.clear();
                    v.rounded_rect(a - 16., b - 10., 32., 20., 5.);
                    v.set_color_hex(0x331e22, 0.98);
                    v.fill();
                    v.clear();
                    v.rounded_rect(a - 16., b - 10., 32., 20., 5.);
                    v.set_color_hex(hue, 0.95);
                    v.stroke(1.);
                    labels.push((
                        a - if i < 9 { 6.5 } else { 10. },
                        b - 5.6,
                        format!("V{}", i + 1),
                        0xffdfcc,
                        8.4,
                    ));
                }
            }
        }
        for (i, g) in p.gates().iter().enumerate() {
            let q = local(g.point_mm, self.active_origin_mm, self.active_part_mm_per_unit);
            if let Some((x, y, _)) = project_to_screen(q, view, proj, rect) {
                if x < ox + 8.
                    || x > ox + rect.size.x as f32 - 8.
                    || y < oy + 37.
                    || y > oy + rect.size.y as f32 - 24.
                {
                    continue;
                }
                let open = g.delay_s <= t * m.arrival_max_s as f32;
                v.clear();
                v.circle(x, y, 12.);
                v.set_color_hex(if open { 0x112733 } else { 0x67522a }, 0.99);
                v.fill();
                v.clear();
                v.circle(x, y, 12.);
                v.set_color_hex(if open { 0x64f9e5 } else { 0xf5c542 }, 1.);
                v.stroke(2.);
                labels.push((x - 3.6, y - 6., (i + 1).to_string(), 0xffffff, 9.3));
            }
        }
        v.end(cx);
        self.flush_labels(cx, labels);
    }
    pub(super) fn gate_near(&self, abs: Vec2d) -> Option<usize> {
        if self.scene_mode != SceneMode::Mold3D || self.mold_state.sub_mode != MoldSubMode::Moldflow {
            return None;
        }
        let preview = self.flow_preview.as_ref()?;
        let view = self.cam.view();
        let proj = self
            .cam
            .projection((self.last_rect.size.x / self.last_rect.size.y) as f32);
        let mut best = 17.;
        let mut index = None;
        for (i, g) in preview.gates().iter().enumerate() {
            let q = local(g.point_mm, self.active_origin_mm, self.active_part_mm_per_unit);
            if let Some((x, y, _)) = project_to_screen(q, &view, &proj, self.last_rect) {
                let d = (abs.x as f32 - x).hypot(abs.y as f32 - y);
                if d < best {
                    best = d;
                    index = Some(i);
                }
            }
        }
        index
    }
    fn gate_face(&self, abs: Vec2d) -> Option<(usize, [f32; 3])> {
        let preview = self.flow_preview.as_ref()?;
        if !self.last_rect.contains(abs) {
            return None;
        }
        let view = self.cam.view();
        let proj = self
            .cam
            .projection((self.last_rect.size.x / self.last_rect.size.y) as f32);
        let (origin, dir) = screen_ray(abs, self.last_rect, &view, &proj)?;
        let [x, y, z] = self.active_origin_mm;
        let k = self.active_part_mm_per_unit;
        let ray = [origin[0] * k + x, y - origin[2] * k, z + origin[1] * k];
        let delta = [dir[0], -dir[2], dir[1]];
        let mut nearest = f32::INFINITY;
        let mut hit = None;
        for (i, [a, b, c]) in preview.surface.original.iter().enumerate() {
            if let Some(t) = ray_triangle(ray, delta, *a, *b, *c) {
                if t > 0. && t < nearest {
                    nearest = t;
                    hit = Some((i, std::array::from_fn(|j| ray[j] + t * delta[j])));
                }
            }
        }
        hit
    }
    pub(super) fn emit_gate(&mut self, cx: &mut Cx, gate: usize, abs: Vec2d, finished: bool) {
        let Some(p) = &self.flow_preview else {
            return;
        };
        let hit = self.gate_face(abs);
        cx.widget_action(
            self.widget_uid(),
            Viewport3DAction::GateMoved {
                key: p.key.clone(),
                gate,
                hit,
                finished,
            },
        );
        self.area.redraw(cx);
    }
}

// A separate camera and geometry buffer belong to the read-only study
// viewport. Switching fields does not modify a live gate or a cost basis.
use solid_moldflow::openfoam::recording::comparison::Preview as ToolPreview;
pub(super) struct Recording {
    preview: Option<Arc<ToolPreview>>,
    study: Arc<solid_moldflow::openfoam::recording::Study>,
    candidate: usize,
    channel: usize,
    pub(super) phase: f32,
}

impl SolidViewport3D {
    pub(crate) fn clear_recording(&mut self) {
        self.recording = None;
        self.flow_geom = None;
    }

    pub(crate) fn show_recording(
        &mut self,
        cx: &mut Cx,
        study: &Arc<solid_moldflow::openfoam::recording::Study>,
        preview: Option<&Arc<ToolPreview>>,
        candidate: usize,
        channel: usize,
        phase: f32,
        reset: bool,
    ) {
        let new_study = self
            .recording
            .as_ref()
            .is_none_or(|r| !Arc::ptr_eq(&r.study, study));
        if new_study || reset {
            self.cam = OrbitCam {
                yaw: -0.36,
                pitch: 0.72,
                distance: 5.95,
                pan_y: 0.,
                pan_x: 0.,
            };
            self.cam_animating = false;
        }
        let rebuild = new_study
            || self.recording.as_ref().is_none_or(|r| {
                r.candidate != candidate
                    || r.channel != channel
                    || r.preview.as_ref().map(Arc::as_ptr) != preview.map(Arc::as_ptr)
            });
        if rebuild {
            let origin = std::array::from_fn(|i| (study.minimum_mm[i] + study.maximum_mm[i]) / 2.);
            let scale = (0..3)
                .map(|i| study.maximum_mm[i] - study.minimum_mm[i])
                .fold(0_f32, f32::max)
                / 2.85;
            self.active_origin_mm = origin;
            self.active_part_mm_per_unit = scale;
            // Keep the camera orientation and millimetres per pixel when
            // comparing the registered tooling against the archived mesh.
            let (plot, total, xyz) = if let Some(model) = preview {
                (
                    &model.fields[candidate],
                    model.solutions[candidate].metrics.arrival_max_s as f32,
                    &model.tool.xyz_mm,
                )
            } else {
                (
                    &study.fields[candidate],
                    study.report.candidates[candidate].fill_time_s as f32,
                    &study.xyz_mm,
                )
            };
            let [lo, hi] = plot.extent[channel];
            let mut vertices = Vec::with_capacity(xyz.len() * 8);
            let mut indices = Vec::with_capacity(xyz.len());
            for (i, tri) in xyz.chunks_exact(3).enumerate() {
                let points = [tri[0], tri[1], tri[2]].map(|point| local(point, origin, scale));
                let [a, b, c] = points;
                let cross = cross3(
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                    [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                );
                let n = cross.map(|x| x / vec3_len(cross).max(1e-12));
                for (j, p) in points.iter().enumerate() {
                    let row = plot.values[i * 3 + j];
                    let t = if row[0] < 0. {
                        2.
                    } else {
                        (row[0] / total).clamp(0., 1.)
                    };
                    let value = ((row[channel] - lo) / (hi - lo).max(1e-9)).clamp(0., 1.);
                    indices.push((i * 3 + j) as u32);
                    vertices.extend_from_slice(&[p[0], p[1], p[2], value, n[0], n[1], n[2], t]);
                }
            }
            let geometry = self.flow_geom.get_or_insert_with(|| Geometry::new(cx));
            geometry.update(cx, indices, vertices);
        }
        self.recording = Some(Recording {
            preview: preview.cloned(),
            study: study.clone(),
            candidate,
            channel,
            phase,
        });
        self.area.redraw(cx);
    }
    pub(super) fn draw_recording_marks(
        &mut self,
        cx: &mut Cx2d,
        rect: Rect,
        view: &Mat4f,
        projection: &Mat4f,
    ) {
        let Some(r) = &self.recording else { return };
        let mut labels = vec![];
        let v = &mut self.draw_vec;
        v.begin();
        for (i, pos) in r.study.report.candidates[r.candidate].gates_mm.iter().enumerate() {
            let point = r.preview.as_ref().map_or_else(
                || pos.map(|n| n as f32),
                |p| p.tool.targets[r.candidate][i].point_mm,
            );
            let p = local(point, self.active_origin_mm, self.active_part_mm_per_unit);
            let Some((x, y, _)) = project_to_screen(p, view, projection, rect) else {
                continue;
            };
            if x < rect.pos.x as f32 + 15.
                || y < rect.pos.y as f32 + 15.
                || x > (rect.pos.x + rect.size.x) as f32 - 15.
                || y > (rect.pos.y + rect.size.y) as f32 - 15.
            {
                continue;
            }
            v.clear();
            v.circle(x, y, 11.);
            v.set_color_hex(0x191c23, 0.92);
            v.fill();
            v.clear();
            v.circle(x, y, 11.);
            v.set_color_hex(0xfac874, 1.);
            v.stroke(1.5);
            labels.push((x - 3., y - 6., (i + 1).to_string(), 0xffdfa1, 8.5));
        }
        v.end(cx);
        self.flush_labels(cx, labels);
    }
}
