//! Review-only registration of two differently tessellated surfaces.
//! Legacy annotation transfer is restricted to the 24 proper signed axis permutations.
//! A uniform size ratio is used to compare distances and map annotations.
//! The candidate is returned at its physical size in reference orientation.
//! Never use this approximate alignment to assert CAD identity.
use crate::{bounds, dfm::indexed, Point, Triangle};
use makepad_csg_math::dvec3;
use makepad_csg_mesh::bvh::Bvh;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub mod rigid;

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Topology {
    pub open_edges: usize,
    pub crowded_edges: usize,
    pub winding_conflicts: usize,
    pub repeated_triangles: usize,
}
impl Topology {
    pub fn defects(&self) -> bool {
        self.open_edges + self.crowded_edges + self.winding_conflicts + self.repeated_triangles > 0
    }
}

pub fn inspect(mesh: &[Triangle]) -> Result<Topology, String> {
    let m = indexed(mesh)?;
    let mut edges: HashMap<(u32, u32), (usize, usize)> = HashMap::new();
    let mut faces = std::collections::HashSet::new();
    let mut result = Topology::default();
    for mut face in m.triangles {
        for j in 0..3 {
            let (a, b) = (face[j], face[(j + 1) % 3]);
            let counter = edges.entry((a.min(b), a.max(b))).or_default();
            counter.0 += 1;
            counter.1 += usize::from(a < b);
        }
        face.sort_unstable();
        result.repeated_triangles += usize::from(!faces.insert(face));
    }
    for (count, up) in edges.into_values() {
        match count {
            1 => result.open_edges += 1,
            2 if up != 1 => result.winding_conflicts += 1,
            2 => (),
            _ => result.crowded_edges += 1,
        }
    }
    Ok(result)
}

pub struct Closest(Bvh);
impl Closest {
    /// Zero-pose interference witness. Only meaningful for a validated
    /// closed mesh. Surface contact alone has no positive interior depth.
    pub fn interior_depth(&self, point: Point) -> Result<f64, String> {
        let [x, y, z] = point.map(f64::from);
        if self.0.inside(dvec3(x, y, z)) {
            Ok(self.on_surface(point)?.0)
        } else {
            Ok(0.)
        }
    }

    pub fn new(mesh: &[Triangle]) -> Result<Self, String> {
        Ok(Self(Bvh::build(&indexed(mesh)?)))
    }
    pub fn on_surface(&self, point: Point) -> Result<(f64, Point, usize), String> {
        let [x, y, z] = point.map(|x| x as f64);
        let (distance, p, index) = self.0.closest(dvec3(x, y, z)).ok_or("No surface found")?;
        if !distance.is_finite() {
            return Err("Nonfinite surface distance".into());
        }
        Ok((distance, [p.x as f32, p.y as f32, p.z as f32], index as usize))
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Registration {
    pub source_center: Point,
    pub reference_center: Point,
    pub axes: [usize; 3],
    pub signs: Point,
    pub ratio: f32,
    pub p95_mm: f64,
    pub worst_mm: f64,
    pub samples: usize,
}

fn center(mesh: &[Triangle]) -> Result<(Point, Point), String> {
    let (lo, hi) = bounds(mesh)?;
    let size: Point = std::array::from_fn(|k| hi[k] - lo[k]);
    if size.iter().any(|x| !x.is_finite() || *x < 1e-5) {
        return Err("Invalid reference extents".into());
    }
    Ok((std::array::from_fn(|k| lo[k] + size[k] * 0.5), size))
}

fn centroid(t: &Triangle) -> Point {
    std::array::from_fn(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.)
}

impl Registration {
    pub fn physical(&self, p: Point) -> Point {
        std::array::from_fn(|k| {
            let i = self.axes[k];
            self.reference_center[k] + (p[i] - self.source_center[i]) * self.signs[k]
        })
    }
    pub fn annotation(&self, p: Point) -> Point {
        std::array::from_fn(|k| self.reference_center[k] + (p[k] - self.reference_center[k]) * self.ratio)
    }
    fn compare(&self, p: Point) -> Point {
        let transformed = self.physical(p);
        std::array::from_fn(|k| {
            self.reference_center[k] + (transformed[k] - self.reference_center[k]) / self.ratio
        })
    }
}

/// Find an unambiguous orientation, then measure the residual in both
/// directions using every corner and triangle centre (in reference mm).
pub fn register(reference: &[Triangle], source: &[Triangle]) -> Result<Registration, String> {
    let (reference_center, a) = center(reference)?;
    let (source_center, b) = center(source)?;
    let model = Closest::new(reference)?;
    let mut options = Vec::new();
    for (axes, parity) in [
        ([0, 1, 2], 1.),
        ([1, 2, 0], 1.),
        ([2, 0, 1], 1.),
        ([1, 0, 2], -1.),
        ([0, 2, 1], -1.),
        ([2, 1, 0], -1.),
    ] {
        let ratio = (0..3).map(|i| a[i] * b[axes[i]]).sum::<f32>() / a.iter().map(|x| x * x).sum::<f32>();
        // Restrict study transfer to nearby sizes and near-isotropic
        // changes. This is a review tolerance, never an acceptance limit.
        if !(0.98..=1.02).contains(&ratio) || (0..3).any(|i| (b[axes[i]] - ratio * a[i]).abs() > 0.5) {
            continue;
        }
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                let fit = Registration {
                    source_center,
                    reference_center,
                    axes,
                    signs: [x, y, x * y * parity],
                    ratio,
                    p95_mm: 0.,
                    worst_mm: 0.,
                    samples: 0,
                };
                let mut total = 0.;
                for tri in source.iter().step_by((source.len() / 1024).max(1)) {
                    total += model.on_surface(fit.compare(centroid(tri)))?.0;
                }
                options.push((total, fit))
            }
        }
    }
    options.sort_by(|a, b| a.0.total_cmp(&b.0));
    let Some(&(score, mut best)) = options.first() else {
        return Err("尺寸或比例不匹配，无法映射档案浇口".into());
    };
    if options
        .get(1)
        .is_some_and(|(second, _)| *second <= score * 1.2 + 1e-5)
    {
        return Err("方向不唯一，无法确定档案浇口对应面".into());
    }
    let aligned = source
        .iter()
        .map(|t| t.map(|p| best.compare(p)))
        .collect::<Vec<_>>();
    let candidate = Closest::new(&aligned)?;
    let mut residual = Vec::with_capacity(4 * (reference.len() + source.len()));
    for (target, triangles) in [(&model, aligned.as_slice()), (&candidate, reference)] {
        for tri in triangles {
            for p in [tri[0], tri[1], tri[2], centroid(tri)] {
                residual.push(target.on_surface(p)?.0)
            }
        }
    }
    residual.sort_unstable_by(f64::total_cmp);
    best.samples = residual.len();
    best.p95_mm = residual[(best.samples - 1) * 95 / 100];
    best.worst_mm = residual[best.samples - 1];
    Ok(best)
}
