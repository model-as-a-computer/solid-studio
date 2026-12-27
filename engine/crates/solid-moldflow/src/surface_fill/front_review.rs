//! Locate meetings between fronts from *different gates* on the surface
//! propagation graph. Late regions are where a toolmaker should review
//! venting. Neither a gas solve nor a prediction of weld strength.
use super::*;

pub const LATE_PHASE: f32 = 0.9;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Meeting {
    /// Zero-based refined triangle index and the two gate indices.
    pub triangle: usize,
    pub gates: [u8; 2],
    pub endpoints_mm: [Point; 2],
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LateZone {
    pub last_vertex: usize,
    /// Index into the original, unsubdivided mesh.
    pub face: usize,
    pub point_mm: Point,
    pub arrival_s: f32,
    pub area_mm2: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FrontReview {
    pub graph_speed_mm_s: f32,
    pub meetings: Vec<Meeting>,
    pub late_start_s: f32,
    pub vent_review: Vec<LateZone>,
}

impl FrontReview {
    pub fn length_mm(&self) -> f64 {
        self.meetings
            .iter()
            .map(|line| {
                let [a, b] = line.endpoints_mm;
                distance(a, b) as f64
            })
            .sum()
    }
}

// The sublevel area on one triangle with linearly interpolated arrival.
// The >= branch comes first to include triangles constant at the cutoff.
pub(super) fn covered(mut times: [f32; 3], cutoff: f32) -> f64 {
    times.sort_unstable_by(f32::total_cmp);
    let [a, b, c] = times.map(f64::from);
    let t = cutoff as f64;
    if t >= c {
        1.
    } else if t <= a {
        0.
    } else if t <= b {
        (t - a).powi(2) / ((b - a) * (c - a))
    } else {
        1. - (c - t).powi(2) / ((c - a) * (c - b))
    }
}

impl Surface {
    pub(super) fn front_review(
        &self,
        time: &[f32],
        owner: &[u8],
        gate_times: &[Vec<f32>],
        speed: f32,
        total: f32,
    ) -> FrontReview {
        let late_start_s = total * LATE_PHASE;
        // In a linear triangular field any two late vertices in one face
        // belong to the same connected region. Walk those components first,
        // then contribute the exact clipped area of each intersected face.
        let mut region = vec![usize::MAX; self.nodes.len()];
        let mut vent_review = Vec::new();
        let mut frontier = vec![];
        for v in 0..time.len() {
            if time[v] <= late_start_s || region[v] != usize::MAX {
                continue;
            }
            let id = vent_review.len();
            region[v] = id;
            let mut last = v;
            frontier.push(v);
            while let Some(here) = frontier.pop() {
                if time[here] > time[last] || (time[here] == time[last] && here < last) {
                    last = here;
                }
                for &(next, _) in &self.adjacent[here] {
                    let j = next as usize;
                    if time[j] > late_start_s && region[j] == usize::MAX {
                        region[j] = id;
                        frontier.push(j);
                    }
                }
            }
            vent_review.push(LateZone {
                last_vertex: last,
                point_mm: self.nodes[last],
                face: usize::MAX,
                arrival_s: time[last],
                area_mm2: 0.,
            });
        }
        let mut meetings = Vec::new();
        for (i, tri) in self.triangles.iter().enumerate() {
            let vertices = tri.map(|v| v as usize);
            if let Some(id) = vertices.iter().map(|&v| region[v]).find(|&r| r != usize::MAX) {
                let zone = &mut vent_review[id];
                if zone.face == usize::MAX && vertices.contains(&zone.last_vertex) {
                    zone.face = i / self.subfaces;
                }
                zone.area_mm2 +=
                    (1. - covered(vertices.map(|v| time[v]), late_start_s)) * self.areas[i] as f64;
            }
            let [a, b, c] = vertices;
            if owner[a] == owner[b] && owner[b] == owner[c] {
                continue;
            }
            let mut cuts = [[0.; 3]; 3];
            let mut gates = [[0; 2]; 3];
            let mut n = 0;
            for (u, v) in [(a, b), (b, c), (c, a)] {
                if owner[u] == owner[v] {
                    continue;
                }
                // Intersect the two gates’ time planes. Order the edge so
                // both neighbouring cells produce bit-identical cuts.
                let (u, v) = if u < v { (u, v) } else { (v, u) };
                let p = self.nodes[u];
                let q = self.nodes[v];
                let l = &gate_times[owner[u] as usize];
                let r = &gate_times[owner[v] as usize];
                let left = (r[u] - l[u]).max(0.);
                let right = (l[v] - r[v]).max(0.);
                let f = if left + right > 0. {
                    left / (left + right)
                } else {
                    0.5
                };
                cuts[n] = std::array::from_fn(|j| p[j] + f * (q[j] - p[j]));
                gates[n] = [owner[u].min(owner[v]), owner[u].max(owner[v])];
                n += 1;
            }
            if n == 2 {
                meetings.push(Meeting {
                    triangle: i,
                    gates: gates[0],
                    endpoints_mm: [cuts[0], cuts[1]],
                });
            } else if n == 3 {
                // Three different fronts share this triangle. Interpolate
                // a junction inside the triangle of the three edge cuts.
                let junction = std::array::from_fn(|k| (cuts[0][k] + cuts[1][k] + cuts[2][k]) / 3.);
                for j in 0..3 {
                    meetings.push(Meeting {
                        triangle: i,
                        gates: gates[j],
                        endpoints_mm: [cuts[j], junction],
                    });
                }
            }
        }
        vent_review.sort_by(|a, b| {
            b.area_mm2
                .total_cmp(&a.area_mm2)
                .then(a.last_vertex.cmp(&b.last_vertex))
        });
        FrontReview {
            graph_speed_mm_s: speed,
            meetings,
            late_start_s,
            vent_review,
        }
    }
}
