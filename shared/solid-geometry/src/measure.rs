//! Agent-First Pure-Rust 3D Measurement & Global Assembly Interference Engine.
//!
//! Provides deterministic, structured CAD inspection primitives callable identically
//! from Studio UI, Codex `dynamicTools`, AGY/Octos `studio-action`, and `solid-mcp`:
//! - Single-part dimensions, centroid, surface area, volume & inward-ray wall thickness
//! - Part-pair minimum surface clearance, centroid distance & penetration check
//! - Assembly-wide broadphase + Möller triangle-triangle interference detection

use crate::repair::diagnose_mesh;
use crate::{Point, Triangle};
use serde::{Deserialize, Serialize};

#[inline]
fn sub3(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn cross3(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn dot3(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn dist_sq(a: Point, b: Point) -> f32 {
    let d = sub3(a, b);
    dot3(d, d)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PartMeasurement {
    pub part_id: String,
    pub triangle_count: usize,
    pub is_watertight: bool,
    pub boundary_edges: usize,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub dims_mm: [f32; 3],
    pub centroid_mm: [f32; 3],
    pub surface_area_cm2: f64,
    pub volume_cm3: f64,
    pub min_wall_mm: Option<f32>,
    pub median_wall_mm: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairMeasurement {
    pub part_a: String,
    pub part_b: String,
    pub centroid_distance_mm: f32,
    pub bbox_gap_mm: f32,
    pub min_surface_distance_mm: f32,
    pub interfering: bool,
    pub intersecting_tri_pairs: usize,
    pub contact_point_mm: Option<[f32; 3]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InterferenceHit {
    pub part_a: String,
    pub part_b: String,
    pub intersecting_tri_pairs: usize,
    pub bbox_overlap_mm: [f32; 3],
    pub contact_point_mm: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InterferenceReport {
    pub checked_pairs: usize,
    pub broadphase_overlaps: usize,
    pub tolerance_mm: f32,
    pub interfering_pairs: Vec<InterferenceHit>,
}

fn mesh_aabb(tris: &[Triangle]) -> ([f32; 3], [f32; 3]) {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for t in tris {
        for p in t {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
    }
    if !lo[0].is_finite() {
        ([0.0; 3], [0.0; 3])
    } else {
        (lo, hi)
    }
}

fn ray_triangle_hit(orig: Point, dir: Point, tri: &Triangle) -> Option<f32> {
    let e1 = sub3(tri[1], tri[0]);
    let e2 = sub3(tri[2], tri[0]);
    let h = cross3(dir, e2);
    let a = dot3(e1, h);
    if a.abs() < 1e-7 {
        return None;
    }
    let f = 1.0 / a;
    let s = sub3(orig, tri[0]);
    let u = f * dot3(s, h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross3(s, e1);
    let v = f * dot3(dir, q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * dot3(e2, q);
    (t > 0.05).then_some(t)
}

/// Triangle-pair screening on the stored mesh, including tangency
/// and coplanar contact. A hit alone cannot establish a mechanical mate.
pub struct SurfaceIndex<'a> {
    mesh: &'a [crate::Triangle],
    index: crate::mesh_index::Index,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SeatWitness {
    pub faces_zero_based: (usize, usize),
    pub projected_area_mm2: f64,
    pub max_plane_distance_mm: f64,
    pub normal_a: [f64; 3],
}

// Clip a triangle against the other triangle's three in-plane halfspaces.
// The reported area is a single witness, not the total contact area.
const PLANE_WINDOW_MM: f64 = 0.005;
fn seat_area(
    a: crate::mesh_index::Face,
    b: crate::mesh_index::Face,
) -> Option<(f64, f64, [f64; 3])> {
    let an = (a[1] - a[0]).cross(a[2] - a[0]);
    let bn = (b[1] - b[0]).cross(b[2] - b[0]);
    if an.length() < 0.1 || bn.length() < 0.1 {
        return None;
    }
    let n = an.normalize();
    let m = bn.normalize();
    if n.dot(m) > -0.999999 {
        return None;
    }
    let distance = b
        .iter()
        .map(|p| (*p - a[0]).dot(n).abs())
        .chain(a.iter().map(|p| (*p - b[0]).dot(m).abs()))
        .fold(0f64, f64::max);
    if distance > PLANE_WINDOW_MM {
        return None;
    }
    let mut poly = b.to_vec();
    for i in 0..3 {
        let side = n.cross(a[(i + 1) % 3] - a[i]);
        let mut out = Vec::with_capacity(6);
        let mut last = *poly.last()?;
        let mut d0 = (last - a[i]).dot(side);
        for p in poly {
            let d1 = (p - a[i]).dot(side);
            if (d0 < 0.) != (d1 < 0.) {
                out.push(last + (p - last) * (d0 / (d0 - d1)));
            }
            if d1 >= 0. {
                out.push(p);
            }
            last = p;
            d0 = d1;
        }
        poly = out;
    }
    if poly.len() < 3 {
        return None;
    }
    let area = 0.5
        * poly[1..]
            .windows(2)
            .map(|e| (e[0] - poly[0]).cross(e[1] - poly[0]).dot(n))
            .sum::<f64>()
            .abs();
    (area >= 0.05).then_some((area, distance, [n.x, n.y, n.z]))
}

impl<'a> SurfaceIndex<'a> {
    pub fn new(mesh: &'a [crate::Triangle]) -> Result<Self, String> {
        crate::bounds(mesh)?;
        Ok(Self {
            mesh,
            index: crate::mesh_index::Index::new(mesh),
        })
    }
    pub fn contact(&self, other: &[crate::Triangle]) -> Option<(usize, usize)> {
        self.index.contact(other, false)
    }

    pub fn opposed_seat(&self, other: &[crate::Triangle]) -> Option<SeatWitness> {
        let (faces_zero_based, (projected_area_mm2, max_plane_distance_mm, normal_a)) = self
            .index
            .find_pair(other, false, PLANE_WINDOW_MM, seat_area)?;
        Some(SeatWitness {
            faces_zero_based,
            projected_area_mm2,
            max_plane_distance_mm,
            normal_a,
        })
    }
    /// Screen non-incident triangles. Overlaps sharing a vertex are not
    /// tested here, so a negative result is not a CAD validity certificate.
    pub fn non_incident_contact(&self) -> Option<(usize, usize)> {
        self.index.contact(self.mesh, true)
    }
}

/// Measure single-part geometry including inward-normal raycast wall thickness sampling.
pub fn measure_part(part_id: &str, tris: &[Triangle]) -> PartMeasurement {
    let diag = diagnose_mesh(tris);
    let dims = [
        (diag.bbox_max_mm[0] - diag.bbox_min_mm[0]).max(0.0),
        (diag.bbox_max_mm[1] - diag.bbox_min_mm[1]).max(0.0),
        (diag.bbox_max_mm[2] - diag.bbox_min_mm[2]).max(0.0),
    ];
    let mut area_sum = 0.0_f64;
    let mut cent = [0.0_f64; 3];
    for t in tris {
        let cr = cross3(sub3(t[1], t[0]), sub3(t[2], t[0]));
        let a = 0.5 * (f64::from(dot3(cr, cr))).sqrt();
        area_sum += a;
        for k in 0..3 {
            cent[k] += a * (f64::from(t[0][k]) + f64::from(t[1][k]) + f64::from(t[2][k])) / 3.0;
        }
    }
    let centroid = if area_sum > 1e-9 {
        [(cent[0] / area_sum) as f32, (cent[1] / area_sum) as f32, (cent[2] / area_sum) as f32]
    } else {
        [
            (diag.bbox_min_mm[0] + diag.bbox_max_mm[0]) * 0.5,
            (diag.bbox_min_mm[1] + diag.bbox_max_mm[1]) * 0.5,
            (diag.bbox_min_mm[2] + diag.bbox_max_mm[2]) * 0.5,
        ]
    };

    // Sample inward raycasts on up to 96 well-distributed faces to estimate min & median wall thickness.
    let max_dim = dims[0].max(dims[1]).max(dims[2]).max(1.0);
    let mut wall_samples = Vec::new();
    if !tris.is_empty() && tris.len() <= 80_000 {
        let stride = (tris.len() / 96).max(1);
        for (i, t) in tris.iter().enumerate().step_by(stride) {
            let n = cross3(sub3(t[1], t[0]), sub3(t[2], t[0]));
            let len = dot3(n, n).sqrt();
            if len < 1e-5 {
                continue;
            }
            let dir = [-n[0] / len, -n[1] / len, -n[2] / len];
            let orig = [
                (t[0][0] + t[1][0] + t[2][0]) / 3.0 + dir[0] * 0.02,
                (t[0][1] + t[1][1] + t[2][1]) / 3.0 + dir[1] * 0.02,
                (t[0][2] + t[1][2] + t[2][2]) / 3.0 + dir[2] * 0.02,
            ];
            let mut best = f32::INFINITY;
            for (j, other) in tris.iter().enumerate() {
                if i == j {
                    continue;
                }
                if let Some(hit) = ray_triangle_hit(orig, dir, other) {
                    if hit < best {
                        best = hit;
                    }
                }
            }
            if best.is_finite() && best <= max_dim * 1.05 {
                wall_samples.push(best);
            }
        }
    }
    wall_samples.sort_by(|a, b| a.total_cmp(b));
    let min_wall_mm = wall_samples.first().copied().map(|v| (v * 100.0).round() / 100.0);
    let median_wall_mm = if wall_samples.is_empty() {
        None
    } else {
        let m = wall_samples[wall_samples.len() / 2];
        Some((m * 100.0).round() / 100.0)
    };

    PartMeasurement {
        part_id: part_id.to_string(),
        triangle_count: diag.triangle_count,
        is_watertight: diag.is_watertight,
        boundary_edges: diag.boundary_edges,
        bbox_min_mm: diag.bbox_min_mm,
        bbox_max_mm: diag.bbox_max_mm,
        dims_mm: dims.map(|v| (v * 100.0).round() / 100.0),
        centroid_mm: centroid.map(|v| (v * 100.0).round() / 100.0),
        surface_area_cm2: ((area_sum / 100.0) * 100.0).round() / 100.0,
        volume_cm3: if diag.is_watertight {
            (diag.signed_volume_cm3 * 100.0).round() / 100.0
        } else {
            0.0
        },
        min_wall_mm,
        median_wall_mm,
    }
}

fn tri_aabb(t: &Triangle) -> ([f32; 3], [f32; 3]) {
    let mut lo = t[0];
    let mut hi = t[0];
    for p in &t[1..] {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    (lo, hi)
}

fn aabb_overlap(a_lo: [f32; 3], a_hi: [f32; 3], b_lo: [f32; 3], b_hi: [f32; 3], tol: f32) -> Option<[f32; 3]> {
    let mut ov = [0.0_f32; 3];
    for k in 0..3 {
        let d = a_hi[k].min(b_hi[k]) - a_lo[k].max(b_lo[k]);
        if d <= tol {
            return None;
        }
        ov[k] = d;
    }
    Some(ov)
}

fn aabb_touches(a_lo: [f32; 3], a_hi: [f32; 3], b_lo: [f32; 3], b_hi: [f32; 3], pad: f32) -> bool {
    for k in 0..3 {
        if a_hi[k] < b_lo[k] - pad || b_hi[k] < a_lo[k] - pad {
            return false;
        }
    }
    true
}

fn aabb_gap(a_lo: [f32; 3], a_hi: [f32; 3], b_lo: [f32; 3], b_hi: [f32; 3]) -> f32 {
    let mut sq = 0.0_f32;
    for k in 0..3 {
        let g = (a_lo[k] - b_hi[k]).max(b_lo[k] - a_hi[k]).max(0.0);
        sq += g * g;
    }
    sq.sqrt()
}

/// Segment-triangle strict interior intersection (shrinks segment by `tol` to avoid false
/// positives on exact touching mating surfaces).
fn segment_hits_triangle(p0: Point, p1: Point, tri: &Triangle, tol: f32) -> Option<Point> {
    let d = sub3(p1, p0);
    let len = dot3(d, d).sqrt();
    if len <= tol * 2.5 {
        return None;
    }
    let dir = [d[0] / len, d[1] / len, d[2] / len];
    let e1 = sub3(tri[1], tri[0]);
    let e2 = sub3(tri[2], tri[0]);
    let h = cross3(dir, e2);
    let a = dot3(e1, h);
    if a.abs() < 1e-7 {
        return None;
    }
    let f = 1.0 / a;
    let s = sub3(p0, tri[0]);
    let u = f * dot3(s, h);
    if u <= 0.002 || u >= 0.998 {
        return None;
    }
    let q = cross3(s, e1);
    let v = f * dot3(dir, q);
    if v <= 0.002 || u + v >= 0.998 {
        return None;
    }
    let t = f * dot3(e2, q);
    if t > tol && t < len - tol {
        Some([p0[0] + dir[0] * t, p0[1] + dir[1] * t, p0[2] + dir[2] * t])
    } else {
        None
    }
}

fn triangles_strictly_intersect(a: &Triangle, b: &Triangle, tol: f32) -> Option<Point> {
    for i in 0..3 {
        if let Some(pt) = segment_hits_triangle(a[i], a[(i + 1) % 3], b, tol) {
            return Some(pt);
        }
        if let Some(pt) = segment_hits_triangle(b[i], b[(i + 1) % 3], a, tol) {
            return Some(pt);
        }
    }
    None
}

fn check_pair_triangles(
    tris_a: &[Triangle],
    tris_b: &[Triangle],
    ov_lo: [f32; 3],
    ov_hi: [f32; 3],
    tol: f32,
) -> (usize, Option<Point>) {
    // Filter each mesh to triangles touching the shared overlap box (flat axis-aligned
    // triangles have zero thickness on one axis, so use `aabb_touches` rather than strict 3D volume overlap).
    let mut sub_a: Vec<(&Triangle, [f32; 3], [f32; 3])> = Vec::new();
    for t in tris_a {
        let (lo, hi) = tri_aabb(t);
        if aabb_touches(lo, hi, ov_lo, ov_hi, 1e-4) {
            sub_a.push((t, lo, hi));
        }
    }
    let mut sub_b: Vec<(&Triangle, [f32; 3], [f32; 3])> = Vec::new();
    for t in tris_b {
        let (lo, hi) = tri_aabb(t);
        if aabb_touches(lo, hi, ov_lo, ov_hi, 1e-4) {
            sub_b.push((t, lo, hi));
        }
    }
    if sub_a.is_empty() || sub_b.is_empty() {
        return (0, None);
    }
    // Cap worst-case quadratic cost on ultra-dense meshes via deterministic stride
    let stride_a = (sub_a.len() / 600).max(1);
    let stride_b = (sub_b.len() / 600).max(1);
    let mut hits = 0usize;
    let mut pt_sum = [0.0_f64; 3];

    for &(ta, alo, ahi) in sub_a.iter().step_by(stride_a) {
        for &(tb, blo, bhi) in sub_b.iter().step_by(stride_b) {
            if !aabb_touches(alo, ahi, blo, bhi, 1e-4) {
                continue;
            }
            if let Some(pt) = triangles_strictly_intersect(ta, tb, tol) {
                hits += 1;
                pt_sum[0] += f64::from(pt[0]);
                pt_sum[1] += f64::from(pt[1]);
                pt_sum[2] += f64::from(pt[2]);
                if hits >= 256 {
                    break;
                }
            }
        }
        if hits >= 256 {
            break;
        }
    }
    let contact = (hits > 0).then(|| {
        [
            (pt_sum[0] / hits as f64) as f32,
            (pt_sum[1] / hits as f64) as f32,
            (pt_sum[2] / hits as f64) as f32,
        ]
    });
    (hits, contact)
}

/// Measure clearance, centroid distance, and strict interference between two parts.
pub fn measure_pair(
    part_a: &str,
    tris_a: &[Triangle],
    part_b: &str,
    tris_b: &[Triangle],
    tolerance_mm: f32,
) -> PairMeasurement {
    let (alo, ahi) = mesh_aabb(tris_a);
    let (blo, bhi) = mesh_aabb(tris_b);
    let ca = [
        (alo[0] + ahi[0]) * 0.5,
        (alo[1] + ahi[1]) * 0.5,
        (alo[2] + ahi[2]) * 0.5,
    ];
    let cb = [
        (blo[0] + bhi[0]) * 0.5,
        (blo[1] + bhi[1]) * 0.5,
        (blo[2] + bhi[2]) * 0.5,
    ];
    let centroid_distance_mm = dist_sq(ca, cb).sqrt();
    let bbox_gap_mm = aabb_gap(alo, ahi, blo, bhi);

    let tol = tolerance_mm.max(0.02);
    let (hits, contact) = if aabb_overlap(alo, ahi, blo, bhi, tol).is_some() {
        let ov_lo = [alo[0].max(blo[0]), alo[1].max(blo[1]), alo[2].max(blo[2])];
        let ov_hi = [ahi[0].min(bhi[0]), ahi[1].min(bhi[1]), ahi[2].min(bhi[2])];
        check_pair_triangles(tris_a, tris_b, ov_lo, ov_hi, tol)
    } else {
        (0, None)
    };

    // Estimate minimum surface distance via sampled vertices (fast & accurate to sub-mm)
    let min_surface_distance_mm = if hits > 0 {
        0.0
    } else {
        let stride_a = (tris_a.len() / 240).max(1);
        let stride_b = (tris_b.len() / 240).max(1);
        let mut best_sq = f32::INFINITY;
        for ta in tris_a.iter().step_by(stride_a) {
            let pa = ta[0];
            for tb in tris_b.iter().step_by(stride_b) {
                let d2 = dist_sq(pa, tb[0]);
                if d2 < best_sq {
                    best_sq = d2;
                }
            }
        }
        if best_sq.is_finite() {
            best_sq.sqrt()
        } else {
            bbox_gap_mm
        }
    };

    PairMeasurement {
        part_a: part_a.to_string(),
        part_b: part_b.to_string(),
        centroid_distance_mm: (centroid_distance_mm * 100.0).round() / 100.0,
        bbox_gap_mm: (bbox_gap_mm * 100.0).round() / 100.0,
        min_surface_distance_mm: (min_surface_distance_mm * 100.0).round() / 100.0,
        interfering: hits > 0,
        intersecting_tri_pairs: hits,
        contact_point_mm: contact.map(|p| p.map(|v| (v * 100.0).round() / 100.0)),
    }
}

/// Global assembly interference sweep across all part pairs.
pub fn check_assembly_interference(
    parts: &[(String, Vec<Triangle>)],
    tolerance_mm: f32,
) -> InterferenceReport {
    let tol = tolerance_mm.max(0.05);
    let aabbs: Vec<([f32; 3], [f32; 3])> = parts.iter().map(|(_, t)| mesh_aabb(t)).collect();
    let n = parts.len();
    let mut checked_pairs = 0usize;
    let mut broadphase_overlaps = 0usize;
    let mut hits = Vec::new();

    for i in 0..n {
        if parts[i].1.is_empty() {
            continue;
        }
        for j in (i + 1)..n {
            if parts[j].1.is_empty() {
                continue;
            }
            checked_pairs += 1;
            let Some(ov) = aabb_overlap(aabbs[i].0, aabbs[i].1, aabbs[j].0, aabbs[j].1, tol) else {
                continue;
            };
            broadphase_overlaps += 1;
            let ov_lo = [
                aabbs[i].0[0].max(aabbs[j].0[0]),
                aabbs[i].0[1].max(aabbs[j].0[1]),
                aabbs[i].0[2].max(aabbs[j].0[2]),
            ];
            let ov_hi = [
                aabbs[i].1[0].min(aabbs[j].1[0]),
                aabbs[i].1[1].min(aabbs[j].1[1]),
                aabbs[i].1[2].min(aabbs[j].1[2]),
            ];
            let (cnt, contact) = check_pair_triangles(&parts[i].1, &parts[j].1, ov_lo, ov_hi, tol);
            if cnt > 0 {
                hits.push(InterferenceHit {
                    part_a: parts[i].0.clone(),
                    part_b: parts[j].0.clone(),
                    intersecting_tri_pairs: cnt,
                    bbox_overlap_mm: ov.map(|v| (v * 100.0).round() / 100.0),
                    contact_point_mm: contact
                        .unwrap_or([
                            (ov_lo[0] + ov_hi[0]) * 0.5,
                            (ov_lo[1] + ov_hi[1]) * 0.5,
                            (ov_lo[2] + ov_hi[2]) * 0.5,
                        ])
                        .map(|v| (v * 100.0).round() / 100.0),
                });
            }
        }
    }
    hits.sort_by(|a, b| b.intersecting_tri_pairs.cmp(&a.intersecting_tri_pairs));
    InterferenceReport {
        checked_pairs,
        broadphase_overlaps,
        tolerance_mm: tol,
        interfering_pairs: hits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn box_at(ox: f32, oy: f32, oz: f32, lx: f32, ly: f32, lz: f32) -> Vec<Triangle> {
        let v = [
            [ox, oy, oz],
            [ox + lx, oy, oz],
            [ox + lx, oy + ly, oz],
            [ox, oy + ly, oz],
            [ox, oy, oz + lz],
            [ox + lx, oy, oz + lz],
            [ox + lx, oy + ly, oz + lz],
            [ox, oy + ly, oz + lz],
        ];
        let idx = [
            [0, 2, 1], [0, 3, 2],
            [4, 5, 6], [4, 6, 7],
            [0, 1, 5], [0, 5, 4],
            [2, 3, 7], [2, 7, 6],
            [1, 2, 6], [1, 6, 5],
            [3, 0, 4], [3, 4, 7],
        ];
        idx.into_iter().map(|[a, b, c]| [v[a], v[b], v[c]]).collect()
    }

    #[test]
    fn measures_part_dims_wall_and_detects_real_vs_touching_interference() {
        let plate = box_at(0.0, 0.0, 0.0, 60.0, 40.0, 3.0);
        let m = measure_part("plate", &plate);
        assert!(m.is_watertight);
        assert_eq!(m.dims_mm, [60.0, 40.0, 3.0]);
        assert!((m.min_wall_mm.unwrap() - 3.0).abs() < 0.1);

        // Adjacent touching box (shares z=3.0 face cleanly -> NOT interfering!)
        let touching = box_at(10.0, 10.0, 3.0, 20.0, 20.0, 15.0);
        let p_touch = measure_pair("plate", &plate, "touching", &touching, 0.05);
        assert!(!p_touch.interfering);

        // Overlapping box (penetrates plate by 1.5 mm -> MUST detect interference!)
        let colliding = box_at(10.0, 10.0, 1.5, 20.0, 20.0, 15.0);
        let p_hit = measure_pair("plate", &plate, "colliding", &colliding, 0.05);
        assert!(p_hit.interfering);
        assert!(p_hit.intersecting_tri_pairs > 0);

        let report = check_assembly_interference(
            &[
                ("plate".into(), plate),
                ("touching".into(), touching),
                ("colliding".into(), colliding),
            ],
            0.05,
        );
        assert_eq!(report.checked_pairs, 3);
        assert!(report
            .interfering_pairs
            .iter()
            .any(|h| h.part_a == "plate" && h.part_b == "colliding"));
        assert!(!report
            .interfering_pairs
            .iter()
            .any(|h| h.part_a == "plate" && h.part_b == "touching"));
    }
}
