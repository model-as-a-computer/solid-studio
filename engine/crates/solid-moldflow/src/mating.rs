//! Establish a point on two actual surfaces. The separation of disjoint
//! bounding boxes alone does not prove a mating interface.
use super::{DetectedCylinder, TriMeshMm};
type Point = [f64; 3];
type Match = (f64, Point, Point);

pub(super) fn coaxial_mate(a: &[DetectedCylinder], b: &[DetectedCylinder]) -> Option<Match> {
    for x in a {
        for y in b {
            let k = x.axis_idx;
            if k != y.axis_idx || x.is_internal_bore == y.is_internal_bore {
                continue;
            }
            let lateral = (0..3)
                .filter(|&i| i != k)
                .map(|i| (x.center_mm[i] - y.center_mm[i]).powi(2))
                .sum::<f64>()
                .sqrt();
            let (hole, shaft) = if x.is_internal_bore { (x, y) } else { (y, x) };
            let gap = 0.5 * (hole.diameter_mm - shaft.diameter_mm) - lateral;
            let overlap = (x.axial_span_mm + y.axial_span_mm) * 0.5 - (x.center_mm[k] - y.center_mm[k]).abs();
            if lateral <= 0.05 && gap.abs() <= 1. && overlap > 0.05 {
                return Some((gap, x.center_mm, x.axis_dir));
            }
        }
    }
    None
}

// Sutherland-Hodgman clipping in the face plane. Return a point strictly
// within the overlap. Edge and point contact do not define an end face.
fn common_point(ta: &[Point; 3], tb: &[Point; 3], axis: usize) -> Option<Point> {
    let u = (axis + 1) % 3;
    let v = (axis + 2) % 3;
    let cross = |a: Point, b: Point, c: Point| (b[u] - a[u]) * (c[v] - a[v]) - (b[v] - a[v]) * (c[u] - a[u]);
    let sign = cross(tb[0], tb[1], tb[2]).signum();
    let mut poly = ta.to_vec();
    for i in 0..3 {
        let d = |x: Point| cross(tb[i], tb[(i + 1) % 3], x) * sign;
        let mut next = Vec::with_capacity(6);
        let mut prev = *poly.last()?;
        for &cur in &poly {
            let a = d(prev);
            let b = d(cur);
            if (a >= 0.) != (b >= 0.) {
                next.push(std::array::from_fn(|j| {
                    prev[j] + (cur[j] - prev[j]) * a / (a - b)
                }));
            }
            if b >= 0. {
                next.push(cur);
            }
            prev = cur;
        }
        poly = next;
    }
    if poly.len() < 3 {
        return None;
    }
    let area = (1..poly.len() - 1)
        .map(|i| cross(poly[0], poly[i], poly[i + 1]))
        .sum::<f64>()
        .abs()
        * 0.5;
    if area < 1e-4 {
        return None;
    }
    Some(std::array::from_fn(|k| {
        poly.iter().map(|p| p[k]).sum::<f64>() / poly.len() as f64
    }))
}

