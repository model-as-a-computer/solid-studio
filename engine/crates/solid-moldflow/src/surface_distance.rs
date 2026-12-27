//! Paired BVH traversal in the first mesh's coordinate space. Rigid motion is
//! a translation of B relative to A. No interpolation of rendered pixels.
use super::{add3, cross3, dot3, scale3, sub3, Aabb, BvhNode, MeshBvh};

type P = [f64; 3];
type Tri = [P; 3];
const EPS: f64 = 1e-8;

fn norm2(v: P) -> f64 {
    dot3(v, v)
}

fn project(p: P, [a, b, c]: Tri) -> P {
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let ap = sub3(p, a);
    let u = dot3(ab, ap);
    let v = dot3(ac, ap);
    if u <= 0. && v <= 0. {
        return a;
    }
    let bp = sub3(p, b);
    let u1 = dot3(ab, bp);
    let v1 = dot3(ac, bp);
    if u1 >= 0. && v1 <= u1 {
        return b;
    }
    let vc = u * v1 - u1 * v;
    if vc <= 0. && u >= 0. && u1 <= 0. && u > u1 {
        return add3(a, scale3(ab, u / (u - u1)));
    }
    let cp = sub3(p, c);
    let u2 = dot3(ab, cp);
    let v2 = dot3(ac, cp);
    if v2 >= 0. && u2 <= v2 {
        return c;
    }
    let vb = u2 * v - u * v2;
    if vb <= 0. && v >= 0. && v2 <= 0. && v > v2 {
        return add3(a, scale3(ac, v / (v - v2)));
    }
    let va = u1 * v2 - u2 * v1;
    let f = v1 - u1;
    let g = u2 - v2;
    if va <= 0. && f >= 0. && g >= 0. && f + g > 0. {
        return add3(b, scale3(sub3(c, b), f / (f + g)));
    }
    let area = va + vb + vc;
    if area <= 0. {
        return a;
    }
    add3(a, add3(scale3(ab, vb / area), scale3(ac, vc / area)))
}

#[derive(Clone, Copy)]
pub(crate) struct Distance {
    pub squared: f64,
    pub midpoint: P,
    pub delta: P,
}
impl Distance {
    fn update(&mut self, p: P, q: P) {
        let d2 = norm2(sub3(p, q));
        if d2 < self.squared {
            self.squared = d2;
            self.delta = sub3(q, p);
            self.midpoint = scale3(add3(p, q), 0.5);
        }
    }

    fn triangles(&mut self, a: Tri, b: Tri) {
        // Edge through face, including interior intersections with no coincident vertices.
        for (from, to) in [(a, b), (b, a)] {
            let n = cross3(sub3(to[1], to[0]), sub3(to[2], to[0]));
            for i in 0..3 {
                let p = from[i];
                self.update(p, project(p, to));
                if self.squared <= EPS * EPS {
                    return;
                }
                let q = from[(i + 1) % 3];
                let dp = dot3(n, sub3(p, to[0]));
                let dq = dot3(n, sub3(q, to[0]));
                if dp * dq < 0. {
                    let x = add3(p, scale3(sub3(q, p), dp / (dp - dq)));
                    if norm2(sub3(x, project(x, to))) <= EPS * EPS {
                        self.update(x, x);
                        return;
                    }
                }
            }
        }
        // Remaining candidates lie in the interiors of two non-parallel edges.
        // An endpoint or parallel minimum is already covered by vertex to face.
        for i in 0..3 {
            let p = a[i];
            let u = sub3(a[(i + 1) % 3], p);
            for j in 0..3 {
                let q = b[j];
                let v = sub3(b[(j + 1) % 3], q);
                let n = cross3(u, v);
                let denom = norm2(n);
                if denom <= 1e-26 * norm2(u) * norm2(v) {
                    continue;
                }
                let w = sub3(q, p);
                let s = dot3(cross3(w, v), n) / denom;
                let t = dot3(cross3(w, u), n) / denom;
                if (0.0..=1.).contains(&s) && (0.0..=1.).contains(&t) {
                    self.update(add3(p, scale3(u, s)), add3(q, scale3(v, t)));
                }
            }
        }
    }
}

