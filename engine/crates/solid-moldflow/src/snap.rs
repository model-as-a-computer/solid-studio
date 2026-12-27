//! Restricted, measurable snap case. Require a prismatic tab, thick root,
//! rectangular beam, trapezoidal hook and a matching rectangular striker.
//! A filename, material choice or bounding box alone is insufficient.
use super::{geometry::Body, TriMeshMm};
use crate::mechanics::{Programs, Spec};
use solid_domain::{AssemblyGraph, SnapFitForceResult, SnapPose};
#[path = "snap_contact.rs"]
mod contact;

const EPS: f64 = 1e-5;

#[derive(Debug)]
struct Tab {
    origin: [f64; 3],
    stroke: [f64; 3],
    flex: [f64; 3],
    width: f64,
    thickness: f64,
    length: f64,
    height: f64,
    gap: f64,
    lip: [f64; 4],
    tip: f64,
    seat: [f64; 2],
    seat_height: f64,
    seat_width: f64,
    seat_offset: f64,
}
fn coord(values: &mut Vec<f64>) {
    values.sort_by(f64::total_cmp);
    values.dedup_by(|a, b| (*a - *b).abs() < EPS);
}

fn profile(m: &TriMeshMm, shoe: &TriMeshMm, x: usize, y: usize, sx: f64, sy: f64) -> Option<Tab> {
    let z = 3 - x - y;
    let view = |p: [f64; 3]| [sx * p[x], sy * p[y], p[z]];
    let points = m.tris.iter().flatten().map(|p| view(*p)).collect::<Vec<_>>();
    let levels = |k: usize| {
        let mut out = points.iter().map(|p| p[k]).collect::<Vec<_>>();
        coord(&mut out);
        out
    };
    let xs = levels(0);
    if !(6..=7).contains(&xs.len()) {
        return None;
    }
    let [foot, floor, top, peak] = <[f64; 4]>::try_from(levels(1)).ok()?;
    let [lo, hi] = <[f64; 2]>::try_from(levels(2)).ok()?;
    let (base, root, tip) = (xs[0], xs[1], *xs.last()?);
    let [a, b, c, d] = [xs[2], xs[3], xs[4], xs[5]];
    let t = top - floor;
    let h = peak - top;
    let span = (b + c) * 0.5 - root;
    let w = hi - lo;
    if t < 0.25
        || w < t
        || t * 5. > span
        || floor - foot < t * 0.4
        || root - base < t * 0.3
        || h > t * 1.6
        || peak - top < 0.1
        || span > 500.
        || (b - a).min(d - c) < 0.25 * h
    {
        return None;
    }
    let mut contour = vec![
        [base, foot],
        [root, foot],
        [root, floor],
        [tip, floor],
        [tip, top],
    ];
    if tip > d + EPS {
        contour.push([d, top]);
    }
    contour.extend([[c, peak], [b, peak], [a, top], [base, top]]);
    // Verify the complete perimeter, both caps and each side rectangle.
    // This rejects hollows and unrelated grids with the same extrema.
    let edges = contour.len();
    let mut faces = vec![0.; edges + 2];
    let mut corners = vec![0u8; edges];
    for (tri, &area) in m.tris.iter().zip(&m.areas) {
        let mut ids = [0; 3];
        let mut mask = 0;
        for (i, p) in tri.iter().enumerate() {
            let [u, v, r] = view(*p);
            let j = contour
                .iter()
                .position(|q| (u - q[0]).abs() < EPS && (v - q[1]).abs() < EPS)?;
            let end = if (r - lo).abs() < EPS { 1 } else { 2 };
            corners[j] |= end;
            ids[i] = j;
            mask |= end;
        }
        let face = if mask == 3 {
            (0..edges).find(|&j| ids.iter().all(|&i| i == j || i == (j + 1) % edges))?
        } else {
            edges + (mask - 1) as usize
        };
        faces[face] += area;
    }
    if corners.iter().any(|&c| c != 3) {
        return None;
    }
    let mut area = 0.;
    let matches = |a: f64, b: f64| (a - b).abs() <= EPS * b.abs().max(1.);
    for (i, &[u, v]) in contour.iter().enumerate() {
        let [r, s] = contour[(i + 1) % edges];
        area += 0.5 * (u * s - v * r);
        if !matches(faces[i], (u - r).hypot(v - s) * w) {
            return None;
        }
    }
    if !matches(faces[edges], area)
        || !matches(faces[edges + 1], area)
        || !matches(m.signed_volume_mm3(), area * w)
    {
        return None;
    }
    let p = view(shoe.bbox_min);
    let q = view(shoe.bbox_max);
    let start = p[0].min(q[0]);
    let end = p[0].max(q[0]);
    let gap = p[1].min(q[1]) - top;
    if start < root
        || end >= a
        || a - end > 2. * t
        || gap < 0.
        || gap >= h - 0.03
        || p[2] > lo + EPS
        || q[2] < hi - EPS
    {
        return None;
    }
    let mut origin = [0.; 3];
    let mut stroke = [0.; 3];
    let mut flex = [0.; 3];
    origin[x] = root * sx;
    origin[y] = (top + floor) * 0.5 * sy;
    origin[z] = (hi + lo) * 0.5;
    stroke[x] = sx;
    flex[y] = -sy;
    Some(Tab {
        origin,
        stroke,
        flex,
        width: w,
        thickness: t,
        length: span,
        height: h,
        gap,
        lip: [a - root, b - root, c - root, d - root],
        tip: tip - root,
        seat: [start - root, end - root],
        seat_height: (q[1] - p[1]).abs(),
        seat_width: q[2] - p[2],
        seat_offset: (p[2] + q[2] - hi - lo) * 0.5,
    })
}

fn recognize(m: &TriMeshMm, seat: &TriMeshMm) -> Option<Tab> {
    if !(32..=36).contains(&m.tris.len()) {
        return None;
    }
    for x in 0..3 {
        for y in 0..3 {
            if x == y {
                continue;
            }
            for sx in [1., -1.] {
                for sy in [1., -1.] {
                    if let Some(tab) = profile(m, seat, x, y, sx, sy) {
                        return Some(tab);
                    }
                }
            }
        }
    }
    None
}

pub(super) fn measure(
    asm: &AssemblyGraph,
    meshes: &[TriMeshMm],
    bodies: &[Body],
    programs: Option<&Programs>,
) -> (Vec<SnapFitForceResult>, Vec<String>) {
    // More bodies would require their own supports and contact constraints.
    if meshes.len() != 2 {
        return Default::default();
    }
    for (i, j) in [(0, 1), (1, 0)] {
        if !bodies[j].box_shape() || !asm.parts[i].metrics.is_watertight {
            continue;
        }
        let Some(tab) = recognize(&meshes[i], &meshes[j]) else {
            continue;
        };
        let p = &asm.parts[i];
        let defaults = Spec::default();
        let spec = programs.and_then(|s| s.get(&p.part_id)).unwrap_or(&defaults);
        let test = spec
            .materials
            .effective(p.assigned_process, spec.boundary.fdm_orientation_deg)
            .and_then(|material| tab.solve(&p.part_id, &asm.parts[j].part_id, &material));
        return match test {
            Ok(result) => (vec![result], vec![]),
            Err(e) => (vec![], vec![format!("{} · {e}", p.part_id)]),
        };
    }
    Default::default()
}