pub(super) fn opposing_planes(a: &TriMeshMm, b: &TriMeshMm) -> Option<Match> {
    for k in 0..3 {
        for sign in [-1., 1.] {
            let (aa, bb) = if sign > 0. {
                (a.bbox_max[k], b.bbox_min[k])
            } else {
                (a.bbox_min[k], b.bbox_max[k])
            };
            let gap = sign * (bb - aa);
            if !(-1.0..=1.0).contains(&gap) {
                continue;
            }
            let surface = |t: &[Point; 3], z: f64| t.iter().all(|p| (p[k] - z).abs() <= 1e-5);
            let face = b
                .tris
                .iter()
                .enumerate()
                .filter(|(i, t)| surface(t, bb) && sign * b.normals[*i][k] < -0.99999)
                .collect::<Vec<_>>();
            if face.is_empty() {
                continue;
            }
            for (i, ta) in a.tris.iter().enumerate() {
                if !surface(ta, aa) || sign * a.normals[i][k] < 0.99999 {
                    continue;
                }
                for &(_, tb) in &face {
                    if (0..3).filter(|&d| d != k).any(|d| {
                        let min = |t: &[Point; 3]| t[0][d].min(t[1][d]).min(t[2][d]);
                        let max = |t: &[Point; 3]| t[0][d].max(t[1][d]).max(t[2][d]);
                        min(ta) >= max(tb) || min(tb) >= max(ta)
                    }) {
                        continue;
                    }
                    if let Some(p) = common_point(ta, tb, k) {
                        let mut n = [0.; 3];
                        n[k] = sign;
                        return Some((gap, p, n));
                    }
                }
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
pub struct InterfaceHit {
    pub first: (usize, Point),
    pub second: (usize, Point),
    pub gap_mm: f64,
}

/// Locate real, closely opposed surface patches for the semantic zoom guard.
/// The imported hierarchy chooses which members to compare. A triangle pair
/// must also overlap with positive area in projection, have opposing normals
/// and agree in height at an interior point. Return a witness on *both* meshes.
/// Coalesce facets only when they constrain the same extrusion ends.
pub fn interface_faces(a: &TriMeshMm, b: &TriMeshMm) -> Vec<InterfaceHit> {
    const PAD: f64 = 0.25;
    let tree = crate::bvh_undercut::MeshBvh::build(b);
    let mut found = std::collections::BTreeMap::new();
    let ends = |m: &TriMeshMm, i: usize| {
        let mut mask = 0u8;
        for k in 0..3 {
            for point in m.tris[i] {
                if (point[k] - m.bbox_min[k]).abs() < 0.0005 {
                    mask |= 1 << (k * 2);
                }
                if (point[k] - m.bbox_max[k]).abs() < 0.0005 {
                    mask |= 2 << (k * 2);
                }
            }
        }
        mask
    };
    for (i, ta) in a.tris.iter().enumerate() {
        if a.areas[i] < 0.0001 {
            continue;
        }
        let n = a.normals[i];
        let k = (0..3).max_by(|&x, &y| n[x].abs().total_cmp(&n[y].abs())).unwrap();
        tree.near_triangle(ta, PAD, |j| {
            let m = b.normals[j];
            if b.areas[j] < 0.0001 || (0..3).map(|d| n[d] * m[d]).sum::<f64>() > -0.9999 {
                return;
            }
            let tb = &b.tris[j];
            if (0..3).any(|d| {
                let min = |t: &[Point; 3]| t[0][d].min(t[1][d]).min(t[2][d]);
                let max = |t: &[Point; 3]| t[0][d].max(t[1][d]).max(t[2][d]);
                min(ta) > max(tb) + PAD || min(tb) > max(ta) + PAD
            }) {
                return;
            }
            let Some(p) = common_point(ta, tb, k) else {
                return;
            };
            let point = |base: Point, normal: Point| {
                let mut out = p;
                out[k] = base[k]
                    - (0..3)
                        .filter(|&d| d != k)
                        .map(|d| (p[d] - base[d]) * normal[d])
                        .sum::<f64>()
                        / normal[k];
                out
            };
            let x = point(ta[0], n);
            let y = point(tb[0], m);
            let gap_mm = (y[k] - x[k]) * n[k];
            if !(-0.001..=PAD).contains(&gap_mm) {
                return;
            }
            let key = (k, n[k] > 0., ends(a, i), ends(b, j));
            let hit = InterfaceHit {
                first: (i, x),
                second: (j, y),
                gap_mm,
            };
            let old = found.entry(key).or_insert_with(|| hit.clone());
            if gap_mm.abs() < old.gap_mm.abs() {
                *old = hit;
            }
        });
    }
    found.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zoom_locks_projected_overlaps_and_both_actual_faces() {
        let a = TriMeshMm::from_tris(vec![[[0., 0., 0.], [5., 0., 1.], [0., 5., 0.]]]).unwrap();
        let shifted = |x: f64, gap: f64| {
            TriMeshMm::from_tris(vec![[[x, 0., gap], [x, 5., gap], [x + 5., 0., 1. + gap]]]).unwrap()
        };
        let matched = interface_faces(&a, &shifted(0., 0.1));
        assert_eq!(matched.len(), 1);
        assert!((matched[0].second.1[2] - matched[0].first.1[2] - 0.1).abs() < 1e-6);
        assert!(interface_faces(&a, &shifted(0., 0.6)).is_empty());
        assert!(interface_faces(&a, &shifted(5., 1.)).is_empty());
        assert!(interface_faces(&a, &a).is_empty());
    }
    #[test]
    fn nearby_centroids_or_edges_do_not_prove_contact() {
        let a = [[0., 0., 3.], [5., 0., 3.], [0., 5., 3.]];
        let b = [[3., 3., 3.1], [5., 5., 3.1], [3., 5., 3.1]];
        let edge = [[0., 5., 3.1], [5., 0., 3.1], [5., 5., 3.1]];
        assert!(common_point(&a, &b, 2).is_none());
        assert!(common_point(&a, &edge, 2).is_none());
        let p = common_point(&a, &[[0.2, 0.2, 3.2], [1., 0.2, 3.2], [1., 0.4, 3.2]], 2).unwrap();
        assert!(p[0] > 0.2 && p[0] < 1. && p[1] > 0.2 && p[1] < 0.4);
    }
}
