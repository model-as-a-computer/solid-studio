//! Detect integrated, flat-entry hooks and their receiving windows.
//! A square hook has no lead-in slope for the sliding tab solver. Report
//! its actual overlap for review without estimating an insertion force.
//! Geometry must be aligned with the assembly axes, in any permutation.
use crate::bvh_undercut::TriMeshMm;
use solid_domain::SnapWindow;
use std::collections::HashMap;

const EPS: f64 = 1e-5;
fn close(x: f64, y: f64) -> bool {
    (x - y).abs() <= EPS
}

#[derive(Clone, Copy)]
struct Face {
    axis: usize,
    sign: i8,
    lo: [f64; 3],
    hi: [f64; 3],
    area: f64,
}
impl Face {
    fn rect(&self) -> bool {
        let a: f64 = (0..3)
            .filter(|&k| k != self.axis)
            .map(|k| self.hi[k] - self.lo[k])
            .product();
        a > EPS && close(self.area / a, 1.)
    }
    fn span(&self, k: usize, sign: i8) -> [f64; 2] {
        if sign > 0 {
            [self.lo[k], self.hi[k]]
        } else {
            [-self.hi[k], -self.lo[k]]
        }
    }
    fn at(&self, axis: usize, sign: i8, level: f64) -> bool {
        self.axis == axis && self.sign == sign && close(self.lo[axis], level)
    }
    fn covers(&self, k: usize, interval: [f64; 2]) -> bool {
        close(self.lo[k], interval[0]) && close(self.hi[k], interval[1])
    }
}

// Group only triangles sharing a complete edge, plane and outward normal.
// A tessellated rectangle is one face. Adjacent openings stay separate.
fn faces(mesh: &TriMeshMm) -> Vec<Face> {
    let mut edges = HashMap::new();
    let mut neighbors = vec![Vec::new(); mesh.tris.len()];
    let mut planes = Vec::with_capacity(mesh.tris.len());
    for (i, (tri, n)) in mesh.tris.iter().zip(&mesh.normals).enumerate() {
        let axis = (0..3).find(|&k| {
            n[k].abs() > 1. - 1e-10 && tri.iter().all(|p| close(p[k], tri[0][k])) && mesh.areas[i] > 1e-12
        });
        planes.push(axis);
        let Some(k) = axis else { continue };
        let sign = if n[k] > 0. { 1_i8 } else { -1 };
        let keys = tri.map(|p| p.map(|x| if x == 0. { 0 } else { x.to_bits() }));
        for j in 0..3 {
            let a = keys[j];
            let b = keys[(j + 1) % 3];
            if let Some(other) = edges.insert((k, sign, a.min(b), a.max(b)), i) {
                neighbors[i].push(other);
                neighbors[other].push(i);
            }
        }
    }
    let mut out = Vec::new();
    for i in 0..planes.len() {
        let Some(axis) = planes[i].take() else { continue };
        let mut patch = Face {
            axis,
            sign: if mesh.normals[i][axis] > 0. { 1 } else { -1 },
            lo: mesh.tris[i][0],
            hi: mesh.tris[i][0],
            area: 0.,
        };
        let mut stack = vec![i];
        while let Some(j) = stack.pop() {
            patch.area += mesh.areas[j];
            for p in mesh.tris[j] {
                for k in 0..3 {
                    patch.lo[k] = patch.lo[k].min(p[k]);
                    patch.hi[k] = patch.hi[k].max(p[k]);
                }
            }
            for &other in &neighbors[j] {
                if planes[other].take().is_some() {
                    stack.push(other);
                }
            }
        }
        out.push(patch);
    }
    out
}

