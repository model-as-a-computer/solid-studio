//! The orientation widget is projected from the current camera. Picking
//! uses exactly the polygons painted over the 3D view.
use super::*;
use crate::model::CameraView::{self, *};

const HALF: f32 = 23.;
const R: f32 = 44.;

#[derive(Clone, Copy)]
struct Face {
    target: CameraView,
    path: [[f32; 2]; 4],
    center: [f32; 2],
    color: u32,
    label: &'static str,
}

impl Face {
    fn contains(&self, x: f32, y: f32) -> bool {
        let mut pos = false;
        let mut neg = false;
        for i in 0..4 {
            let [ax, ay] = self.path[i];
            let [bx, by] = self.path[(i + 1) % 4];
            let cross = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
            pos |= cross > 0.;
            neg |= cross < 0.;
        }
        !(pos && neg)
    }
}

struct Cube {
    x: f32,
    y: f32,
    faces: Vec<Face>,
    ortho: bool,
}

impl Cube {
    fn new(rect: Rect, view: &Mat4f, ortho: bool) -> Self {
        let x = (rect.pos.x + rect.size.x) as f32 - 60.;
        let y = rect.pos.y as f32 + 110.;
        let mut faces = Vec::with_capacity(3);
        for (axis, positive, negative, pos, neg, color) in [
            (0, Right, Left, "右", "左", 0x664047),
            (1, Top, Bottom, "上", "下", 0x2d5b54),
            (2, Front, Back, "前", "后", 0x304b72),
        ] {
            // A row of the view matrix points toward the viewer.
            let dot = view.v[axis * 4 + 2];
            if dot.abs() < 0.001 {
                continue;
            }
            let (current, opposite, text) = if dot > 0. {
                (positive, negative, pos)
            } else {
                (negative, positive, neg)
            };
            let map = |a, b| {
                let mut p = [0.; 4];
                p[axis] = dot.signum();
                p[(axis + 1) % 3] = a;
                p[(axis + 2) % 3] = b;
                let w = mat4_mul_vec4(view, p);
                [x + HALF * w[0], y - HALF * w[1]]
            };
            faces.push(Face {
                target: if dot.abs() > 0.99999 { opposite } else { current },
                path: [map(-1., -1.), map(-1., 1.), map(1., 1.), map(1., -1.)],
                center: map(0., 0.),
                color,
                label: if dot.abs() > 0.3 { text } else { "" },
            });
        }
        Self { x, y, faces, ortho }
    }

    fn hit(&self, p: Vec2d) -> Option<CameraView> {
        let (x, y) = (p.x as f32, p.y as f32);
        let (dx, dy) = (x - self.x, y - self.y);
        if (R..R + 24.).contains(&dy) {
            return if (-R..-2.).contains(&dx) {
                Some(Home)
            } else if (2. ..R).contains(&dx) {
                Some(if self.ortho { Perspective } else { Orthographic })
            } else {
                None
            };
        }
        self.faces.iter().find(|f| f.contains(x, y)).map(|f| f.target)
    }
}

impl SolidViewport3D {
    fn cube(&self) -> Option<Cube> {
        if self.scene_mode != SceneMode::Assembly3D
            || self.last_rect.size.x < 292.
            || self.last_rect.size.y < 256.
            || self.prompt_link.is_some()
        {
            return None;
        }
        Some(Cube::new(
            self.last_rect,
            &self.display_view(),
            self.assembly_projection?,
        ))
    }

    pub(super) fn cube_hit(&self, p: Vec2d) -> Option<CameraView> {
        self.cube()?.hit(p)
    }

    pub fn set_assembly_projection(&mut self, ortho: Option<bool>) {
        self.assembly_projection = ortho;
    }

    pub(super) fn draw_cube(&mut self, cx: &mut Cx2d) {
        let Some(cube) = self.cube() else {
            return;
        };
        let v = &mut self.draw_vec;
        v.begin();
        let mut labels = Vec::new();
        for f in cube.faces {
            for fill in [true, false] {
                v.clear();
                let [ax, ay] = f.path[0];
                v.move_to(ax, ay);
                for [x, y] in f.path.iter().skip(1) {
                    v.line_to(*x, *y);
                }
                v.line_to(ax, ay);
                if fill {
                    v.set_color_hex(f.color, 0.98);
                    v.fill();
                } else {
                    v.set_color_hex(0xa7bad3, 0.88);
                    v.stroke(1.15);
                }
            }
            if !f.label.is_empty() {
                labels.push((
                    f.center[0] - 5.,
                    f.center[1] - 6.4,
                    f.label.to_string(),
                    0xf9fbff,
                    8.,
                ));
            }
        }
        for (x, label, active) in [
            (cube.x - R, "复位", false),
            (cube.x + 2., if cube.ortho { "正交" } else { "透视" }, cube.ortho),
        ] {
            let y = cube.y + R;
            v.clear();
            v.rounded_rect(x, y, R - 2., 24., 6.);
            v.set_color_hex(if active { 0x21534d } else { 0x343944 }, 0.96);
            v.fill();
            labels.push((
                x + 10.,
                y + 5.,
                label.to_string(),
                if active { 0x96ffe1 } else { 0xe7ebf2 },
                8.,
            ));
        }
        v.end(cx);
        self.flush_labels(cx, labels);
    }
}

