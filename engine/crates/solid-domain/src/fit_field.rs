//! Reproducible surface deformation in assembly millimetres. The same map
//! is used for distance queries and the desktop inspection surface.
use super::ProcessKind;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
type Point = [f64; 3];
type Triangle = [Point; 3];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoreBias {
    pub axis: usize,
    pub center_mm: Point,
    pub span_mm: f64,
    pub diameter_mm: f64,
    pub loss_mm: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThermalGrid {
    pub origin: Point,
    pub pitch: Point,
    pub dimensions: [usize; 3],
    pub active: Vec<bool>,
    pub vectors: Vec<Point>,
    pub residual: f64,
    pub cooling: String,
}
fn linear(d: [usize; 3], p: [usize; 3]) -> usize {
    (p[2] * d[1] + p[1]) * d[0] + p[0]
}

impl ThermalGrid {
    pub fn build(
        origin: Point,
        pitch: Point,
        dimensions: [usize; 3],
        nodes: &[Point],
        elements: &[[usize; 8]],
        disp: &[Point],
        residual: f64,
        cooling: &str,
    ) -> Self {
        let index = |p: Point| std::array::from_fn(|i| ((p[i] - origin[i]) / pitch[i]).round() as usize);
        let shape = dimensions.map(|x| x + 1);
        let mut vectors = vec![[0.; 3]; shape.iter().product()];
        let mut active = vec![false; dimensions.iter().product()];
        for (&p, &v) in nodes.iter().zip(disp) {
            vectors[linear(shape, index(p))] = v;
        }
        for cell in elements {
            active[linear(dimensions, index(nodes[cell[0]]))] = true;
        }
        Self {
            origin,
            pitch,
            dimensions,
            active,
            vectors,
            residual,
            cooling: cooling.into(),
        }
    }
    pub fn valid(&self) -> bool {
        self.origin.iter().all(|x| x.is_finite())
            && self.dimensions.iter().all(|d| (1..=32).contains(d))
            && self.active.len() == self.dimensions.iter().product::<usize>()
            && self.vectors.len() == self.dimensions.map(|d| d + 1).iter().product::<usize>()
            && self.pitch.iter().all(|x| x.is_finite() && *x > 0.)
            && (0.0..=1e-5).contains(&self.residual)
            && self.active.contains(&true)
            && self.vectors.iter().flatten().all(|x| x.is_finite())
            && matches!(self.cooling.as_str(), "straight" | "conformal")
    }
    /// Trilinear nodal interpolation in model millimetres. Validate the
    /// field once before sampling a batch of surface vertices.
    pub fn displacement(&self, p: Point) -> Option<Point> {
        let t: Point = std::array::from_fn(|i| (p[i] - self.origin[i]) / self.pitch[i]);
        let d = self.dimensions;
        for i in 0..3 {
            if !(-1e-5..=d[i] as f64 + 1e-5).contains(&t[i]) {
                return None;
            }
        }
        let index = |mask: usize| {
            [
                (t[0] + if mask & 1 == 0 { 1e-6 } else { -1e-6 }).floor() as usize,
                (t[1] + if mask & 2 == 0 { 1e-6 } else { -1e-6 }).floor() as usize,
                (t[2] + if mask & 4 == 0 { 1e-6 } else { -1e-6 }).floor() as usize,
            ]
        };
        // A surface point on a cell boundary may only be incident to a
        // filled neighbour on one side. Do not interpolate through a void.
        let base = (0..8)
            .map(index)
            .find(|p| (0..3).all(|k| p[k] < d[k]) && self.active.get(linear(d, *p)) == Some(&true))?;
        let mut v = [0.; 3];
        for mask in 0..8usize {
            let q = std::array::from_fn(|i| base[i] + ((mask >> i) & 1));
            let weight = (0..3)
                .map(|i| (1. - (t[i] - q[i] as f64).abs()).clamp(0., 1.))
                .product::<f64>();
            let u = self.vectors.get(linear(d.map(|x| x + 1), q))?;
            for i in 0..3 {
                v[i] += weight * u[i]
            }
        }
        Some(v)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManufacturingField {
    pub process: ProcessKind,
    pub material: String,
    pub model: String,
    pub center_mm: Point,
    pub shrink_pct: Point,
    pub bores: Vec<BoreBias>,
    pub thermal: Option<ThermalGrid>,
    pub tolerance_3sigma_mm: f64,
    pub max_motion_mm: f64,
    pub issue: Option<String>,
}

impl ManufacturingField {
    pub fn valid(&self) -> bool {
        self.issue.is_none()
            && self.tolerance_3sigma_mm > 0.
            && !self.material.is_empty()
            && self.max_motion_mm.is_finite()
            && self.max_motion_mm >= 0.
            && self.center_mm.iter().all(|v| v.is_finite())
            && self.shrink_pct.iter().all(|v| v.is_finite() && v.abs() < 20.)
            && self
                .bores
                .iter()
                .all(|b| b.axis < 3 && b.diameter_mm > b.loss_mm && b.loss_mm > 0. && b.span_mm > 0.)
            && self.thermal.as_ref().is_none_or(ThermalGrid::valid)
            && self.thermal.is_some() == (self.process == ProcessKind::Mold)
    }
    pub fn displacement(&self, p: Point) -> Option<Point> {
        if self.issue.is_some() {
            return None;
        }
        let mut u: Point = std::array::from_fn(|k| -(p[k] - self.center_mm[k]) * self.shrink_pct[k] * 0.01);
        if let Some(grid) = &self.thermal {
            let v = grid.displacement(p)?;
            for k in 0..3 {
                u[k] += v[k];
            }
        }
        for b in &self.bores {
            if b.axis > 2 {
                return None;
            }
            if (p[b.axis] - b.center_mm[b.axis]).abs() > b.span_mm * 0.5 + 0.002 {
                continue;
            }
            let i = (b.axis + 1) % 3;
            let j = (b.axis + 2) % 3;
            let r = (p[i] - b.center_mm[i]).hypot(p[j] - b.center_mm[j]);
            if r > 1e-6 && (r - b.diameter_mm * 0.5).abs() < 0.002 {
                // Diameter loss is the total process bias for this bore,
                // not another radial shrink factor on top of bulk shrink.
                for k in [i, j] {
                    let radial = p[k] - b.center_mm[k];
                    u[k] = -(b.center_mm[k] - self.center_mm[k]) * self.shrink_pct[k] * 0.01
                        - radial * b.loss_mm / (2. * r);
                }
                break;
            }
        }
        u.iter().all(|v| v.is_finite()).then_some(u)
    }

    /// Conforming edge bisection captures curvature inside long source
    /// triangles. Adjacent faces use the same shared-edge length criterion.
    pub fn surface(&self, input: &[Triangle], magnification: f64) -> Result<(Vec<Triangle>, f64), String> {
        if !self.valid() || !magnification.is_finite() {
            return Err("Invalid displacement field".into());
        }
        let mut done = Vec::with_capacity(input.len());
        let mut queue = Vec::new();
        let mut mapped = HashMap::new();
        let mut peak = 0f64;
        for t in input {
            queue.push(*t);
            while let Some(tri) = queue.pop() {
                if let Some(g) = &self.thermal {
                    let mut longest = 1.;
                    let mut split = None;
                    for i in 0..3 {
                        let j = (i + 1) % 3;
                        let size = (0..3)
                            .map(|k| ((tri[i][k] - tri[j][k]) / g.pitch[k]).powi(2))
                            .sum::<f64>();
                        if size > longest {
                            longest = size;
                            split = Some(i)
                        }
                    }
                    if let Some(i) = split {
                        if done.len() + queue.len() > input.len() + 300_000 {
                            return Err("Thermal subdivision limit".into());
                        }
                        let j = (i + 1) % 3;
                        let k = (i + 2) % 3;
                        let m = std::array::from_fn(|r| (tri[i][r] + tri[j][r]) * 0.5);
                        if m == tri[i] || m == tri[j] {
                            return Err("Unresolvable thermal edge".into());
                        }
                        queue.push([tri[i], m, tri[k]]);
                        queue.push([m, tri[j], tri[k]]);
                        continue;
                    }
                }
                let mut q = tri;
                for (i, &p) in tri.iter().enumerate() {
                    let key = p.map(f64::to_bits);
                    if let Some(prior) = mapped.get(&key) {
                        q[i] = *prior;
                        continue;
                    }
                    let u = self
                        .displacement(p)
                        .ok_or("Surface extends outside the solved HEX8 cells")?;
                    peak = peak.max((u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt());
                    q[i] = std::array::from_fn(|k| p[k] + magnification * u[k]);
                    mapped.insert(key, q[i]);
                }
                done.push(q);
            }
        }
        Ok((done, peak))
    }
}