fn bound(a: &Aabb, b: &Aabb, shift: P) -> f64 {
    let mut sum = 0.;
    for (i, s) in shift.iter().enumerate() {
        sum += (a.min[i] - b.max[i] - s)
            .max(b.min[i] + s - a.max[i])
            .max(0.)
            .powi(2);
    }
    sum
}
fn children(i: usize, j: usize, a: &BvhNode, b: &BvhNode) -> [(usize, usize); 2] {
    if !a.is_leaf
        && (b.is_leaf || norm2(sub3(a.bounds.max, a.bounds.min)) >= norm2(sub3(b.bounds.max, b.bounds.min)))
    {
        [(a.left as usize, j), (a.right_or_count as usize, j)]
    } else {
        [(i, b.left as usize), (i, b.right_or_count as usize)]
    }
}
fn ids<'a>(tree: &'a MeshBvh<'_>, n: &BvhNode) -> &'a [usize] {
    let start = n.left as usize;
    &tree.tri_indices[start..start + n.right_or_count as usize]
}
pub(crate) fn closest_to_point(tree: &MeshBvh<'_>, p: P) -> Distance {
    let mut hit = Distance {
        squared: f64::INFINITY,
        midpoint: p,
        delta: [0.; 3],
    };
    let mut stack = vec![0usize];
    while let Some(i) = stack.pop() {
        let node = &tree.nodes[i];
        let q = std::array::from_fn(|k| p[k].clamp(node.bounds.min[k], node.bounds.max[k]));
        if norm2(sub3(p, q)) >= hit.squared {
            continue;
        }
        if node.is_leaf {
            for &j in ids(tree, node) {
                hit.update(p, project(p, tree.mesh.tris[j]));
            }
        } else {
            stack.push(node.left as usize);
            stack.push(node.right_or_count as usize);
        }
    }
    hit
}
pub(crate) fn closest(a: &MeshBvh<'_>, b: &MeshBvh<'_>, shift: P) -> Distance {
    let mut result = Distance {
        squared: f64::INFINITY,
        midpoint: [0.; 3],
        delta: [0.; 3],
    };
    let mut stack = vec![(0usize, 0usize, 0.)];
    while let Some((i, j, d2)) = stack.pop() {
        if d2 >= result.squared {
            continue;
        }
        let left = &a.nodes[i];
        let right = &b.nodes[j];
        if left.is_leaf && right.is_leaf {
            for &k in ids(a, left) {
                let u = a.mesh.tris[k];
                let mut ub = Aabb::empty();
                ub.expand_tri(&u);
                if bound(&ub, &right.bounds, shift) >= result.squared {
                    continue;
                }
                for &l in ids(b, right) {
                    let v = b.mesh.tris[l];
                    let mut vb = Aabb::empty();
                    vb.expand_tri(&v);
                    if bound(&ub, &vb, shift) >= result.squared {
                        continue;
                    }
                    result.triangles(u, v.map(|p| add3(p, shift)));
                    if result.squared <= EPS * EPS {
                        return result;
                    }
                }
            }
        } else {
            let mut pairs = children(i, j, left, right)
                .map(|(k, l)| (k, l, bound(&a.nodes[k].bounds, &b.nodes[l].bounds, shift)));
            if pairs[0].2 < pairs[1].2 {
                pairs.swap(0, 1);
            }
            for pair in pairs {
                if pair.2 < result.squared {
                    stack.push(pair);
                }
            }
        }
    }
    result
}

// Intersect the time interval during which two translated 1-D projections
// overlap. The same interval must work on every separating axis.
fn slab(window: &mut [f64; 2], minimum: f64, maximum: f64, speed: f64) -> bool {
    if speed.abs() <= 1e-14 {
        return minimum <= 0. && maximum >= 0.;
    }
    let a = minimum / speed;
    let b = maximum / speed;
    window[0] = window[0].max(a.min(b));
    window[1] = window[1].min(a.max(b));
    window[0] <= window[1]
}

