//! Playback of displacement-controlled withdrawal and reinsertion. The
//! striker is rigid. Split long triangles before applying the visual beam
//! interpolation, keeping the shoulder fixed and the tip rigid.
use super::*;
use solid_domain::{SnapFitForceResult as Tab, SnapPose};
type P = [f32; 3];
type Tri = [P; 3];
pub(super) struct Flex {
    pub geom: Geometry,
    pub lo: P,
    pub hi: P,
    pub tris: Vec<Tri>,
    lift_mm: f64,
    shape: Option<Beam>,
    rest: Vec<[Weighted; 3]>,
}
impl Flex {
    pub(super) fn new(cx: &mut Cx) -> Self {
        Self {
            geom: Geometry::new(cx),
            tris: Vec::new(),
            lo: [0.; 3],
            hi: [0.; 3],
            lift_mm: -1.,
            shape: None,
            rest: Vec::new(),
        }
    }
}
pub(super) fn dir([x, y, z]: [f64; 3], s: f32) -> P {
    [x as f32 * s, z as f32 * s, -y as f32 * s]
}
fn add(a: P, b: P) -> P {
    std::array::from_fn(|k| a[k] + b[k])
}
fn sub(a: P, b: P) -> P {
    std::array::from_fn(|k| a[k] - b[k])
}
fn origin(s: &Tab, center: P, scale: f32) -> P {
    dir(
        std::array::from_fn(|k| s.root_mm[k] - center[k] as f64),
        scale,
    )
}
// Cut only at shared stations across the flexible length. Adjacent faces
// then agree on the displaced edge. Rigid base and tip triangles stay intact.
#[derive(Clone, Copy, PartialEq)]
struct Beam {
    root: P,
    along: P,
    lift: P,
}
type Weighted = (P, f32);

fn beam(root: P, stroke: P, lift: P, run: f32) -> Option<Beam> {
    if !run.is_finite()
        || run <= 1e-9
        || !root
            .iter()
            .chain(&lift)
            .chain(&stroke)
            .all(|n| n.is_finite())
    {
        return None;
    }
    let along = stroke.map(|x| x / run);
    if along.iter().any(|n| !n.is_finite()) {
        return None;
    }
    Some(Beam { root, along, lift })
}

fn prepare(tris: &[Tri], beam: Beam) -> Vec<[Weighted; 3]> {
    let station = |v| dot3(sub(v, beam.root), beam.along);
    let weight = |(v, q): Weighted| {
        let q = q.clamp(0., 1.);
        (v, q * q * (3. - q) * 0.5)
    };
    let mut out = Vec::with_capacity(tris.len());
    let mut rest = Vec::with_capacity(6);
    let mut left = Vec::with_capacity(6);
    let mut right = Vec::with_capacity(6);
    // Limit extra tessellation for dense scans. Two new triangles per
    // plane intersection is an upper bound, independent of triangle area.
    let mut cuts = [0usize; 9];
    for &tri in tris {
        let q = tri.map(station);
        let lo = q[0].min(q[1]).min(q[2]);
        let hi = q[0].max(q[1]).max(q[2]);
        for (i, count) in cuts.iter_mut().enumerate() {
            let t = i as f32 / 8.;
            if lo < t && hi > t {
                *count += 1;
            }
        }
    }
    let step = [1usize, 2, 4, 8]
        .into_iter()
        .find(|&k| cuts.iter().step_by(k).sum::<usize>() <= 32_768);
    for &tri in tris {
        let tri = tri.map(|v| (v, station(v)));
        let lo = tri[0].1.min(tri[1].1).min(tri[2].1);
        let hi = tri[0].1.max(tri[1].1).max(tri[2].1);
        if hi <= 0. || lo >= 1. || step.is_none() {
            out.push(tri.map(weight));
            continue;
        }
        rest.clear();
        rest.extend(tri);
        let mut emit = |poly: &[Weighted]| {
            for i in 2..poly.len() {
                out.push([poly[0], poly[i - 1], poly[i]].map(weight));
            }
        };
        for i in (0..=8).step_by(step.unwrap_or(8)) {
            let t = i as f32 / 8.;
            if t <= lo || t >= hi {
                continue;
            }
            left.clear();
            right.clear();
            for j in 0..rest.len() {
                let (a, u) = rest[j];
                let (b, v) = rest[(j + 1) % rest.len()];
                if u <= t {
                    left.push((a, u));
                }
                if u >= t {
                    right.push((a, u));
                }
                if (u < t && v > t) || (u > t && v < t) {
                    let f = (t - u) / (v - u);
                    let cut = (std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f), t);
                    left.push(cut);
                    right.push(cut);
                }
            }
            emit(&left);
            std::mem::swap(&mut rest, &mut right);
        }
        emit(&rest);
    }
    out
}

