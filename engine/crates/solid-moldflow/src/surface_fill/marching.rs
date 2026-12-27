//! First-order fast marching on the member's triangular surface. We keep
//! a separate time field per gate during the solve. This prevents the
//! upwind step from blending fronts that originate at different gates.
use super::*;

pub(super) struct Times {
    pub first: Vec<f32>,
    pub owner: Vec<u8>,
    pub per_gate: Vec<Vec<f32>>,
}

/// Two accepted corners U and V define a plane wave crossing their shared
/// edge. Minimize T(p) + |Q - p| / speed over points p on UV. Use an
/// interior update only when the characteristic actually comes through
/// this edge and the step is causal. One-sided steps are handled separately.
fn upwind(u: Point, v: Point, q: Point, tu: f32, tv: f32, speed: f32) -> Option<f32> {
    let e = minus(v, u);
    let r = minus(q, u);
    let length = dot(e, e).sqrt();
    let slope = speed * (tv - tu) / length;
    if slope.abs() >= 1. {
        return None;
    }
    let along = dot(e, r) / length;
    let perpendicular = (dot(r, r) - along * along).max(0.).sqrt();
    let normal_speed = (1. - slope * slope).sqrt();
    let origin = along - perpendicular * slope / normal_speed;
    if origin <= 0. || origin >= length {
        return None;
    }
    let candidate = tu + (slope * along + perpendicular * normal_speed) / speed;
    (candidate >= tu.max(tv)).then_some(candidate)
}

impl Surface {
    fn march(&self, gate: &Gate, speed: f32) -> Vec<f32> {
        let mut front = BinaryHeap::new();
        let mut times = vec![f32::INFINITY; self.nodes.len()];
        let mut accepted = vec![false; self.nodes.len()];
        // The original triangle is a convex planar patch, so the direct
        // segment to each subdivision vertex stays on this surface. Seed
        // true distances even for a large face with many subdivisions.
        let begin = gate.face * self.subfaces;
        for tri in &self.triangles[begin..begin + self.subfaces] {
            for &v in tri {
                let index = v as usize;
                if times[index].is_finite() {
                    continue;
                }
                let at = gate.delay_s + distance(gate.point_mm, self.nodes[index]) / speed;
                times[index] = at;
                front.push(Arrival { at, index });
            }
        }
        while let Some(Arrival { index: i, at: t }) = front.pop() {
            if accepted[i] {
                continue;
            }
            accepted[i] = true;
            for &(next, len) in &self.adjacent[i] {
                let index = next as usize;
                let at = t + len / speed;
                if at < times[index] {
                    times[index] = at;
                    front.push(Arrival { at, index });
                }
            }
            for &[a, b] in &self.stencils[i] {
                let (a, b) = (a as usize, b as usize);
                if accepted[a] == accepted[b] {
                    continue;
                }
                let (j, index) = if accepted[a] { (a, b) } else { (b, a) };
                if let Some(at) = upwind(
                    self.nodes[i],
                    self.nodes[j],
                    self.nodes[index],
                    t,
                    times[j],
                    speed,
                ) {
                    if at < times[index] {
                        times[index] = at;
                        front.push(Arrival { at, index });
                    }
                }
            }
        }
        times
    }

    pub(super) fn propagate(&self, gates: &[Gate], speed: f32) -> Result<Times, String> {
        let mut first = vec![f32::INFINITY; self.nodes.len()];
        let mut owner = vec![u8::MAX; self.nodes.len()];
        let mut per_gate = Vec::with_capacity(gates.len());
        for (j, gate) in gates.iter().enumerate() {
            let times = self.march(gate, speed);
            for (i, &t) in times.iter().enumerate() {
                if t < first[i] {
                    first[i] = t;
                    owner[i] = j as u8;
                }
            }
            per_gate.push(times);
        }
        if first.iter().any(|t| !t.is_finite()) {
            return Err("有未连通的表面未被浇口覆盖，请分件分析".into());
        }
        Ok(Times {
            first,
            owner,
            per_gate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_marching_resolves_planar_and_oblique_waves_and_skips_outside_rays() {
        let a = [0., 0., 1.];
        let b = [4., 0., 1.];
        let c = [2., 2., 1.];
        assert_eq!(upwind(a, b, c, 0.25, 0.25, 8.), Some(0.5));
        // At speed 1 and time slope .6, the normal component is .8.
        let t = upwind(a, b, c, 0., 2.4, 1.).unwrap();
        assert!((t - 2.8).abs() < 1e-6);
        assert!((upwind(b, a, c, 2.4, 0., 1.).unwrap() - t).abs() < 1e-6);
        assert_eq!(upwind(a, b, [0.1, 2., 1.], 0., 2.4, 1.), None);
        assert_eq!(upwind(a, b, c, 0., 4., 1.), None);
        assert_eq!(upwind(a, b, [0.1, 0.1, 1.], 0., 2., 1.), None);
    }
}