pub(crate) fn box_window(
    left: [P; 2],
    right: [P; 2],
    speed: P,
    pad: f64,
    mut range: [f64; 2],
) -> Option<[f64; 2]> {
    for k in 0..3 {
        let lo = left[0][k] - right[1][k] - pad;
        let hi = left[1][k] - right[0][k] + pad;
        if lo > hi || !slab(&mut range, lo, hi, speed[k]) {
            return None;
        }
    }
    Some(range)
}

fn swept(a: Tri, b: Tri, speed: P, mut window: [f64; 2]) -> Option<f64> {
    let edges = |t: Tri| [sub3(t[1], t[0]), sub3(t[2], t[1]), sub3(t[0], t[2])];
    let u = edges(a);
    let v = edges(b);
    let na = cross3(u[0], u[1]);
    let nb = cross3(v[0], v[1]);
    let mut overlap = |axis: P| {
        let len = norm2(axis).sqrt();
        if len <= 1e-15 {
            return true;
        }
        let range = |triangle: Tri| {
            let [l, m, r] = triangle.map(|p| dot3(p, axis));
            (l.min(m).min(r), l.max(m).max(r))
        };
        let x = range(a);
        let y = range(b);
        slab(
            &mut window,
            x.0 - y.1 - EPS * len,
            x.1 - y.0 + EPS * len,
            dot3(speed, axis),
        )
    };
    if !overlap(na) || !overlap(nb) {
        return None;
    }
    for e in u {
        for f in v {
            if !overlap(cross3(e, f)) {
                return None;
            }
        }
    }
    // Coplanar triangles also require axes in their plane.
    for k in 0..3 {
        if !overlap(cross3(na, u[k])) || !overlap(cross3(nb, v[k])) {
            return None;
        }
    }
    Some(window[0])
}

/// Earliest possible surface contact, including an event between sampled poses.
/// Callers must also test containment at the starting pose.
pub(crate) fn first_contact(a: &MeshBvh<'_>, b: &MeshBvh<'_>, speed: P) -> Option<f64> {
    let mut first = f64::INFINITY;
    let mut stack = vec![(0usize, 0usize, [0., 1.])];
    while let Some((i, j, range)) = stack.pop() {
        if range[0] >= first {
            continue;
        }
        let left = &a.nodes[i];
        let right = &b.nodes[j];
        let bounds = |n: &BvhNode| [n.bounds.min, n.bounds.max];
        let Some(range) = box_window(bounds(left), bounds(right), speed, EPS, range) else {
            continue;
        };
        if left.is_leaf && right.is_leaf {
            for &k in ids(a, left) {
                let u = a.mesh.tris[k];
                for &l in ids(b, right) {
                    if let Some(t) = swept(u, b.mesh.tris[l], speed, range) {
                        first = first.min(t);
                        if first == 0. {
                            return Some(first);
                        }
                    }
                }
            }
        } else {
            for (k, l) in children(i, j, left, right) {
                stack.push((k, l, range));
            }
        }
    }
    first.is_finite().then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edge_interior_distance_and_tunnelling() {
        let a = [[-2., 0., 0.], [2., 0., 0.], [0., -3., 0.]];
        let b = [[0., -1., 2.], [0., 1., 2.], [0., 0., 3.]];
        let mut d = Distance {
            squared: f64::INFINITY,
            midpoint: [0.; 3],
            delta: [0.; 3],
        };
        d.triangles(a, b);
        assert!((d.squared - 4.).abs() < EPS);
        let hit = swept(a, b, [0., 0., -7.], [0., 1.]).unwrap();
        assert!((hit - 2. / 7.).abs() < EPS);
        let start = b.map(|p| add3(p, [5., 0., 0.]));
        assert!(swept(a, start, [0., 0., -7.], [0., 1.]).is_none());
        let translated = a.map(|p| add3(p, [5., 0., 0.]));
        assert!((swept(a, translated, [-10., 0., 0.], [0., 1.]).unwrap() - 0.1).abs() < EPS);
        assert!(swept(a, translated, [0., 3., 0.], [0., 1.]).is_none());
    }
}