pub(super) fn update_flex(
    cx: &mut Cx,
    gpu: &mut GpuPartMesh,
    s: &Tab,
    p: &SnapPose,
    center: P,
    scale: f32,
) {
    let shape = beam(
        origin(s, center, scale),
        dir(s.stroke_axis, 1.),
        dir(s.flex_axis, scale),
        s.hook_start_mm as f32 * scale,
    );
    let Some(shape) = shape.filter(|_| (p.flex_mm as f32).is_finite()) else {
        gpu.flex = None;
        return;
    };
    let flex = gpu.flex.get_or_insert_with(|| Flex::new(cx));
    if flex.shape != Some(shape) {
        flex.rest = prepare(&gpu.tris_world, shape);
        flex.shape = Some(shape);
    } else if flex.lift_mm == p.flex_mm {
        return;
    }
    flex.lift_mm = p.flex_mm;
    let amount = shape.lift.map(|x| x * p.flex_mm as f32);
    flex.tris.clear();
    flex.tris.extend(
        flex.rest
            .iter()
            .map(|tri| tri.map(|(v, w)| add(v, amount.map(|x| x * w)))),
    );
    upload(cx, flex);
}

#[test]
fn snap_view_refines_only_the_beam_and_preserves_face_area() {
    let fixture = |run| beam([0.; 3], [1., 0., 0.], [0., 1., 0.], run);
    assert!(fixture(0.).is_none() && fixture(f32::NAN).is_none());
    let b = fixture(1.).unwrap();
    let mut tris = vec![[[-2., 0., 0.], [-1., 1., 0.], [-1., 0., 0.]]; 1000];
    tris.push([[1., 0., 0.], [1., 1., 0.], [2., 0., 0.]]);
    tris.push([[-1., 0., 0.], [2., 0., 0.], [-1., 1., 0.]]);
    let parts = prepare(&tris, b);
    assert!((1003..=1020).contains(&parts.len()));
    assert!(parts[..1000].iter().flatten().all(|v| v.1 == 0.));
    assert!(parts[1000].iter().all(|v| v.1 == 1.));
    let area = parts[1001..]
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|p| p.0);
            cross3(sub(b, a), sub(c, a))[2] / 2.
        })
        .sum::<f32>();
    assert!((area - 1.5).abs() < 1e-5);
    assert!(parts.iter().flatten().any(|v| (v.1 - 0.3125).abs() < 1e-6));
}

pub(super) fn upload(cx: &mut Cx, flex: &mut Flex) {
    let mut data = Vec::with_capacity(flex.tris.len() * 24);
    flex.lo = [f32::INFINITY; 3];
    flex.hi = [f32::NEG_INFINITY; 3];
    for &[a, b, c] in &flex.tris {
        let n = cross3(sub(b, a), sub(c, a));
        let len = vec3_len(n).max(1e-12);
        for v in [a, b, c] {
            for k in 0..3 {
                flex.lo[k] = flex.lo[k].min(v[k]);
                flex.hi[k] = flex.hi[k].max(v[k]);
            }
            data.extend([v[0], v[1], v[2], 0., n[0] / len, n[1] / len, n[2] / len, 0.]);
        }
    }
    flex.geom
        .update(cx, (0..(flex.tris.len() * 3) as u32).collect(), data);
}

impl SolidViewport3D {
    pub(super) fn snap_down(&mut self, cx: &mut Cx, pos: Vec2d) -> bool {
        let f = &self.physical_fit;
        if f.snap.is_none() || !f.snap_mode && (f.try_sweep_active || f.phase_t > 0.) {
            return false;
        }
        let Some((id, at)) = self.pick_part_and_hit_at(pos) else {
            return false;
        };
        let Some(s) = &f.snap else { return false };
        let scale = self.assembly_scale;
        let press = id == s.part_id;
        if press {
            let along = dot3(
                sub(at, origin(s, self.assembly_center_mm, scale)),
                dir(s.stroke_axis, 1. / scale),
            );
            if along < 0.86 * s.hook_start_mm as f32 {
                return false;
            }
        } else if id != s.counterpart_id {
            return false;
        }
        let mut anchor = at;
        if let Some(p) = f.snap_pose() {
            let (axis, amount) = if press {
                (s.flex_axis, p.flex_mm)
            } else {
                (s.stroke_axis, p.stroke_mm)
            };
            anchor = sub(at, dir(axis, amount as f32 * scale));
        }
        self.drag_mode = DragMode::Snap(anchor, press);
        cx.set_cursor(MouseCursor::Move);
        true
    }
    pub(super) fn snap_drag(&self, cx: &mut Cx, pos: Vec2d, at: P, press: bool) {
        let f = &self.physical_fit;
        let Some(s) = &f.snap else { return };
        let rect = self.last_rect;
        let view = self.display_view();
        let proj = self.display_projection((rect.size.x / rect.size.y.max(1.)) as f32);
        let mut best = None;
        let mut prev = None;
        if let Some(p) = f.snap_pose() {
            prev = Some(if press { p.flex_mm } else { p.stroke_mm });
        }
        let last = s.trace.len().saturating_sub(1).max(1);
        for (i, p) in s.trace.iter().enumerate() {
            let (axis, value) = if press {
                (s.flex_axis, p.flex_mm)
            } else {
                (s.stroke_axis, p.stroke_mm)
            };
            let point = add(at, dir(axis, value as f32 * self.assembly_scale));
            let Some((x, y, _)) = project_to_screen(point, &view, &proj, rect) else {
                continue;
            };
            let t = i as f32 / last as f32;
            let direction = prev.map_or(true, |v| {
                if (v - value).abs() < 0.0002 {
                    f.phase_t < 0.5
                } else {
                    value > v
                }
            });
            // Prefer the loading ramp on a press. For the striker choose
            // the branch whose direction agrees with the pointer travel.
            let penalty = if press && p.force_n < -0.01 {
                2.
            } else if direction != p.withdrawing {
                0.3
            } else {
                0.
            };
            let cost =
                (x - pos.x as f32).hypot(y - pos.y as f32) + penalty + (t - f.phase_t).abs() * 0.04;
            if best.is_none_or(|(d, _)| cost < d) {
                best = Some((cost, t));
            }
        }
        if let Some((_, t)) = best {
            cx.widget_action(self.widget_uid(), Viewport3DAction::SnapFrame(t));
        }
    }
}

