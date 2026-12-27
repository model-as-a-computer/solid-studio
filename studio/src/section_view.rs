//! Cross-sections of the actual triangles used by the assembly viewport.
//! World axes are X, Z, -Y. A plane cuts every member in the current zoom
//! group at the same physical location. Hiding a part also hides its cap.
use super::*;
use crate::model::Section;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plane {
    dim: usize,
    at: f32,
    lower: bool,
    axis: usize,
}

impl Plane {
    fn new(settings: Section, lo: [f32; 3], hi: [f32; 3]) -> Option<Self> {
        let axis = match settings.axis {
            SectionAxis::X => 0,
            SectionAxis::Y => 1,
            SectionAxis::Z => 2,
        };
        let dim = [0, 2, 1][axis];
        if hi[dim] <= lo[dim] || !settings.ratio.is_finite() {
            return None;
        }
        let t = settings.ratio.clamp(0.01, 0.99);
        // Moving along +Y in the input moves in -Z in the viewport.
        let ratio = if axis == 1 { 1. - t } else { t };
        Some(Self {
            dim,
            axis,
            at: lo[dim] + (hi[dim] - lo[dim]) * ratio,
            lower: (axis != 0) != settings.reverse,
        })
    }
    pub(super) fn clipped(self, pos: [f32; 3]) -> bool {
        if self.lower {
            pos[self.dim] > self.at
        } else {
            pos[self.dim] < self.at
        }
    }
    pub(super) fn uniform(self) -> Vec4f {
        vec4(self.axis as f32, self.at, 1., if self.lower { 1. } else { 0. })
    }
    fn mm(self, scale: f32, center: [f32; 3]) -> f32 {
        center[self.axis] + (if self.axis == 1 { -self.at } else { self.at }) / scale
    }
}

#[derive(Default)]
pub(super) struct Cache {
    plane: Option<Plane>,
    members: Vec<(usize, [f32; 3])>,
    geometry: Option<Geometry>,
}

impl SolidViewport3D {
    pub(super) fn section_plane(&self) -> Option<Plane> {
        if self.scene_mode != SceneMode::Assembly3D || self.view_mode != PeelViewMode::Section {
            return None;
        }
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in &self.gpu_parts {
            if self.ghosted(&p.part_id) {
                continue;
            }
            for d in 0..3 {
                lo[d] = lo[d].min(p.bbox_min[d] + p.target_offset[d]);
                hi[d] = hi[d].max(p.bbox_max[d] + p.target_offset[d]);
            }
        }
        Plane::new(self.section, lo, hi)
    }
    pub fn section_position_mm(&self) -> Option<f32> {
        let at = self
            .section_plane()?
            .mm(self.assembly_scale, self.assembly_center_mm);
        at.is_finite().then_some(at)
    }
    pub(super) fn draw_section_cap(&mut self, cx: &mut Cx2d, plane: Plane) {
        let members: Vec<_> = self
            .gpu_parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                (!self.ghosted(&p.part_id)
                    && p.bbox_min[plane.dim] + p.current_offset[plane.dim] < plane.at
                    && p.bbox_max[plane.dim] + p.current_offset[plane.dim] > plane.at)
                    .then_some((i, p.current_offset))
            })
            .collect();
        if self.section_cache.plane != Some(plane) || self.section_cache.members != members {
            let mut vertices = vec![];
            let mut indices = vec![];
            for &(i, offset) in &members {
                let p = &self.gpu_parts[i];
                let sizes = (vertices.len(), indices.len());
                if !add_member(&p.tris_world, offset, plane, &mut vertices, &mut indices) {
                    // An open contour must not acquire a fictitious closing surface.
                    vertices.truncate(sizes.0);
                    indices.truncate(sizes.1);
                }
            }
            let cache = &mut self.section_cache;
            cache.plane = Some(plane);
            cache.members = members;
            if indices.is_empty() {
                cache.geometry = None;
            } else {
                cache
                    .geometry
                    .get_or_insert_with(|| Geometry::new(cx))
                    .update(cx, indices, vertices);
            }
        }
        if let Some(g) = &self.section_cache.geometry {
            self.draw_solid.model = Mat4f::identity();
            self.draw_solid.u_color = vec4(1., 0.63, 0.12, 1.);
            self.draw_solid.u_flags = vec4(0., 0., 0., 0.);
            self.draw_solid.u_cut = vec4(0., 0., 0., 0.);
            self.draw_solid.u_extra = vec4(0., 0., 0., 0.);
            self.draw_solid.draw(cx, g);
        }
    }
}