#[derive(Clone, Copy)]
struct Hook {
    s: usize,
    f: usize,
    ds: i8,
    df: i8,
    root: f64,
    shoulder: f64,
    tip: f64,
    inner: f64,
    outer: f64,
    lip: f64,
    width: [f64; 2],
}
fn hooks(faces: &[Face]) -> Vec<Hook> {
    let mut out = Vec::new();
    for tip in faces.iter().filter(|p| p.rect()) {
        let s = tip.axis;
        let ds = tip.sign;
        let end = tip.span(s, ds)[0];
        for shoulder in faces.iter().filter(|p| p.axis == s && p.sign == -ds && p.rect()) {
            let catch = shoulder.span(s, ds)[0];
            if end - catch <= EPS {
                continue;
            }
            for f in (0..3).filter(|&k| k != s) {
                let w = 3 - s - f;
                let width = tip.span(w, 1);
                if !shoulder.covers(w, width) {
                    continue;
                }
                for df in [-1, 1] {
                    let [inner, lip] = tip.span(f, df);
                    let [outer, edge] = shoulder.span(f, df);
                    let thickness = outer - inner;
                    if !close(lip, edge)
                        || thickness <= EPS
                        || lip - outer <= EPS
                        || width[1] - width[0] < thickness
                    {
                        continue;
                    }
                    let face = |p: &Face, x: f64, sign: i8, finish: f64| {
                        p.at(f, sign, x * df as f64)
                            && p.covers(w, width)
                            && p.rect()
                            && close(p.span(s, ds)[1], finish)
                    };
                    if !faces
                        .iter()
                        .any(|p| face(p, lip, df, end) && close(p.span(s, ds)[0], catch))
                    {
                        continue;
                    }
                    for beam in faces.iter().filter(|p| face(p, outer, df, catch)) {
                        let root = beam.span(s, ds)[0];
                        if catch - root < thickness
                            || !faces
                                .iter()
                                .any(|p| face(p, inner, -df, end) && close(p.span(s, ds)[0], root))
                        {
                            continue;
                        }
                        // Both L-shaped end caps must enclose the measured beam and lip.
                        let area = (end - root) * thickness + (lip - outer) * (end - catch);
                        if ![(-1, width[0]), (1, width[1])].iter().all(|&(size, level)| {
                            faces.iter().any(|p| {
                                let [a, b] = p.span(s, ds);
                                let [c, d] = p.span(f, df);
                                p.at(w, size, level)
                                    && close(a, root)
                                    && close(b, end)
                                    && close(c, inner)
                                    && close(d, lip)
                                    && close(p.area / area, 1.)
                            })
                        }) {
                            continue;
                        }
                        // The shank grows from a panel. It cannot be a floating L profile.
                        if !faces.iter().any(|p| {
                            p.at(s, ds, root * ds as f64)
                                && p.lo[w] < width[0] - EPS
                                && p.hi[w] > width[1] + EPS
                                && p.span(f, df)[0] < inner - EPS
                                && p.span(f, df)[1] > outer + EPS
                        }) {
                            continue;
                        }
                        out.push(Hook {
                            s,
                            f,
                            ds,
                            df,
                            root,
                            shoulder: catch,
                            tip: end,
                            inner,
                            outer,
                            lip,
                            width,
                        });
                    }
                }
            }
        }
    }
    out
}

impl Hook {
    fn pair(&self, id: &str, target: &str, walls: &[Face]) -> Option<SnapWindow> {
        let Self {
            s,
            f,
            ds,
            df,
            root,
            shoulder,
            tip,
            inner,
            outer,
            lip,
            width,
        } = *self;
        let w = 3 - s - f;
        for start in walls.iter().filter(|p| p.axis == s && p.sign == ds && p.rect()) {
            let [near, far] = start.span(f, df);
            let head = start.span(s, ds)[0];
            let [left, right] = start.span(w, 1);
            if near < outer
                || near >= lip - EPS
                || head <= root
                || head > shoulder
                || left > width[0]
                || right < width[1]
            {
                continue;
            }
            // Verify all four walls of the same through opening. A lip near
            // a bounding box, post or open notch does not qualify.
            for end in walls.iter().filter(|p| {
                p.axis == s
                    && p.sign == -ds
                    && p.rect()
                    && p.covers(f, start.span(f, 1))
                    && p.covers(w, [left, right])
            }) {
                let back = end.span(s, ds)[0];
                if back < tip {
                    continue;
                }
                if ![(1, left), (-1, right)].iter().all(|&(sign, x)| {
                    walls.iter().any(|p| {
                        let [a, b] = p.span(s, ds);
                        p.at(w, sign, x)
                            && p.rect()
                            && close(a, head)
                            && close(b, back)
                            && p.covers(f, start.span(f, 1))
                    })
                }) {
                    continue;
                }
                if ![(-df, near), (df, far)].iter().all(|&(sign, x)| {
                    walls.iter().any(|p| {
                        let [a, b] = p.span(s, ds);
                        p.at(f, sign, x * df as f64)
                            && a < head - EPS
                            && b > back + EPS
                            && p.lo[w] < left - EPS
                            && p.hi[w] > right + EPS
                            && !p.rect()
                    })
                }) {
                    continue;
                }
                let mut root_mm = [0.; 3];
                root_mm[s] = root * ds as f64;
                root_mm[f] = 0.5 * (outer + inner) * df as f64;
                root_mm[w] = 0.5 * (width[0] + width[1]);
                let mut stroke = [0; 3];
                stroke[s] = ds;
                let mut flex = [0; 3];
                flex[f] = -df;
                let snap = SnapWindow {
                    part_id: id.into(),
                    receiver_id: target.into(),
                    root_mm,
                    stroke,
                    flex,
                    length_mm: tip - root,
                    width_mm: width[1] - width[0],
                    thickness_mm: outer - inner,
                    lip_height_mm: lip - outer,
                    lip_length_mm: tip - shoulder,
                    wall_mm: far - near,
                    gap_mm: near - outer,
                    required_flex_mm: lip - near,
                    side_gaps_mm: [width[0] - left, right - width[1]],
                    end_gaps_mm: [shoulder - head, back - tip],
                };
                if snap.valid() {
                    return Some(snap);
                }
            }
        }
        None
    }
}

