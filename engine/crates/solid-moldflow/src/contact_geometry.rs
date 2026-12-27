//! Rigid translations. Boundaries use paired BVHs, face/edge distances and
//! continuous separating axes. For intersecting general solids, estimate
//! local penetration at verified interior and edge witnesses. This estimate
//! is not the minimum translation that would separate two arbitrary solids.
use crate::bvh_undercut::{separation, MeshBvh, TriMeshMm};
use std::collections::HashMap;

type Point = [f64; 3];

pub(super) struct Body<'a> {
    mesh: &'a TriMeshMm,
    tree: MeshBvh<'a>,
    cuboid: bool,
    /// A boundary point from every connected surface, only for closed meshes.
    samples: Option<Vec<Point>>,
}

fn shells(mesh: &TriMeshMm) -> Option<Vec<Point>> {
    // Component representatives are necessary when one part contains several
    // shells. One arbitrary point cannot exclude a second, nested solid.
    type V = [u64; 3];
    if mesh.tris.len() < 4 || mesh.signed_volume_mm3() <= 1e-8 {
        return None;
    }
    let key = |p: Point| p.map(|x| if x == 0. { 0 } else { x.to_bits() });
    let mut edges = HashMap::<(V, V), (usize, bool)>::with_capacity(mesh.tris.len() * 3 / 2);
    let mut parent = (0..mesh.tris.len()).collect::<Vec<_>>();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for (i, t) in mesh.tris.iter().enumerate() {
        let v = t.map(key);
        if mesh.areas[i] <= 1e-14 {
            return None;
        }
        for j in 0..3 {
            let (a, b) = (v[j], v[(j + 1) % 3]);
            if a == b {
                return None;
            }
            let pair = if a < b { (a, b) } else { (b, a) };
            let incident = edges.entry(pair).or_insert((i, a < b));
            if incident.0 == i {
                continue;
            }
            if incident.0 == usize::MAX || incident.1 == (a < b) {
                return None;
            }
            let s = root(&mut parent, i);
            let d = root(&mut parent, incident.0);
            parent[s] = d;
            incident.0 = usize::MAX;
        }
    }
    if edges.values().any(|e| e.0 != usize::MAX) {
        return None;
    }
    Some(
        parent
            .iter()
            .enumerate()
            .filter(|(i, p)| *i == **p)
            .map(|(i, _)| mesh.centroids[i])
            .collect(),
    )
}

fn minus(a: Point, b: Point) -> Point {
    std::array::from_fn(|k| a[k] - b[k])
}
fn plus(a: Point, b: Point) -> Point {
    std::array::from_fn(|k| a[k] + b[k])
}

impl<'a> Body<'a> {
    pub fn new(mesh: &'a TriMeshMm) -> Self {
        let spans = mesh.span_mm();
        let full_area = 2. * (spans[0] * spans[1] + spans[0] * spans[2] + spans[1] * spans[2]);
        let samples = shells(mesh);
        let cuboid = samples.as_ref().is_some_and(|p| p.len() == 1)
            && (mesh.surface_area_mm2() - full_area).abs() < 1e-7 * full_area
            && mesh.tris.iter().all(|t| {
                (0..3).any(|k| {
                    t.iter().all(|v| (v[k] - mesh.bbox_min[k]).abs() < 1e-5)
                        || t.iter().all(|v| (v[k] - mesh.bbox_max[k]).abs() < 1e-5)
                })
            });
        Self {
            mesh,
            tree: MeshBvh::build(mesh),
            cuboid,
            samples,
        }
    }

    #[cfg(feature = "contact-dynamics")]
    pub(super) fn box_shape(&self) -> bool {
        self.cuboid
    }
    fn contains(&self, q: Point) -> Option<bool> {
        if (0..3).any(|i| q[i] < self.mesh.bbox_min[i] || q[i] > self.mesh.bbox_max[i]) {
            return Some(false);
        }
        let mut verdict = None;
        // Reject inconsistent classifications at grazes instead of accepting
        // a vote from one ray that happens to pass through a mesh edge.
        for dir in [
            [0.33217, 0.51911, 0.78791],
            [-0.7901, 0.62344, -0.03321],
            [0.21213, -0.9398, 0.30031],
        ] {
            let mut t0 = 1e-9;
            let mut inside = false;
            let mut n = 0;
            while let Some((t, _)) =
                self.tree
                    .ray_closest_hit(q, dir, t0, f64::INFINITY, usize::MAX)
            {
                n += 1;
                if n > self.mesh.tris.len() || t < t0 {
                    return None;
                }
                t0 = t + 1e-8;
                inside = !inside;
            }
            if verdict.is_some_and(|v| v != inside) {
                return None;
            }
            verdict = Some(inside);
        }
        verdict
    }