/// Exact translation distance to separate two overlapping, verified convex
/// polyhedra. Include both face normals and edge cross products. Triangulation
/// adds redundant candidate axes, which cannot shorten the true minimum.
pub(crate) fn convex_penetration(a: &super::TriMeshMm, b: &super::TriMeshMm, shift: P) -> Option<(f64, P)> {
    fn axes(mesh: &super::TriMeshMm, offset: P) -> Option<(Vec<P>, Vec<P>, Vec<P>)> {
        // Bound the quadratic convexity check. A large or concave mesh
        // continues through the material interval test.
        if mesh.tris.len() > 160 {
            return None;
        }
        let mut points = Vec::new();
        let mut edges = Vec::new();
        let mut normals = Vec::new();
        let insert = |dirs: &mut Vec<P>, d: P| {
            if !dirs.iter().any(|v| norm2(cross3(d, *v)) < 1e-22) {
                dirs.push(d)
            }
        };
        for tri in &mesh.tris {
            for i in 0..3 {
                let p = add3(tri[i], offset);
                if !points.contains(&p) {
                    points.push(p)
                }
                let edge = sub3(tri[(i + 1) % 3], tri[i]);
                let len = norm2(edge).sqrt();
                if len < 1e-9 {
                    return None;
                }
                insert(&mut edges, scale3(edge, 1. / len));
            }
        }
        for (tri, &n) in mesh.tris.iter().zip(&mesh.normals) {
            let p = add3(tri[0], offset);
            if norm2(n) < 0.999999 || points.iter().any(|q| dot3(n, sub3(*q, p)) > 1e-8) {
                return None;
            }
            insert(&mut normals, n);
        }
        Some((points, edges, normals))
    }
    let (pa, ea, na) = axes(a, [0.; 3])?;
    let (pb, eb, nb) = axes(b, shift)?;
    let project = |p: &[P], n: P| {
        p.iter()
            .map(|x| dot3(*x, n))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                (x.min(lo), x.max(hi))
            })
    };
    let mut best = f64::INFINITY;
    let mut depth = |n: P| {
        let (amin, amax) = project(&pa, n);
        let (bmin, bmax) = project(&pb, n);
        best = best.min((amax - bmin).min(bmax - amin));
    };
    for &axis in na.iter().chain(&nb) {
        depth(axis)
    }
    for u in &ea {
        for v in &eb {
            let n = cross3(*u, *v);
            let len = norm2(n).sqrt();
            if len > 1e-12 {
                depth(scale3(n, 1. / len))
            }
        }
    }
    if best < -EPS || !best.is_finite() {
        return None;
    }
    // Clip triangle edges against the other body's face planes. The
    // average of the surviving points is inside both convex solids, even
    // if neither solid has an original vertex in the intersection.
    let mut count = 0;
    let mut sum = [0.; 3];
    for (from, sf, to, st) in [(a, [0.; 3], b, shift), (b, shift, a, [0.; 3])] {
        for tri in &from.tris {
            for k in 0..3 {
                let p = add3(tri[k], sf);
                let dir = sub3(tri[(k + 1) % 3], tri[k]);
                let (mut lo, mut hi) = (0f64, 1f64);
                for (t, &n) in to.tris.iter().zip(&to.normals) {
                    let d = dot3(n, sub3(add3(t[0], st), p));
                    let slope = dot3(n, dir);
                    if slope.abs() < 1e-12 {
                        if d < -EPS {
                            lo = 2.;
                            break;
                        }
                    } else if slope < 0. {
                        lo = lo.max(d / slope)
                    } else {
                        hi = hi.min(d / slope)
                    }
                    if lo > hi + 1e-10 {
                        break;
                    }
                }
                if lo <= hi + 1e-10 {
                    sum = add3(sum, add3(p, scale3(dir, (lo + hi) * 0.5)));
                    count += 1;
                }
            }
        }
    }
    if count == 0 {
        return None;
    }
    Some((best.max(0.), scale3(sum, 1. / count as f64)))
}