#[derive(Clone, Copy)]
struct Edge {
    a: [f32; 2],
    b: [f32; 2],
}
impl Edge {
    fn x(self, height: f32) -> f32 {
        self.a[0] + (self.b[0] - self.a[0]) * ((height - self.a[1]) / (self.b[1] - self.a[1]))
    }
}

/// Intersect each triangle with a half-open plane and sweep the contour's
/// own vertex ordinates. Linear interpolation across each interval gives
/// trapezoids with exact straight sides. Even/odd pairs preserve holes and
/// disjoint shells. There is no screen-space raster grid.
fn add_member(
    tris: &[[[f32; 3]; 3]],
    offset: [f32; 3],
    plane: Plane,
    vertices: &mut Vec<f32>,
    indices: &mut Vec<u32>,
) -> bool {
    let d = plane.dim;
    let (u, v) = ((d + 1) % 3, (d + 2) % 3);
    let pos = plane.at - offset[d];
    let mut edges = vec![];
    let mut rows = vec![];
    for tri in tris {
        let mut hits = [[0.; 2]; 2];
        let mut n = 0;
        for i in 0..3 {
            let (mut a, mut b) = (tri[i], tri[(i + 1) % 3]);
            if a[d] > b[d] {
                std::mem::swap(&mut a, &mut b);
            }
            if !(a[d] <= pos && pos < b[d]) {
                continue;
            }
            let t = (pos - a[d]) / (b[d] - a[d]);
            hits[n] = [u, v].map(|k| a[k] + t * (b[k] - a[k]) + offset[k]);
            n += 1;
        }
        if n != 2 {
            continue;
        }
        let [mut a, mut b] = hits;
        if a[1] == b[1] {
            continue;
        }
        if a[1] > b[1] {
            std::mem::swap(&mut a, &mut b);
        }
        rows.extend([a[1], b[1]]);
        edges.push(Edge { a, b });
    }
    rows.sort_unstable_by(f32::total_cmp);
    rows.dedup();
    edges.sort_unstable_by(|a, b| a.a[1].total_cmp(&b.a[1]));
    let mut start = 0;
    let mut active: Vec<Edge> = vec![];
    let mut n = [0.; 3];
    n[d] = if plane.lower { 1. } else { -1. };
    for pair in rows.windows(2) {
        let (y0, y1) = (pair[0], pair[1]);
        active.retain(|e| e.b[1] > y0);
        while start < edges.len() && edges[start].a[1] <= y0 {
            active.push(edges[start]);
            start += 1;
        }
        if active.len() % 2 != 0 || indices.len() + 3 * active.len() > 1_800_000 {
            return false;
        }
        let ymid = (y0 + y1) * 0.5;
        active.sort_unstable_by(|a, b| a.x(ymid).total_cmp(&b.x(ymid)));
        for e in active.chunks_exact(2) {
            let (a, b) = (e[0], e[1]);
            if a.x(ymid) >= b.x(ymid) {
                continue;
            }
            let base = (vertices.len() / 8) as u32;
            for (x, y) in [(a.x(y0), y0), (b.x(y0), y0), (b.x(y1), y1), (a.x(y1), y1)] {
                let mut q = [0.; 3];
                q[d] = plane.at;
                q[u] = x;
                q[v] = y;
                vertices.extend_from_slice(&[q[0], q[1], q[2], 0., n[0], n[1], n[2], 0.]);
            }
            for i in if plane.lower {
                [0, 1, 2, 0, 2, 3]
            } else {
                [0, 2, 1, 0, 3, 2]
            } {
                indices.push(base + i);
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(size: f64) -> Vec<[[f32; 3]; 3]> {
        solid_ingest::assembly::make_box_triangles([size; 3])
            .into_iter()
            .map(|t| t.map(|p| p.map(|x| x as f32)))
            .collect()
    }

    #[test]
    fn plane_ratio_and_pick_direction_follow_cad_not_camera_axes() {
        let choice = |axis, reverse| {
            Plane::new(
                Section {
                    axis,
                    ratio: 0.25,
                    reverse,
                },
                [-2., -1., -5.],
                [2., 1., 5.],
            )
            .unwrap()
        };
        for (axis, dim, coord, mm) in [
            (SectionAxis::X, 0, -1., 8.),
            (SectionAxis::Y, 2, 2.5, -8.),
            (SectionAxis::Z, 1, -0.5, 6.),
        ] {
            let plane = choice(axis, false);
            assert_eq!(plane.dim, dim);
            assert_eq!(plane.at, coord);
            assert_eq!(plane.mm(0.5, [10., -3., 7.]), mm);
            let mut a = [0.; 3];
            a[dim] = coord - 0.02;
            let mut b = [0.; 3];
            b[dim] = coord + 0.02;
            assert_ne!(plane.clipped(a), plane.clipped(b));
            assert_ne!(plane.clipped(a), choice(axis, true).clipped(a));
        }
    }
    #[test]
    fn section_caps_preserve_hollow_centers_and_disjoint_shells_on_all_axes() {
        let mut body = cube(8.);
        body.extend(cube(4.).into_iter().map(|[a, b, c]| [c, b, a]));
        for axis in [SectionAxis::X, SectionAxis::Y, SectionAxis::Z] {
            for reverse in [false, true] {
                let offset = [33., -6., 17.];
                let plane = Plane::new(
                    Section {
                        axis,
                        ratio: 0.5,
                        reverse,
                    },
                    offset.map(|x| x - 4.),
                    offset.map(|x| x + 4.),
                )
                .unwrap();
                let d = plane.dim;
                let (u, v) = ((d + 1) % 3, (d + 2) % 3);
                let mut input = body.clone();
                input.extend(cube(2.).into_iter().map(|t| {
                    t.map(|mut p| {
                        p[u] += 9.;
                        p
                    })
                }));
                let (mut vert, mut index) = (vec![], vec![]);
                assert!(add_member(&input, offset, plane, &mut vert, &mut index));
                let mut area = 0.;
                for triangle in index.as_chunks::<3>().0 {
                    let points = triangle.map(|k| {
                        let q = &vert[8 * k as usize..];
                        assert_eq!(q[d], plane.at);
                        [q[u] - offset[u], q[v] - offset[v]]
                    });
                    let [a, b, c] = points;
                    let signed = 0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]));
                    if signed.abs() > 1e-7 {
                        assert_eq!(signed > 0., plane.lower);
                    }
                    area += signed.abs();
                    assert!([0, 1]
                        .iter()
                        .any(|&k| points.iter().all(|p| p[k] >= 2.) || points.iter().all(|p| p[k] <= -2.)));
                }
                assert_eq!(area, 64. - 16. + 4.);
            }
        }
    }
    #[test]
    fn an_open_cut_does_not_acquire_a_cap() {
        let plane = Plane::new(Section::default(), [-1.; 3], [1.; 3]).unwrap();
        let mut body = cube(2.);
        body.retain(|t| !t.iter().all(|p| p[1] == 1.));
        assert!(!add_member(&body, [0.; 3], plane, &mut vec![], &mut vec![]));
    }
}
