//! Candidate flat-ended pins approach from the core. Require the entire
//! contact disk to clear the surrounding boundary and the pin cylinder to
//! clear each coolant passage on that side of the part.
use super::*;
use solid_domain::CoolingChannelLoop;

type Point = [f64; 3];

#[derive(Clone, Copy)]
pub(super) struct Seat {
    pub point: Point,
    pub face: usize,
    pub wall: f64,
    pub clearance: f64,
}

fn projected(mut p: Point, axis: usize) -> Point {
    p[axis] = 0.;
    p
}

fn segment_gap(p: Point, a: Point, b: Point) -> f64 {
    let ab = sub3(b, a);
    let t = (dot3(sub3(p, a), ab) / dot3(ab, ab).max(1e-20)).clamp(0., 1.);
    norm3(sub3(p, add3(a, scale3(ab, t))))
}

fn footprint_gap(p: Point, t: [Point; 3], axis: usize) -> f64 {
    let p = projected(p, axis);
    let q = t.map(|v| projected(v, axis));
    let a = cross3(sub3(q[1], q[0]), sub3(q[2], q[0]))[axis];
    if a.abs() > 1e-14 && (0..3).all(|i| cross3(sub3(q[(i + 1) % 3], q[i]), sub3(p, q[i]))[axis] * a >= 0.) {
        return 0.;
    }
    (0..3)
        .map(|i| segment_gap(p, q[i], q[(i + 1) % 3]))
        .fold(f64::INFINITY, f64::min)
}

fn clearance(
    mesh: &TriMeshMm,
    bvh: &MeshBvh<'_>,
    p: Point,
    axis: usize,
    channels: &[CoolingChannelLoop],
) -> f64 {
    // The largest standard pin considered has an 8 mm radius. Conservative
    // projection rejects a sloping wall that overhangs the pin footprint.
    let mut r = 8.5f64;
    let flat = projected(p, axis);
    for loop_ in channels {
        let pipe_radius = loop_.diameter_mm as f64 * 0.5;
        for pair in loop_.points.windows(2) {
            let a = pair[0].pos_mm.map(f64::from);
            let b = pair[1].pos_mm.map(f64::from);
            if a[axis].min(b[axis]) - pipe_radius <= p[axis] {
                r = r.min(segment_gap(flat, projected(a, axis), projected(b, axis)) - pipe_radius);
            }
        }
    }
    let mut lo = p;
    lo[axis] = mesh.bbox_min[axis];
    bvh.near_triangle(&[lo, p, p], r.max(0.), |i| {
        let tri = mesh.tris[i];
        if tri.iter().all(|v| v[axis] > p[axis] + 1e-6)
            || (mesh.normals[i][axis] < -0.999999 && tri.iter().all(|v| (v[axis] - p[axis]).abs() <= 1e-6))
        {
            return;
        }
        r = r.min(footprint_gap(p, tri, axis));
    });
    r
}

