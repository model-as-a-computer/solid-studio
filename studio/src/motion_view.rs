//! Render the same rigid transform the collision engine examined. Both
//! picking and dragging use that pose, including off-centre joint pivots.
use super::*;
use solid_domain::MotionJoint;

fn joint_matrix(j: &MotionJoint, q: f64, center: [f32; 3], scale: f32) -> Mat4f {
    // World millimetres to Y-up viewport units. Generate the matrix from
    // its action on the origin and the three basis vectors.
    let center = center.map(f64::from);
    let s = scale as f64;
    let model = |p: [f64; 3]| {
        let a = j.transform(
            [center[0] + p[0] / s, center[1] - p[2] / s, center[2] + p[1] / s],
            q,
        );
        [
            (a[0] - center[0]) * s,
            (a[2] - center[2]) * s,
            -(a[1] - center[1]) * s,
        ]
    };
    let origin = model([0.; 3]);
    let mut mat = Mat4f::identity();
    for k in 0..3 {
        let mut e = [0.; 3];
        e[k] = 1.;
        let end = model(e);
        for i in 0..3 {
            mat.v[4 * k + i] = (end[i] - origin[i]) as f32;
        }
        mat.v[12 + k] = origin[k] as f32;
    }
    mat
}

fn transform(mat: &Mat4f, p: [f32; 3], w: f32) -> [f32; 3] {
    let [x, y, z, _] = mat4_mul_vec4(mat, [p[0], p[1], p[2], w]);
    [x, y, z]
}

pub(super) fn track(rect: Rect) -> [f32; 3] {
    let width = (rect.size.x as f32 - 52.).clamp(1., 424.);
    [
        (rect.pos.x + rect.size.x / 2.) as f32 - width / 2.,
        (rect.pos.y + rect.size.y) as f32 - 43.,
        width,
    ]
}

impl SolidViewport3D {
    pub(super) fn joint_model(&self, id: &str, inverse: bool) -> Option<Mat4f> {
        if self.scene_mode != SceneMode::PhysicalFit3D {
            return None;
        }
        let fit = &self.physical_fit;
        let j = fit.selected_joint.as_ref()?;
        if !j.members.iter().any(|p| p == id) {
            return None;
        }
        let q = fit.joint_value()?;
        Some(joint_matrix(
            j,
            if inverse { -q } else { q },
            self.assembly_center_mm,
            self.assembly_scale,
        ))
    }
    pub(super) fn joint_ray(&self, id: &str, p: [f32; 3], dir: [f32; 3]) -> ([f32; 3], [f32; 3]) {
        let Some(m) = self.joint_model(id, true) else {
            return (p, dir);
        };
        (transform(&m, p, 1.), transform(&m, dir, 0.))
    }
    pub(super) fn motion_down(&mut self, cx: &mut Cx, pos: Vec2d) -> bool {
        if self.scene_mode != SceneMode::PhysicalFit3D || self.physical_fit.frames < 2 {
            return false;
        }
        let [x, y, w] = track(self.last_rect);
        if (pos.y as f32 - y).abs() < 14. && (x - 8.0..=x + w + 8.0).contains(&(pos.x as f32)) {
            self.drag_mode = DragMode::MotionTrack;
            self.motion_drag(cx, pos);
            return true;
        }
        if self.snap_down(cx, pos) {
            return true;
        }
        if self.physical_fit.selected_joint.is_some() {
            if let Some((id, p)) = self.pick_part_and_hit_at(pos) {
                if let Some(mat) = self.joint_model(&id, true) {
                    self.drag_mode = DragMode::Joint(transform(&mat, p, 1.));
                    cx.set_cursor(MouseCursor::Move);
                    return true;
                }
            }
        }
        false
    }
    pub(super) fn motion_drag(&self, cx: &mut Cx, pos: Vec2d) {
        let f = &self.physical_fit;
        if f.frames < 2 {
            return;
        }
        let phase = match self.drag_mode {
            DragMode::MotionTrack => {
                let [x, _, w] = track(self.last_rect);
                ((pos.x as f32 - x) / w).clamp(0., 1.)
            }
            DragMode::Snap(at, press) => return self.snap_drag(cx, pos, at, press),
            DragMode::Joint(anchor) => {
                let Some(j) = f.selected_joint.as_ref() else {
                    return;
                };
                let r = self.last_rect;
                let view = self.display_view();
                let proj = self.display_projection((r.size.x / r.size.y.max(1.)) as f32);
                let mut best = None;
                for frame in f.trace.iter().chain(&f.refined) {
                    let Some(q) = frame.joint_coordinate else { continue };
                    let matrix = joint_matrix(j, q, self.assembly_center_mm, self.assembly_scale);
                    let Some((x, y, _)) = project_to_screen(transform(&matrix, anchor, 1.), &view, &proj, r)
                    else {
                        continue;
                    };
                    // At a turning point prefer the nearer point in time.
                    let dist = (x - pos.x as f32).hypot(y - pos.y as f32)
                        + (frame.progress_ratio as f32 - f.phase_t).abs() * 0.5;
                    if best.is_none_or(|(d, _)| dist < d) {
                        best = Some((dist, frame.progress_ratio as f32));
                    }
                }
                let Some((_, t)) = best else { return };
                t
            }
            _ => return,
        };
        cx.widget_action(
            self.widget_uid(),
            if f.snap_mode {
                Viewport3DAction::SnapFrame(phase)
            } else {
                Viewport3DAction::MotionFrame(phase)
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pivot_and_inverse_pick_use_the_same_axis_as_the_urdf() {
        let joint = MotionJoint {
            name: "J".into(),
            kind: "revolute".into(),
            parent: "a".into(),
            child: "b".into(),
            pivot_mm: [30., 10., 0.],
            axis: [0., 0., 1.],
            members: vec!["b".into()],
            lower: 0.,
            upper: std::f64::consts::PI,
        };
        let mat = |q| joint_matrix(&joint, q, [20., 10., 0.], 0.1);
        let q = std::f64::consts::FRAC_PI_2;
        let arm = transform(&mat(q), [2., 0., 0.], 1.);
        assert!((arm[0] - 1.).abs() < 1e-5 && (arm[2] + 1.).abs() < 1e-5);
        let back = transform(&mat(-q), arm, 1.);
        assert!((back[0] - 2.).abs() < 1e-5 && back[2].abs() < 1e-5);
    }
}