impl SolidViewport3D {
    pub(super) fn snap_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        let f = &self.physical_fit;
        let (Some(s), Some(p)) = (&f.snap, f.snap_pose()) else {
            return;
        };
        let (ox, oy) = (rect.pos.x as f32, rect.pos.y as f32);
        let (w, h) = (rect.size.x as f32, rect.size.y as f32);
        let scale = self.assembly_scale;
        let center = origin(s, self.assembly_center_mm, scale);
        let pt = add(
            add(center, dir(s.stroke_axis, s.length_mm as f32 * scale)),
            dir(
                s.flex_axis,
                (p.flex_mm - s.thickness_mm * 0.5 - s.lift_mm) as f32 * scale,
            ),
        );
        let v = &mut self.draw_vec;
        let mut labels = Vec::new();
        v.begin();
        let color = if s.max_strain_pct >= s.elastic_limit_pct {
            0xff705c
        } else if s.in_comfort_band {
            0x72deb0
        } else {
            0xffc369
        };
        let load = if p.force_n.abs() < 0.005 {
            0.
        } else {
            p.force_n
        };
        let caption = if p.withdrawing { "拔出" } else { "压入" };
        if let Some((x, y, _)) = project_to_screen(pt, view, proj, rect) {
            draw_callout_card_left(
                v,
                &mut labels,
                x.clamp(ox + 5., ox + w.max(10.) - 5.),
                y.clamp(oy + 5., oy + h.max(10.) - 5.),
                ox + 14.,
                oy + 64.,
                288.,
                48.,
                color,
                format!(
                    "{caption}轴向 {load:+.2} N · 回弹 {:.2} N · {:.3} mm",
                    p.flex_mm * s.stiffness_n_mm,
                    p.flex_mm
                ),
                format!(
                    "峰值应变 {:.2}% / 弹性限 {:.2}% · 无摩擦估算",
                    s.max_strain_pct, s.elastic_limit_pct
                ),
            );
        }
        let [x, y, tw] = motion_view::track(rect);
        let peak = s
            .trace
            .iter()
            .fold(1f32, |p, a| p.max(a.force_n.abs() as f32));
        let mid = y - 57.;
        draw_legend_box(v, x - 12., mid - 53., tw + 24., 91.);
        labels.push((
            x,
            mid - 43.,
            format!(
                "{} · 行程 {:.2} mm · 压入 {:.2} N · 拔出 {:.2} N",
                truncate_cn(&s.material, 19),
                p.stroke_mm,
                s.insertion_force_n,
                s.retention_force_n
            ),
            color,
            7.8,
        ));
        v.clear();
        v.move_to(x, mid);
        v.line_to(x + tw, mid);
        v.set_color_hex(0x798292, 0.9);
        v.stroke(1.);
        let last = s.trace.len().saturating_sub(1).max(1);
        v.clear();
        for (i, q) in s.trace.iter().enumerate() {
            let px = x + tw * i as f32 / last as f32;
            let py = mid - q.force_n as f32 * peak.recip() * 27.;
            if i == 0 {
                v.move_to(px, py);
            } else {
                v.line_to(px, py);
            }
        }
        v.set_color_hex(color, 1.);
        v.stroke(1.8);
        let here = x + tw * (f.phase_t * last as f32).round() / last as f32;
        v.clear();
        v.move_to(here, mid - 29.);
        v.line_to(here, mid + 29.);
        v.set_color_hex(0xffffff, 0.8);
        v.stroke(1.);
        v.clear();
        v.circle(here, mid - p.force_n as f32 * peak.recip() * 27., 3.5);
        v.rounded_rect(x, y - 2., tw, 4., 2.);
        v.set_color_hex(0x7ea4d8, 1.);
        v.fill();
        v.clear();
        v.circle(here, y, 6.);
        v.set_color_hex(0xffffff, 1.);
        v.fill();
        v.end(cx);
        self.flush_labels(cx, labels);
    }
}
