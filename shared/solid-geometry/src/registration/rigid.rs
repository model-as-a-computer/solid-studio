//! Independent physical-size comparison. Area moments, unlike a vertex PCA,
//! are invariant to subdivisions of a planar facet. No CAD labels, scale
//! fitting or reflections. A low score alone never specifies an assembly pose.
use super::{centroid, Closest, Point, Triangle};
use serde::Serialize;
use std::array::from_fn;

type V = [f64; 3];
type M = [V; 3];
const I: M = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn sub(a: V, b: V) -> V {
    from_fn(|k| a[k] - b[k])
}
fn cross(a: V, b: V) -> V {
    from_fn(|k| a[(k + 1) % 3] * b[(k + 2) % 3] - a[(k + 2) % 3] * b[(k + 1) % 3])
}
fn transpose(m: M) -> M {
    from_fn(|i| from_fn(|j| m[j][i]))
}
fn product(a: M, b: M) -> M {
    let bt = transpose(b);
    from_fn(|i| from_fn(|j| dot(a[i], bt[j])))
}
fn apply(m: M, p: V) -> V {
    m.map(|r| dot(r, p))
}

fn principal(mut c: M) -> (V, M) {
    let mut basis = I;
    for _ in 0..32 {
        let &(i, j) = [(0, 1), (1, 2), (0, 2)]
            .iter()
            .max_by(|&&(i, j), &&(p, q)| c[i][j].abs().total_cmp(&c[p][q].abs()))
            .unwrap();
        if c[i][j].abs() < 1e-12 {
            break;
        }
        let (s, cos) = (0.5 * (2. * c[i][j]).atan2(c[i][i] - c[j][j])).sin_cos();
        let mut r = I;
        r[i][i] = cos;
        r[j][j] = cos;
        r[i][j] = s;
        r[j][i] = -s;
        c = product(product(r, c), transpose(r));
        basis = product(r, basis);
    }
    let mut order = [0, 1, 2];
    order.sort_by(|&a, &b| c[b][b].total_cmp(&c[a][a]));
    let [u, v, _] = order.map(|k| basis[k]);
    (order.map(|k| c[k][k].max(0.).sqrt()), [u, v, cross(u, v)])
}

pub struct Signature {
    area: f64,
    center: V,
    spread: V,
    axes: M,
}
impl Signature {
    pub fn new(mesh: &[Triangle]) -> Option<Self> {
        let (lo, hi) = crate::bounds(mesh).ok()?;
        let base: V = from_fn(|i| (lo[i] as f64 + hi[i] as f64) * 0.5);
        let mut area = 0.;
        let mut mean = [0.; 3];
        let mut second = [[0.; 3]; 3];
        for t in mesh {
            let p = t.map(|v| sub(v.map(f64::from), base));
            let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
            let w = dot(n, n).sqrt() / 6.;
            area += 3. * w;
            // Edge-midpoint quadrature is exact through degree two.
            for i in 0..3 {
                let m: V = from_fn(|k| (p[i][k] + p[(i + 1) % 3][k]) * 0.5);
                for j in 0..3 {
                    mean[j] += w * m[j];
                    for k in 0..3 {
                        second[j][k] += w * m[j] * m[k];
                    }
                }
            }
        }
        if !area.is_finite() || area <= 1e-9 {
            return None;
        }
        let mean = mean.map(|x| x / area);
        let (spread, axes) = principal(from_fn(|j| {
            from_fn(|k| second[j][k] / area - mean[j] * mean[k])
        }));
        (spread[2] > 1e-5).then_some(Self {
            area,
            center: from_fn(|j| base[j] + mean[j]),
            spread,
            axes,
        })
    }
    pub fn comparable(&self, other: &Self) -> bool {
        (0.9..=1.1).contains(&(other.area / self.area))
            && (0..3)
                .all(|i| (self.spread[i] - other.spread[i]).abs() <= 0.5 + 0.08 * self.spread[i])
    }
}

#[derive(Serialize)]
pub struct Fit {
    pub rotation: M,
    pub translation_mm: V,
    pub pose_tied: bool,
    pub source_p95_mm: f64,
    pub reference_p95_mm: f64,
    pub worst_mm: f64,
    pub samples: usize,
}
impl Fit {
    pub fn passes(&self) -> bool {
        self.source_p95_mm.max(self.reference_p95_mm) <= 0.5 && self.worst_mm <= 1.
    }
}
fn residual(mesh: &[Triangle], tree: &Closest) -> Result<(f64, f64), String> {
    let mut ds = Vec::with_capacity(mesh.len() * 4);
    let mut worst = 0f64;
    for t in mesh {
        for p in [t[0], t[1], t[2], centroid(t)] {
            let d = tree.on_surface(p)?.0;
            ds.push(d);
            worst = worst.max(d);
        }
    }
    let k = (ds.len() - 1) * 95 / 100;
    Ok((*ds.select_nth_unstable_by(k, f64::total_cmp).1, worst))
}