/// Keep the scale in the target plane unchanged when switching lenses.
/// Metal depth ranges from zero at the near plane to one at the far plane.
pub(super) fn orthographic(distance: f32, aspect: f32) -> Mat4f {
    let aspect = aspect.max(0.2);
    let h = 18_f32.to_radians().tan() * distance.max(0.12) / aspect.min(1.);
    let (near, far) = (0.05, 80.);
    Mat4f {
        v: [
            1. / (aspect * h),
            0.,
            0.,
            0.,
            0.,
            1. / h,
            0.,
            0.,
            0.,
            0.,
            -1. / (far - near),
            0.,
            0.,
            0.,
            -near / (far - near),
            1.,
        ],
    }
}

pub(super) fn assembly_matrix(cam: &OrbitCam, [x, y, z, s]: [f32; 4]) -> Mat4f {
    // Retain a well-defined screen basis even when looking straight
    // down the Z axis. World up alone is singular at either pole.
    let (sin, cos) = cam.yaw.sin_cos();
    let (sp, cp) = cam.pitch.sin_cos();
    let target = vec3(x, y, z);
    let distance = (cam.distance * s).max(0.12);
    let eye = target + vec3(cp * sin, sp, cp * cos) * distance;
    let mut view = Mat4f::look_at(eye, target, vec3(-sp * sin, cp, -sp * cos));
    // Panning is screen-aligned, including in top and side views.
    view.v[12] -= cam.pan_x * s;
    view.v[13] -= cam.pan_y * s;
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: f64) -> Rect {
        Rect {
            pos: dvec2(308., 40.),
            size: dvec2(w, 790.),
        }
    }

    #[test]
    fn all_orthographic_views_share_their_pixel_and_pick_ray() {
        for face in [Top, Bottom, Front, Back, Right, Left, Home] {
            let (yaw, pitch) = face.angles().unwrap();
            let camera = OrbitCam {
                yaw,
                pitch,
                distance: 6.35,
                pan_x: 0.09,
                pan_y: -0.04,
            };
            let view = assembly_matrix(&camera, [0.1, -0.3, 0.2, 0.65]);
            assert!(view.v.iter().all(|n| n.is_finite()));
            for w in [423., 1132.] {
                let rect = frame(w);
                let p = orthographic(6.35 * 0.65, (w / 790.) as f32);
                let mut ray = None;
                for pt in [[0., 0., 0.], [0.42, 0.45, -0.2], [0.41, -0.6, 0.8]] {
                    let (x, y, d) = project_to_screen(pt, &view, &p, rect).unwrap();
                    assert!((0. ..1.).contains(&d));
                    let (o, v) = screen_ray(dvec2(x as f64, y as f64), rect, &view, &p).unwrap();
                    if let Some(previous) = ray {
                        assert_eq!(previous, v);
                    }
                    ray = Some(v);
                    let length = vec3_len([pt[0] - o[0], pt[1] - o[1], pt[2] - o[2]]);
                    for i in 0..3 {
                        assert!((o[i] + v[i] * length - pt[i]).abs() < 1e-5, "{face:?} {pt:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn cube_hits_each_visible_face_and_reverses_an_aligned_view() {
        for (face, reverse) in [
            (Top, Bottom),
            (Bottom, Top),
            (Front, Back),
            (Back, Front),
            (Left, Right),
            (Right, Left),
        ] {
            let (yaw, pitch) = face.angles().unwrap();
            let cam = OrbitCam {
                yaw,
                pitch,
                ..Default::default()
            };
            let cube = Cube::new(frame(1132.), &assembly_matrix(&cam, [0., 0., 0., 1.]), true);
            assert_eq!(cube.faces.len(), 1);
            assert_eq!(cube.hit(dvec2(1380., 150.)), Some(reverse));
            assert_eq!(cube.hit(dvec2(1358., 206.)), Some(Home));
            assert_eq!(cube.hit(dvec2(1402., 206.)), Some(Perspective));
            assert_eq!(cube.hit(dvec2(1310., 150.)), None);
        }
        let c = Cube::new(
            frame(1132.),
            &assembly_matrix(&OrbitCam::default(), [0., 0., 0., 1.]),
            false,
        );
        assert_eq!(c.faces.len(), 3);
        for f in &c.faces {
            assert_eq!(
                c.hit(dvec2(f.center[0] as f64, f.center[1] as f64)),
                Some(f.target)
            );
        }
        assert_eq!(c.hit(dvec2(1402., 206.)), Some(Orthographic));
    }

    #[test]
    fn switching_to_parallel_projection_preserves_scale_at_focus_and_removes_parallax() {
        let rect = frame(1132.);
        let aspect = (rect.size.x / rect.size.y) as f32;
        let view = assembly_matrix(
            &OrbitCam {
                yaw: 0.,
                pitch: 0.,
                pan_y: 0.,
                ..Default::default()
            },
            [0., 0., 0., 1.],
        );
        let persp = OrbitCam::default().projection(aspect);
        let ortho = orthographic(6.35, aspect);
        let pixels = |z, p: &Mat4f| {
            project_to_screen([1., 0., z], &view, p, rect).unwrap().0
                - project_to_screen([0., 0., z], &view, p, rect).unwrap().0
        };
        assert!((pixels(0., &persp) - pixels(0., &ortho)).abs() < 0.002);
        assert_eq!(pixels(2., &ortho), pixels(-2., &ortho));
        assert!(pixels(2., &persp) > pixels(-2., &persp) * 1.8);
    }
}
