//! Equivalent static resultants on the represented HEX faces. A contact
//! cell is a resolution-dependent screen. It does not predict a drop
//! pulse, bolt preload or the wetted surfaces of a sealed pressure vessel.
use super::*;
use solid_domain::LoadDistribution;

const FACES: [[[usize; 4]; 2]; 3] = [
    [[0, 3, 7, 4], [1, 2, 6, 5]],
    [[0, 1, 5, 4], [3, 2, 6, 7]],
    [[0, 1, 2, 3], [4, 5, 6, 7]],
];

pub(super) fn model(case: &Case) -> &'static str {
    match case.scenario.as_str() {
        "torque" => "tangential_couple",
        "fastener_clamp" => "central_contact_patch",
        "drop_enclosure" => "corner_contact_patch",
        "internal_pressure" => "uniform_face_traction",
        "custom" if matches!(case.loaded, Face::Pick { .. }) => "nearest_picked_node",
        "custom" => "specified_face_nodes",
        _ => "cantilever_end_nodes",
    }
}

fn center(nodes: &[[f64; 3]], ids: &[usize]) -> [f64; 3] {
    std::array::from_fn(|i| ids.iter().map(|&j| nodes[j][i]).sum::<f64>() / ids.len() as f64)
}
fn norm(v: [f64; 3]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}
fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    norm(std::array::from_fn(|k| a[k] - b[k]))
}

pub(super) struct Grid<'a> {
    pub nodes: &'a [[f64; 3]],
    pub elements: &'a [[usize; 8]],
    pub pitch: [f64; 3],
}

impl Grid<'_> {
    /// Integrate a constant traction over complete, exterior grid faces.
    /// Each bilinear quadrilateral contributes one quarter to each corner.
    /// Endpoint and pick filters are applied before this operation.
    fn patch(
        &self,
        case: &Case,
        candidates: &[usize],
        axis: usize,
    ) -> Result<(BTreeMap<usize, f64>, f64), String> {
        let mask: std::collections::HashSet<_> = candidates.iter().copied().collect();
        let mut counts = BTreeMap::<[usize; 4], u8>::new();
        for elem in self.elements {
            for face in FACES[axis] {
                let mut ids = face.map(|j| elem[j]);
                if ids.iter().all(|i| mask.contains(i)) {
                    ids.sort_unstable();
                    *counts.entry(ids).or_default() += 1;
                }
            }
        }
        let target = match case.loaded {
            Face::Pick { point_mm, .. } => point_mm.map(f64::from),
            _ if case.scenario == "drop_enclosure" => std::array::from_fn(|k| {
                candidates
                    .iter()
                    .map(|&i| self.nodes[i][k])
                    .fold(f64::INFINITY, f64::min)
            }),
            _ => center(self.nodes, candidates),
        };
        let quads: Vec<_> = counts
            .into_iter()
            .filter(|(_, n)| *n == 1)
            .map(|(ids, _)| (ids, distance(center(self.nodes, &ids), target)))
            .collect();
        let nearest = quads.iter().map(|(_, d)| *d).fold(f64::INFINITY, f64::min);
        let area = self.pitch[(axis + 1) % 3] * self.pitch[(axis + 2) % 3];
        let mut tributary = BTreeMap::new();
        let mut total = 0.;
        for (quad, d) in quads {
            if case.scenario != "internal_pressure" && d > nearest + 1e-7 {
                continue;
            }
            total += area;
            for i in quad {
                *tributary.entry(i).or_default() += area / 4.;
            }
        }
        if !total.is_finite() || total <= 0. {
            return Err("载荷方向与受力面不匹配，或网格无法分辨完整受力区域".into());
        }
        Ok((tributary, total))
    }

    pub(super) fn apply(
        &self,
        case: &Case,
        applied: &mut Vec<usize>,
        axis: [f64; 3],
        force: f64,
    ) -> Result<(Vec<[f64; 3]>, f64, LoadDistribution), String> {
        let mut area = None;
        let mut moment = 0.;
        let k = axis
            .iter()
            .position(|d| d.abs() == 1.)
            .ok_or("载荷方向无效")?;
        let mut vectors = Vec::new();
        match case.scenario.as_str() {
            "torque" => {
                let c = center(self.nodes, applied);
                let mut length = 0.;
                let mut second = 0.;
                for &idx in applied.iter() {
                    let [x, y, z] = std::array::from_fn(|j| self.nodes[idx][j] - c[j]);
                    let v = [
                        axis[1] * z - axis[2] * y,
                        axis[2] * x - axis[0] * z,
                        axis[0] * y - axis[1] * x,
                    ];
                    let r = norm(v);
                    length += r;
                    second += r * r;
                    vectors.push(v);
                }
                if length < 1e-7 {
                    return Err("扭转载荷缺少力臂".into());
                }
                for v in &mut vectors {
                    *v = v.map(|x| x * force / length);
                }
                moment = second * force / length;
            }
            "internal_pressure" | "fastener_clamp" | "drop_enclosure" => {
                let (weights, total) = self.patch(case, applied, k)?;
                area = Some(total);
                applied.clear();
                for (i, a) in weights {
                    applied.push(i);
                    vectors.push(axis.map(|x| x * force * a / total));
                }
            }
            _ => {
                if case.scenario == "custom" {
                    if let Face::Pick { point_mm, .. } = case.loaded {
                        let dist = |&i: &usize| distance(self.nodes[i], point_mm.map(f64::from));
                        let best = applied.iter().map(dist).fold(f64::INFINITY, f64::min);
                        applied.retain(|i| dist(i) <= best + 1e-7);
                    }
                }
                vectors = vec![axis.map(|x| x * force / applied.len() as f64); applied.len()];
            }
        }
        let resultant_n = std::array::from_fn(|j| vectors.iter().map(|v| v[j]).sum::<f64>());
        let sum = vectors.iter().copied().map(norm).sum::<f64>();
        let expected = if case.scenario == "torque" {
            [0.; 3]
        } else {
            axis.map(|x| x * force)
        };
        if !sum.is_finite()
            || (sum - force).abs() > 1e-7 * force
            || distance(expected, resultant_n) > 1e-7 * force
        {
            return Err("载荷合力不守恒".into());
        }
        let report = LoadDistribution {
            scenario: case.scenario.clone(),
            model: model(case).into(),
            resultant_n,
            grid_area_mm2: area,
            traction_mpa: area.map(|a| force / a),
            peak_node_n: vectors.iter().copied().map(norm).fold(0., f64::max),
        };
        Ok((vectors, moment, report))
    }
}