pub(crate) fn identify<'a>(meshes: impl Iterator<Item = (&'a str, &'a TriMeshMm)>) -> Vec<SnapWindow> {
    let members = meshes.map(|(id, m)| (id, faces(m))).collect::<Vec<_>>();
    let mut found = Vec::new();
    for (id, patches) in &members {
        for h in hooks(patches) {
            for (other, walls) in &members {
                if id != other {
                    if let Some(snap) = h.pair(id, other, walls) {
                        found.push(snap);
                    }
                }
            }
        }
    }
    found.sort_by(|a, b| {
        a.part_id
            .cmp(&b.part_id)
            .then(a.receiver_id.cmp(&b.receiver_id))
            .then_with(|| {
                (0..3)
                    .map(|k| a.root_mm[k].total_cmp(&b.root_mm[k]))
                    .find(|v| !v.is_eq())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tessellate only exposed cell faces. This intentionally splits every
    // major patch across many triangles and shares no index buffers.
    fn solid(grid: [&[f64]; 3], inside: impl Fn([f64; 3]) -> bool) -> TriMeshMm {
        let mut tris = Vec::new();
        for i in grid[0].windows(2) {
            for j in grid[1].windows(2) {
                for k in grid[2].windows(2) {
                    let cell = [i, j, k];
                    let center = cell.map(|a| (a[0] + a[1]) * 0.5);
                    if !inside(center) {
                        continue;
                    }
                    for axis in 0..3 {
                        for side in 0..2 {
                            let mut outside = center;
                            outside[axis] = cell[axis][side] + if side == 0 { -0.001 } else { 0.001 };
                            if inside(outside) {
                                continue;
                            }
                            let mut quad = [[0.; 3]; 4];
                            for (v, [a, b]) in [[0, 0], [1, 0], [1, 1], [0, 1]].into_iter().enumerate() {
                                let f = (axis + 1) % 3;
                                let w = (axis + 2) % 3;
                                quad[v][axis] = cell[axis][side];
                                quad[v][f] = cell[f][a];
                                quad[v][w] = cell[w][b];
                            }
                            if side == 0 {
                                quad.reverse()
                            }
                            let [a, b, c, d] = quad;
                            tris.extend([[a, b, c], [a, c, d]]);
                        }
                    }
                }
            }
        }
        TriMeshMm::from_tris(tris).unwrap()
    }

    fn carrier() -> TriMeshMm {
        solid(
            [
                &[0., 10., 12., 13.5, 16.],
                &[0., 4., 8., 12., 16.],
                &[8., 10., 20., 22.],
            ],
            |[x, y, z]| {
                (0.0..16.).contains(&x)
                    && (0.0..16.).contains(&y)
                    && (8.0..22.).contains(&z)
                    && (z > 20. || ((4.0..12.).contains(&y) && x > 10. && (x < 12. || (z < 10. && x < 13.5))))
            },
        )
    }
    fn receiver(x: f64, open: bool) -> TriMeshMm {
        solid(
            [&[x, x + 3.], &[0., 3., 8., 13., 16.], &[0., 7., 11., 18.]],
            |[u, y, z]| {
                (x..x + 3.).contains(&u)
                    && (0.0..16.).contains(&y)
                    && (0.0..18.).contains(&z)
                    && (!(7.0..11.).contains(&z) || y < 3. || (y > 13. && !open))
            },
        )
    }
    #[test]
    fn integrated_square_hook_requires_a_through_window_with_actual_engagement() {
        let cover = carrier();
        let measure = |wall: &TriMeshMm| identify([("cover", &cover), ("tray", wall)].into_iter());
        let report = measure(&receiver(12.5, false));
        assert_eq!(report.len(), 1);
        let w = &report[0];
        assert_eq!(w.root_mm, [11., 8., 20.]);
        assert_eq!(w.required_flex_mm, 1.);
        assert_eq!(w.length_mm, 12.);
        assert_eq!(w.end_gaps_mm, [1., 1.]);
        assert_eq!(w.stroke, [0, 0, -1]);
        assert_eq!(w.flex, [-1, 0, 0]);
        assert!(measure(&receiver(12.5, true)).is_empty());
        assert!(measure(&receiver(14., false)).is_empty());
        let rotate = |m: &TriMeshMm| {
            TriMeshMm::from_tris(
                m.tris
                    .iter()
                    .rev()
                    .map(|t| t.map(|[x, y, z]| [-z + 71., -x + 3., y - 105.]))
                    .collect(),
            )
            .unwrap()
        };
        let rotated = identify([("a", &rotate(&receiver(12.5, false))), ("b", &rotate(&cover))].into_iter());
        assert_eq!(rotated.len(), 1);
        assert_eq!(rotated[0].stroke, [1, 0, 0]);
        assert_eq!(rotated[0].flex, [0, 1, 0]);
        assert_eq!(rotated[0].required_flex_mm, 1.);
    }
}