/// Align the source in reference coordinates. Keep competing orientations
/// visible even if the shape is symmetric. Never transfer annotations here.
pub fn compare(reference: &[Triangle], source: &[Triangle]) -> Result<Option<Fit>, String> {
    let (Some(a), Some(b)) = (Signature::new(reference), Signature::new(source)) else {
        return Ok(None);
    };
    if !a.comparable(&b) {
        return Ok(None);
    }
    let target = Closest::new(reference)?;
    let other = Closest::new(source)?;
    let transform = |r: M, p: Point, x: V, y: V| -> Point {
        let q = apply(r, sub(p.map(f64::from), x));
        from_fn(|i| (q[i] + y[i]) as f32)
    };
    let mut options: Vec<(f64, M)> = Vec::new();
    for (u, v) in [(a.axes, b.axes), (I, I)] {
        for (order, parity) in [
            ([0, 1, 2], 1.),
            ([1, 2, 0], 1.),
            ([2, 0, 1], 1.),
            ([1, 0, 2], -1.),
            ([0, 2, 1], -1.),
            ([2, 1, 0], -1.),
        ] {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    let sign = [x, y, x * y * parity];
                    let r = product(transpose(u), from_fn(|i| v[order[i]].map(|z| z * sign[i])));
                    if options
                        .iter()
                        .any(|(_, p)| (0..3).all(|k| dot(p[k], r[k]) > 0.999999))
                    {
                        continue;
                    }
                    let mut score = 0.;
                    for (mesh, tree, m, origin, dest) in [
                        (source, &target, r, b.center, a.center),
                        (reference, &other, transpose(r), a.center, b.center),
                    ] {
                        for t in mesh.iter().step_by((mesh.len() / 192).max(1)) {
                            let q = transform(m, centroid(t), origin, dest);
                            score += tree.on_surface(q)?.0;
                        }
                    }
                    options.push((score, r));
                }
            }
        }
    }
    options.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (score, rotation) = options[0];
    let pose_tied = options
        .iter()
        .skip(1)
        .any(|(s, _)| *s <= score * 1.2 + 0.001);
    let placed: Vec<_> = source
        .iter()
        .map(|t| t.map(|p| transform(rotation, p, b.center, a.center)))
        .collect();
    let (fwd, x) = residual(&placed, &target)?;
    let (rev, y) = residual(reference, &Closest::new(&placed)?)?;
    Ok(Some(Fit {
        rotation,
        translation_mm: sub(a.center, apply(rotation, b.center)),
        pose_tied,
        source_p95_mm: fwd,
        reference_p95_mm: rev,
        worst_mm: x.max(y),
        samples: 4 * (reference.len() + source.len()),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotated_and_retessellated_asymmetric_body() {
        let [a, b, c, d] = [[0., 0., 0.], [23., 0., 0.], [2., 17., 0.], [1., 2., 10.]];
        let mesh = [[a, c, b], [a, b, d], [a, d, c], [b, c, d]];
        let (s, k) = 0.71f32.sin_cos();
        let rotated =
            mesh.map(|t| t.map(|[x, y, z]| [k * x + s * z + 127., y - 38., -s * x + k * z + 14.]));
        let mut reference = mesh[1..].to_vec();
        let m = centroid(&mesh[0]);
        reference.extend([[a, c, m], [c, b, m], [b, a, m]]);
        let fit = compare(&reference, &rotated).unwrap().unwrap();
        assert!(fit.passes() && fit.worst_mm < 0.001 && !fit.pose_tied);
        let [i, j, k] = fit.rotation;
        assert!((dot(i, cross(j, k)) - 1.).abs() < 1e-9);
        assert!(compare(&mesh, &mesh.map(|t| t.map(|[x, y, z]| [-x, y, z])))
            .unwrap()
            .is_none_or(|f| !f.passes()));
        assert!(compare(&mesh, &mesh.map(|t| t.map(|p| p.map(|x| x * 1.2))))
            .unwrap()
            .is_none());
    }
}
