//! Transfer a selected surface fill to the initial condition of a 3D
//! thermal estimate. This projection cannot resolve a through-thickness
//! fountain flow or fibre alignment. Each cell uses the closest surface
//! sample, with a stable vertex-index tie break on symmetric walls.
use crate::surface_fill::{Gate, Solution, Surface};
use solid_domain::mold_inputs::ThermalStart;
use solid_geometry::Point;

pub(super) struct Projection<'a> {
    surface: &'a Surface,
    fill: &'a Solution,
    gates: &'a [Gate],
    order: Vec<usize>,
    max_p: f64,
}

fn partition(order: &mut [usize], points: &[Point], axis: usize) {
    if order.len() <= 1 {
        return;
    }
    let (l, _, r) = order.select_nth_unstable_by(order.len() / 2, |&a, &b| {
        points[a][axis].total_cmp(&points[b][axis]).then(a.cmp(&b))
    });
    let next = (axis + 1) % 3;
    partition(l, points, next);
    partition(r, points, next);
}

fn closest(order: &[usize], points: &[Point], axis: usize, target: [f64; 3], best: &mut (f64, usize)) {
    if order.is_empty() {
        return;
    }
    let (l, rest) = order.split_at(order.len() / 2);
    let i = rest[0];
    let d: [f64; 3] = std::array::from_fn(|k| target[k] - points[i][k] as f64);
    let candidate = (d.iter().map(|x| x * x).sum::<f64>(), i);
    if candidate < *best {
        *best = candidate
    }
    let r = &rest[1..];
    let (near, far) = if d[axis] < 0. { (l, r) } else { (r, l) };
    let next = (axis + 1) % 3;
    closest(near, points, next, target, best);
    if d[axis] * d[axis] <= best.0 {
        closest(far, points, next, target, best)
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct PointLoad {
    pub temperature: f64,
    pub pressure_mpa: f64,
    /// Flow-axis dyad in Voigt order xx, yy, zz, xy, yz, xz.
    pub orientation: [f64; 6],
}

impl<'a> Projection<'a> {
    pub fn new(surface: &'a Surface, fill: &'a Solution, gates: &'a [Gate]) -> Self {
        let mut order = (0..surface.nodes.len()).collect::<Vec<_>>();
        partition(&mut order, &surface.nodes, 0);
        let max_p = fill.scalars.iter().map(|s| s[2] as f64).fold(0., f64::max);
        Self {
            surface,
            fill,
            gates,
            order,
            max_p,
        }
    }

    pub fn sample(&self, target: [f64; 3], pressure: f64, drop: f64) -> PointLoad {
        let mut best = (f64::INFINITY, usize::MAX);
        let points = &self.surface.nodes;
        closest(&self.order, points, 0, target, &mut best);
        let i = best.1;
        let [arrival, c, local] = self.fill.scalars[i];
        let gate_id = self.fill.source_gate[i];
        let gates = self.gates;
        let source = gates[gate_id as usize];
        // The packing drop is a section estimate. Use the normalized
        // fill-pressure gradient to distribute it spatially, without
        // substituting the fill pressure for the packing setpoint.
        let loss = if self.max_p > 0. {
            1. - local as f64 / self.max_p
        } else {
            0.
        };
        // Trace the steepest incident arrival-time gradient within this
        // gate's region. A seed lies directly downstream from the gate.
        let mut previous = source.point_mm;
        let mut slope = 0.;
        for &(j, d) in &self.surface.adjacent[i] {
            let j = j as usize;
            if self.fill.source_gate[j] != gate_id {
                continue;
            }
            let derivative = (arrival - self.fill.scalars[j][0]) / d;
            if derivative > slope {
                slope = derivative;
                previous = points[j];
            }
        }
        let [x, y, z]: [f64; 3] = std::array::from_fn(|k| points[i][k] as f64 - previous[k] as f64);
        let norm2 = x * x + y * y + z * z;
        let orientation = if norm2 > 1e-12 {
            [x * x, y * y, z * z, x * y, y * z, x * z].map(|a| a / norm2)
        } else {
            [1. / 3., 1. / 3., 1. / 3., 0., 0., 0.]
        };
        PointLoad {
            temperature: c as f64,
            pressure_mpa: pressure - loss * drop,
            orientation,
        }
    }
}

pub(super) struct Charge {
    pub start: ThermalStart,
    pub cells: Vec<PointLoad>,
    pub parent: Vec<Option<PointLoad>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closest_vertex_matches_exhaustive_search_including_ties() {
        let points = (0..161)
            .map(|i| [(i % 23) as f32, (i % 17) as f32, (i % 7) as f32])
            .collect::<Vec<_>>();
        let mut order = (0..points.len()).collect::<Vec<_>>();
        partition(&mut order, &points, 0);
        for i in 0..246 {
            let p = [
                (i % 41) as f64 * 0.5,
                (i % 24) as f64 * 0.5,
                (i % 13) as f64 * 0.5,
            ];
            let mut nearest = (f64::INFINITY, usize::MAX);
            closest(&order, &points, 0, p, &mut nearest);
            let mut expected = (f64::INFINITY, usize::MAX);
            for (j, q) in points.iter().enumerate() {
                let dsq = (0..3).map(|k| (p[k] - q[k] as f64).powi(2)).sum::<f64>();
                if (dsq, j) < expected {
                    expected = (dsq, j)
                }
            }
            assert_eq!(nearest, expected);
        }
    }
}