    fn has_inside(&self, b: &Self, relative: Point) -> Option<bool> {
        for &p in b.samples.as_ref()? {
            if self.contains(plus(p, relative))? {
                return Some(true);
            }
        }
        Some(false)
    }

    fn intervals(&self, axis: usize, origin: Point, shift: Point) -> Vec<[f64; 2]> {
        let mut o = [0.; 3];
        for k in 0..3 {
            o[k] = origin[k] - shift[k];
        }
        o[axis] = self.mesh.bbox_min[axis] - 1.;
        let mut dir = [0.; 3];
        dir[axis] = 1.;
        let end = self.mesh.bbox_max[axis] - o[axis] + 1.;
        let mut from = 0.;
        let mut heights = Vec::new();
        while let Some((t, _)) = self.tree.ray_closest_hit(o, dir, from, end, usize::MAX) {
            if t < from || heights.len() >= 256 {
                return Vec::new();
            }
            heights.push(o[axis] + shift[axis] + t);
            from = t + 1e-6;
        }
        if heights.len() % 2 != 0 {
            return Vec::new();
        }
        heights.chunks_exact(2).map(|ab| [ab[0], ab[1]]).collect()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Contact {
    pub clearance: f64,
    pub hotspot: Point,
    pub weights: Point,
    pub approximate: bool,
    pub unresolved: bool,
}

pub(super) fn lower_bound(a: &Body, b: &Body, sa: Point, sb: Point) -> f64 {
    let mut d = 0.;
    for k in 0..3 {
        d += (a.mesh.bbox_min[k] + sa[k] - b.mesh.bbox_max[k] - sb[k])
            .max(b.mesh.bbox_min[k] + sb[k] - a.mesh.bbox_max[k] - sa[k])
            .max(0.)
            .powi(2);
    }
    d.sqrt()
}

/// Exact continuous overlap window for translated boxes. For other solids,
/// the first boundary contact is a conservative blocker even at tangency.
pub(super) fn first_contact(
    a: &Body,
    b: &Body,
    translation_a: Point,
    translation_b: Point,
) -> Option<f64> {
    let speed = minus(translation_b, translation_a);
    let boxes = a.cuboid && b.cuboid;
    let limits = |p: &Body| [p.mesh.bbox_min, p.mesh.bbox_max];
    let window = separation::box_window(
        limits(a),
        limits(b),
        speed,
        if boxes { -1e-8 } else { 1e-8 },
        [0., 1.],
    )?;
    if boxes {
        return Some(window[0]);
    }
    separation::first_contact(&a.tree, &b.tree, speed)
}

pub(super) fn measure(a: &Body, b: &Body, sa: Point, sb: Point) -> Contact {
    let mut bounds = [[0.; 2]; 3];
    let mut squared = 0.;
    let mut depth = f64::INFINITY;
    let mut center = [0.; 3];
    let mut axis = 0;
    let mut weights = [0.; 3];
    for k in 0..3 {
        let (x0, x1) = (a.mesh.bbox_min[k] + sa[k], a.mesh.bbox_max[k] + sa[k]);
        let (y0, y1) = (b.mesh.bbox_min[k] + sb[k], b.mesh.bbox_max[k] + sb[k]);
        let gap = (x0 - y1).max(y0 - x1);
        if -gap < depth {
            axis = k;
        }
        weights[k] = gap.max(0.);
        squared += gap.max(0.).powi(2);
        depth = depth.min(-gap);
        bounds[k] = [x0.max(y0), x1.min(y1)];
        center[k] = (bounds[k][0] + bounds[k][1]) * 0.5;
    }
    let broad = if squared > 0. { squared.sqrt() } else { -depth };
    if squared > 1e-16 {
        weights = weights.map(|v| v / squared.sqrt());
    } else {
        weights = [0.; 3];
        weights[axis] = 1.;
    }
    if a.cuboid && b.cuboid {
        return Contact {
            weights,
            clearance: broad,
            hotspot: center,
            approximate: false,
            unresolved: false,
        };
    }
    let shift = minus(sb, sa);
    let surface = separation::closest(&a.tree, &b.tree, shift);
    let nearest = plus(surface.midpoint, sa);
    let closed = a.samples.is_some() && b.samples.is_some();
    if surface.squared > 1e-16 {
        let empty = broad >= 0.
            || (closed
                && a.has_inside(b, shift) == Some(false)
                && b.has_inside(a, minus(sa, sb)) == Some(false));
        if empty {
            weights = surface.delta.map(|v| v.abs() / surface.squared.sqrt());
            return Contact {
                weights,
                clearance: surface.squared.sqrt(),
                hotspot: nearest,
                approximate: !closed,
                unresolved: !closed && broad <= 0.,
            };
        }
    }
    if !closed {
        return Contact {
            weights,
            clearance: 0.,
            hotspot: nearest,
            approximate: true,
            unresolved: true,
        };
    }
    if broad >= 0. {
        return Contact {
            weights,
            clearance: 0.,
            hotspot: nearest,
            approximate: false,
            unresolved: false,
        };
    }
    if a.samples.as_ref().is_some_and(|s| s.len() == 1)
        && b.samples.as_ref().is_some_and(|s| s.len() == 1)
    {
        if let Some((depth, point)) = separation::convex_penetration(a.mesh, b.mesh, shift) {
            return Contact {
                weights,
                clearance: -depth,
                hotspot: plus(point, sa),
                approximate: false,
                unresolved: false,
            };
        }
    }
    let mut best = 0.;
    let mut hotspot = center;
    for axis in 0..3 {
        let u = (axis + 1) % 3;
        let v = (axis + 2) % 3;
        if bounds[u][0] >= bounds[u][1] || bounds[v][0] >= bounds[v][1] {
            continue;
        }
        let mut probes = vec![nearest];
        for body in [a, b] {
            let offset = if std::ptr::eq(body, a) { sa } else { sb };
            probes.extend(body.samples.iter().flatten().map(|p| plus(*p, offset)));
        }
        for i in 0..5 {
            for j in 0..5 {
                let mut p = center;
                p[u] = bounds[u][0] + (bounds[u][1] - bounds[u][0]) * (i as f64 + 0.496) / 5.;
                p[v] = bounds[v][0] + (bounds[v][1] - bounds[v][0]) * (j as f64 + 0.507) / 5.;
                probes.push(p);
            }
        }
        for p in probes {
            // A ray on an outer bound can run down a side that has no
            // material on one side. It is not an interior probe.
            if [u, v]
                .iter()
                .any(|&i| p[i] <= bounds[i][0] || p[i] >= bounds[i][1])
            {
                continue;
            }
            let left = a.intervals(axis, p, sa);
            if left.is_empty() {
                continue;
            }
            let right = b.intervals(axis, p, sb);
            for x in &left {
                for y in &right {
                    let (lo, hi) = (x[0].max(y[0]), x[1].min(y[1]));
                    if hi - lo <= -best + 1e-8 {
                        continue;
                    }
                    let mut q = p;
                    q[axis] = (lo + hi) * 0.5;
                    // A long common chord can run parallel to a shallow
                    // interference. Bound the estimate by the radii of two
                    // inscribed balls at the same verified interior point.
                    let left = separation::closest_to_point(&a.tree, minus(q, sa));
                    let right = separation::closest_to_point(&b.tree, minus(q, sb));
                    let (da, db) = (left.squared.sqrt(), right.squared.sqrt());
                    if da.min(db) <= 1e-8
                        || da + db <= -best
                        || a.contains(minus(q, sa)) != Some(true)
                        || b.contains(minus(q, sb)) != Some(true)
                    {
                        continue;
                    }
                    best = (-(da + db)).max(broad);
                    let (normal, length) = if da < db {
                        (left.delta, da)
                    } else {
                        (right.delta, db)
                    };
                    weights = normal.map(|x| x.abs() / length);
                    hotspot = q;
                }
            }
            if best <= broad + 1e-6 {
                break;
            }
        }
        if best <= broad + 1e-6 {
            break;
        }
    }
    if best > broad + 1e-6 {
        // An edge entering a curved wall can be deeper than the probes.
        // Measure a signed local distance only after proving the edge
        // midpoint is inside the other closed solid. Tangency is not proof.
        for (from, sf, to, st) in [(a, sa, b, sb), (b, sb, a, sa)] {
            let mut tested = 0;
            for t in from
                .mesh
                .tris
                .iter()
                .step_by((from.mesh.tris.len() / 100).max(1))
            {
                for i in 0..3 {
                    let p = std::array::from_fn(|k| {
                        (t[i][k] + t[(i + 1) % 3][k]) * 0.5 + sf[k] - st[k]
                    });
                    if (0..3).any(|k| p[k] <= to.mesh.bbox_min[k] || p[k] >= to.mesh.bbox_max[k]) {
                        continue;
                    }
                    tested += 1;
                    if to.contains(p) != Some(true) {
                        continue;
                    }
                    let d = separation::closest_to_point(&to.tree, p);
                    let depth = d.squared.sqrt();
                    if depth > 1e-7 && -depth < best {
                        best = (-depth).max(broad);
                        weights = d.delta.map(|x| x.abs() / depth);
                        hotspot = plus(d.midpoint, st);
                    }
                }
                if tested > 96 {
                    break;
                }
            }
        }
    }
    let unresolved = best >= -1e-8;
    Contact {
        weights,
        clearance: if unresolved { 0. } else { best },
        hotspot: if unresolved { nearest } else { hotspot },
        approximate: true,
        unresolved,
    }
}
