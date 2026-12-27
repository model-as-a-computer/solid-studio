//! Wall sizing uses real before/after meshes in one frame. Pick only on
//! the unaltered model. The translucent ghost is the nodal displacement
//! interpolated by the solver onto the finished mesh at physical scale.
use super::*;
use solid_moldflow::mechanics::Face;

fn local([x, y, z]: [f32; 3], origin: [f32; 3], scale: f32) -> [f32; 3] {
    [
        (x - origin[0]) / scale,
        (z - origin[2]) / scale,
        (origin[1] - y) / scale,
    ]
}

impl SolidViewport3D {
    pub(super) fn sync_wall_mesh(&mut self, cx: &mut Cx) {
        let w = &self.wall_sizing;
        let key = format!("{}:{}:{}", w.revision, w.part_id, w.selected_idx);
        if key == self.wall_geom_sig {
            return;
        }
        self.wall_geom_sig = key;
        self.wall_mesh = None;
        self.wall_deformed = None;
        let Some(model) = w.active_option().and_then(|o| o.modeled.as_ref()) else {
            return;
        };
        let delta = &model.verified.response.vertex_displacements_mm;
        let origin = self.active_origin_mm;
        let scale = self.active_part_mm_per_unit;
        for deform in [false, true] {
            if deform && model.mesh.len() != delta.len() {
                continue;
            }
            let mut v = Vec::with_capacity(24 * model.mesh.len());
            let mut idx = Vec::with_capacity(3 * model.mesh.len());
            for (i, t) in model.mesh.iter().enumerate() {
                let mut points = *t;
                for (k, p) in points.iter_mut().enumerate() {
                    if deform {
                        for j in 0..3 {
                            p[j] += delta[i][k][j];
                        }
                    }
                    *p = local(*p, origin, scale);
                }
                let [a, b, c] = points;
                let cross = cross3(
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                    [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                );
                let n = cross.map(|x| x / vec3_len(cross).max(1e-12));
                for p in points {
                    idx.push(idx.len() as u32);
                    v.extend_from_slice(&[p[0], p[1], p[2], 0., n[0], n[1], n[2], 0.]);
                }
            }
            let g = Geometry::new(cx);
            g.update(cx, idx, v);
            if deform {
                self.wall_deformed = Some(g);
            } else {
                self.wall_mesh = Some(g);
            }
        }
    }
    pub(super) fn draw_wall_sizing_scene(&mut self, cx: &mut Cx2d) {
        let candidate = self.wall_picker.is_none() && self.wall_mesh.is_some();
        let o = self.wall_sizing.active_option();
        let color = if candidate {
            o.map(|q| {
                if q.eliminated {
                    [0.85, 0.31, 0.26, 1.]
                } else {
                    q.process.rgba()
                }
            })
        } else {
            None
        }
        .unwrap_or([0.53, 0.65, 0.79, 1.]);
        let mesh = if candidate {
            &self.wall_mesh
        } else {
            &self.active_part_geom
        };
        if let Some(g) = mesh {
            self.draw_solid.model = Mat4f::identity();
            self.draw_solid.u_flags = vec4(0., 0., 0., 0.);
            self.draw_solid.u_extra = vec4(0., 0., 0., 0.);
            self.draw_solid.u_cut = vec4(0., 10., 0., 0.);
            self.draw_solid.u_color = vec4(color[0], color[1], color[2], 1.);
            self.draw_solid.draw(cx, g);
        }
        if candidate {
            if let Some(g) = &self.wall_deformed {
                self.draw_ghost.model = Mat4f::identity();
                self.draw_ghost.u_clip = vec4(0., 0., 0., 0.);
                self.draw_ghost.u_tint = vec4(0.95, 0.43, 0.73, 0.48);
                self.draw_ghost.draw(cx, g);
            }
        }
    }
    fn point_at(&self, i: u32) -> [f32; 3] {
        let k = i as usize * 8;
        let a = &self.active_part_raw_verts;
        [a[k], a[k + 1], a[k + 2]]
    }

    pub(super) fn pick_wall(&self, abs: Vec2d) -> Option<(usize, [f32; 3])> {
        let rect = self.last_rect;
        if !rect.contains(abs) {
            return None;
        }
        let (o, d) = screen_ray(
            abs,
            rect,
            &self.cam.view(),
            &self.cam.projection((rect.size.x / rect.size.y) as f32),
        )?;
        let mut nearest = f32::INFINITY;
        let mut hit = None;
        for (i, tri) in self.active_part_raw_indices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = tri.map(|j| self.point_at(j));
            if let Some(t) = ray_triangle(o, d, a, b, c) {
                if t > 0. && t < nearest {
                    nearest = t;
                    let [x, y, z]: [f32; 3] =
                        std::array::from_fn(|j| (o[j] + t * d[j]) * self.active_part_mm_per_unit);
                    let p = self.active_origin_mm;
                    hit = Some((i, [p[0] + x, p[1] - z, p[2] + y]));
                }
            }
        }
        hit
    }

    pub(super) fn draw_wall_sizing_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        let w = &self.wall_sizing;
        let active = w
            .active_option()
            .and_then(|o| o.modeled.as_ref())
            .filter(|_| self.wall_picker.is_none());
        let b = active.map_or(&self.wall_case, |p| &p.boundary);
        let v = &mut self.draw_vec;
        let mut labels = vec![];
        v.begin();
        for (face, txt, color) in [(&b.fixed, "固定", 0x92baff), (&b.loaded, "施力", 0xffbb60)] {
            if let Face::Pick { point_mm, .. } = face {
                let q = local(*point_mm, self.active_origin_mm, self.active_part_mm_per_unit);
                if let Some((x, y, _)) = project_to_screen(q, view, proj, rect) {
                    v.clear();
                    v.circle(x, y, 7.);
                    v.set_color_hex(color, 0.94);
                    v.stroke(2.);
                    labels.push((x + 10., y - 8., txt.to_string(), color, 8.3));
                }
            }
        }
        let x = rect.pos.x as f32 + 12.;
        let y = (rect.pos.y + rect.size.y) as f32 - 98.;
        let width = (rect.size.x as f32 - 24.).min(264.);
        if width >= 180. {
            let (first, second) = if let Some(fixed) = self.wall_picker {
                (
                    format!("原实体 · 请点选{}面", if fixed { "固定" } else { "施力" }),
                    "拖动旋转视角 · 再次点击选面按钮取消".into(),
                )
            } else if let Some(m) = active {
                let g = &m.verified.geometry;
                (
                    format!(
                        "{} {:.2} → {:.2} mm · 筋 {} 条",
                        g.form.label(),
                        g.before_mm,
                        g.after_mm,
                        g.recipe.ribs
                    ),
                    if self.wall_deformed.is_some() {
                        "粉色 · 静载位移 1∶1".into()
                    } else {
                        "仅显示复测实体".into()
                    },
                )
            } else {
                (
                    "当前实体 · 未显示反算变形".into(),
                    "点选固定、施力面后重新校核".into(),
                )
            };
            draw_legend_box(v, x, y, width, 66.);
            labels.push((x + 10., y + 7., first, 0xe2e7f1, 8.));
            labels.push((x + 10., y + 25., second, 0xe7a9d6, 7.8));
            labels.push((
                x + 10.,
                y + 43.,
                format!(
                    "等效静载 {:.2} N · {} · 目标 {:.2}×",
                    w.load_kg * 9.81,
                    b.force_axis,
                    w.target_safety
                ),
                0x93bfee,
                7.7,
            ));
        }
        v.end(cx);
        self.flush_labels(cx, labels);
    }
}