pub(super) fn seats(
    mesh: &TriMeshMm,
    bvh: &MeshBvh<'_>,
    axis: usize,
    diameter: f64,
    target: usize,
    channels: &[CoolingChannelLoop],
    center: Point,
) -> Vec<Seat> {
    let [a, b] = [(axis + 1) % 3, (axis + 2) % 3];
    let span = mesh.span_mm();
    let mut dir = [0.; 3];
    dir[axis] = 1.;
    let travel = span[axis] + 2.;
    let radius = 0.5 * diameter;
    let margin = 0.2; // mm, nominal radial allowance for edges and neighbouring bores
    let mut candidates = Vec::new();
    let mut probe = |mut p: Point| {
        p[axis] = mesh.bbox_min[axis] - 1.;
        let Some((t, face)) = bvh.ray_closest_hit(p, dir, 0., travel, usize::MAX) else {
            return;
        };
        if mesh.normals[face][axis] > -0.999999 {
            return;
        }
        p[axis] += t;
        let r = clearance(mesh, bvh, p, axis, channels);
        if r < radius + margin {
            return;
        }
        // Measure the minimum observed supporting thickness at the centre
        // and around the disk, independently of face triangulation.
        let mut wall = f64::INFINITY;
        for j in 0..=8 {
            let mut sample = p;
            if j > 0 {
                let angle = (j as f64) * std::f64::consts::TAU / 8.;
                sample[a] += radius * angle.cos();
                sample[b] += radius * angle.sin();
            }
            let Some((depth, _)) = bvh.ray_closest_hit(sample, dir, 1e-5, travel, usize::MAX) else {
                return;
            };
            wall = wall.min(depth);
        }
        candidates.push(Seat {
            point: p,
            face,
            wall,
            clearance: r,
        });
    };
    // Also sample the middle of the actual spaces between channels. A
    // uniformly spaced grid can miss a narrow but usable full-diameter seat.
    let samples = |axis: usize| {
        let n = ((span[axis] / radius).ceil() as usize).clamp(4, 28);
        let (lo, hi) = (mesh.bbox_min[axis], mesh.bbox_max[axis]);
        let mut points = (0..n)
            .map(|i| lo + (i as f64 + 0.5) * span[axis] / n as f64)
            .collect::<Vec<_>>();
        let mut edges = vec![lo, hi];
        for ch in channels {
            for p in &ch.points {
                for dir in [-0.5, 0.5] {
                    edges.push((p.pos_mm[axis] as f64 + dir * ch.diameter_mm as f64).clamp(lo, hi))
                }
            }
        }
        edges.sort_by(f64::total_cmp);
        edges.dedup();
        for pair in edges.windows(2) {
            if pair[1] - pair[0] >= diameter + 2. * margin {
                points.push(0.5 * (pair[0] + pair[1]))
            }
        }
        points
    };
    let ys = samples(b);
    for x in samples(a) {
        for &y in &ys {
            let mut p = mesh.bbox_min;
            p[a] = x;
            p[b] = y;
            probe(p);
        }
    }
    probe(center);
    for i in (0..mesh.tris.len()).step_by((mesh.tris.len() / 300).max(1)) {
        if mesh.normals[i][axis] < -0.999999 {
            probe(mesh.centroids[i]);
        }
    }
    let mut chosen: Vec<Seat> = Vec::new();
    let distance = |p, q| norm3(projected(sub3(p, q), axis));
    while chosen.len() < target {
        let score = |s: &Seat| {
            chosen
                .iter()
                .map(|x| distance(s.point, x.point))
                .reduce(f64::min)
                .unwrap_or_else(|| distance(s.point, center))
        };
        let Some(best) = candidates.iter().max_by(|u, v| score(u).total_cmp(&score(v))) else {
            break;
        };
        if !chosen.is_empty() && score(best) < diameter + 2. * margin {
            break;
        }
        chosen.push(*best);
    }
    for i in 0..chosen.len() {
        for j in 0..chosen.len() {
            if i != j {
                chosen[i].clearance = chosen[i]
                    .clearance
                    .min(distance(chosen[i].point, chosen[j].point) * 0.5)
            }
        }
    }
    chosen
}

/// Balance the predicted contact force and its two in-plane moments with
/// compressive reactions. If no such distribution exists, the equal-share
/// fallback can display stress estimates but cannot pass the study.
pub(super) fn reactions(
    seats: &[Seat],
    axis: usize,
    center: Point,
    span: f64,
    force: f64,
) -> (Vec<f64>, bool) {
    let n = seats.len();
    let fallback = || (vec![force / (n.max(1) as f64); n], false);
    if n < 3 {
        return fallback();
    }
    let coords: Vec<_> = seats
        .iter()
        .map(|s| {
            let r = scale3(sub3(s.point, center), 1. / span);
            [1., r[(axis + 1) % 3], r[(axis + 2) % 3]]
        })
        .collect();
    let mut active = vec![true; n];
    for _ in 0..n {
        let mut gram = [[0.; 3]; 3];
        for (v, &used) in coords.iter().zip(&active) {
            if !used {
                continue;
            }
            for i in 0..3 {
                for j in 0..3 {
                    gram[i][j] += v[i] * v[j];
                }
            }
        }
        let Some(x) = crate::warpage_fea::solve_3x3(gram, [1., 0., 0.]) else {
            return fallback();
        };
        let weights: Vec<_> = coords
            .iter()
            .zip(&active)
            .map(|(&v, &used)| if used { dot3(v, x) } else { 0. })
            .collect();
        if let Some((j, _)) = weights
            .iter()
            .enumerate()
            .filter(|(_, w)| **w < -1e-9)
            .min_by(|a, b| a.1.total_cmp(b.1))
        {
            active[j] = false;
            continue;
        }
        let forces: Vec<_> = weights.iter().map(|w| w.max(0.) * force).collect();
        let ok = (0..3).all(|j| {
            let sum = forces.iter().zip(&coords).map(|(f, v)| f * v[j]).sum::<f64>();
            (sum - if j == 0 { force } else { 0. }).abs() < 1e-7 * force.max(1.)
        });
        return (forces, ok);
    }
    fallback()
}
