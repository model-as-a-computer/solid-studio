//! Restricted, measurable snap case. Require a prismatic tab, thick root,
//! rectangular beam, trapezoidal hook and a matching rectangular striker.
//! A filename, material choice or bounding box alone is insufficient.
use super::{geometry::Body, TriMeshMm};
use crate::mechanics::{Programs, Spec};
use solid_domain::{AssemblyGraph, SnapFitForceResult, SnapPose};
#[path = "snap_contact.rs"]
mod contact;

const EPS: f64 = 1e-5;

#[derive(Debug, Clone)]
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

/// A corner has three independent incident planes. Vertices added inside
/// a cap or on a straight edge by tessellation do not alter the profile.
fn corners(mesh: &TriMeshMm) -> Vec<[f64; 3]> {
    fn cross([a, b, c]: [f64; 3], [d, e, f]: [f64; 3]) -> [f64; 3] {
        [b * f - c * e, c * d - a * f, a * e - b * d]
    }
    let mut planes = std::collections::HashMap::new();
    let mut out = Vec::new();
    for (tri, &n) in mesh.tris.iter().zip(&mesh.normals) {
        for &p in tri {
            let key = p.map(|v| if v == 0. { 0 } else { v.to_bits() });
            let (first, edge, done) = planes.entry(key).or_insert((n, [0f64; 3], false));
            if *done {
                continue;
            }
            let length = edge.iter().map(|v| v * v).sum::<f64>().sqrt();
            if length < 1e-5 {
                *edge = cross(*first, n);
            } else if (0..3).map(|i| edge[i] * n[i]).sum::<f64>().abs() > length * 1e-5 {
                out.push(p);
                *done = true;
                // A rectangular beam with a trapezoidal head has at most
                // ten outer corners on each of its two caps.
                if out.len() > 20 {
                    return Vec::new();
                }
            }
        }
    }
    out
}

fn on_edge(p: [f64; 3], a: [f64; 2], b: [f64; 2]) -> bool {
    let (x, y) = (b[0] - a[0], b[1] - a[1]);
    let (u, v) = (p[0] - a[0], p[1] - a[1]);
    let length = x.hypot(y);
    let along = u * x + v * y;
    (x * v - y * u).abs() <= EPS * length
        && along >= -EPS * length
        && along <= (length + EPS) * length
}

fn profile(
    m: &TriMeshMm,
    corners: &[[f64; 3]],
    x: usize,
    y: usize,
    sx: f64,
    sy: f64,
) -> Option<Tab> {
    let z = 3 - x - y;
    let view = |p: [f64; 3]| [sx * p[x], sy * p[y], p[z]];
    let points = corners.iter().map(|p| view(*p)).collect::<Vec<_>>();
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
    for &q in &contour {
        for z in [lo, hi] {
            if !points.iter().any(|p| {
                (p[0] - q[0]).abs() < EPS && (p[1] - q[1]).abs() < EPS && (p[2] - z).abs() < EPS
            }) {
                return None;
            }
        }
    }
    for (tri, &area) in m.tris.iter().zip(&m.areas) {
        let local = tri.map(view);
        let face = if local.iter().all(|p| (p[2] - lo).abs() < EPS) {
            edges
        } else if local.iter().all(|p| (p[2] - hi).abs() < EPS) {
            edges + 1
        } else {
            if local.iter().any(|p| p[2] < lo - EPS || p[2] > hi + EPS) {
                return None;
            }
            (0..edges).find(|&j| {
                local
                    .iter()
                    .all(|&p| on_edge(p, contour[j], contour[(j + 1) % edges]))
            })?
        };
        faces[face] += area;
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
        gap: 0.,
        lip: [a - root, b - root, c - root, d - root],
        tip: tip - root,
        seat: [0.; 2],
        seat_height: 0.,
        seat_width: 0.,
        seat_offset: 0.,
    })
}

impl Tab {
    fn mate(&self, shoe: &TriMeshMm) -> Option<Self> {
        let x = self.stroke.iter().position(|s| *s != 0.)?;
        let y = self.flex.iter().position(|s| *s != 0.)?;
        let z = 3 - x - y;
        let span = |k: usize, d: f64| {
            let a = (shoe.bbox_min[k] - self.origin[k]) * d;
            let b = (shoe.bbox_max[k] - self.origin[k]) * d;
            [a.min(b), a.max(b)]
        };
        let [start, end] = span(x, self.stroke[x]);
        let [bottom, top] = span(y, -self.flex[y]);
        let [lo, hi] = span(z, 1.);
        let gap = bottom - self.thickness * 0.5;
        if start < 0.
            || end >= self.lip[0]
            || self.lip[0] - end > 2. * self.thickness
            || gap < 0.
            || gap >= self.height - 0.03
            || lo > -self.width * 0.5 + EPS
            || hi < self.width * 0.5 - EPS
        {
            return None;
        }
        Some(Self {
            seat: [start, end],
            gap,
            seat_height: top - bottom,
            seat_width: hi - lo,
            seat_offset: (lo + hi) * 0.5,
            ..self.clone()
        })
    }

    /// Only independent strokes are supported. An intersecting envelope
    /// calls for a coupled analysis, even if no static collision was found.
    fn interferes(&self, tab: &TriMeshMm, shoe: &TriMeshMm, other: &TriMeshMm) -> bool {
        let overlaps = |part: &TriMeshMm, travel: [f64; 3]| {
            (0..3).all(|i| {
                part.bbox_max[i] + travel[i].max(0.) >= other.bbox_min[i] - EPS
                    && part.bbox_min[i] + travel[i].min(0.) <= other.bbox_max[i] + EPS
            })
        };
        overlaps(tab, self.flex.map(|d| d * (self.height - self.gap)))
            || overlaps(
                shoe,
                self.stroke.map(|d| d * (self.tip + 0.2 - self.seat[0])),
            )
    }
}

fn recognize(m: &TriMeshMm) -> Option<Tab> {
    let vertices = corners(m);
    if vertices.is_empty() {
        return None;
    }
    for x in 0..3 {
        for y in 0..3 {
            if x == y {
                continue;
            }
            for sx in [1., -1.] {
                for sy in [1., -1.] {
                    if let Some(tab) = profile(m, &vertices, x, y, sx, sy) {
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
    let mut results = Vec::new();
    let mut issues = Vec::new();
    if asm.parts.len() != meshes.len() || bodies.len() != meshes.len() {
        return (results, vec!["卡扣校核缺少成员几何".into()]);
    }
    let mut pairs = Vec::new();
    let mut uses = vec![0; meshes.len()];
    for (i, m) in meshes.iter().enumerate() {
        let p = &asm.parts[i];
        if bodies[i].box_shape() || !p.metrics.is_watertight {
            continue;
        }
        let Some(tab) = recognize(m) else {
            continue;
        };
        for (j, b) in bodies.iter().enumerate() {
            if i == j || !b.box_shape() || !asm.parts[j].metrics.is_watertight {
                continue;
            }
            if let Some(fit) = tab.mate(&meshes[j]) {
                pairs.push((i, j, fit));
                uses[i] += 1;
                uses[j] += 1;
            }
        }
        if uses[i] == 0 {
            issues.push(format!("{} · 已识别悬臂，缺少匹配的矩形挡块", p.part_id));
        }
    }
    for (i, j, tab) in pairs {
        let p = &asm.parts[i];
        if uses[i] != 1 || uses[j] != 1 {
            issues.push(format!("{} · 共用悬臂或挡块，需要耦合接触校核", p.part_id));
            continue;
        }
        if let Some((k, _)) = meshes
            .iter()
            .enumerate()
            .find(|(k, other)| *k != i && *k != j && tab.interferes(&meshes[i], &meshes[j], other))
        {
            issues.push(format!(
                "{} · 行程包络与 {} 重叠，压入力待校核",
                p.part_id, asm.parts[k].part_id
            ));
            continue;
        }
        let defaults = Spec::default();
        let spec = programs
            .and_then(|s| s.get(&p.part_id))
            .unwrap_or(&defaults);
        let test = spec
            .materials
            .effective(p.assigned_process, spec.boundary.fdm_orientation_deg)
            .and_then(|material| tab.solve(&p.part_id, &asm.parts[j].part_id, &material));
        match test {
            Ok(result) => results.push(result),
            Err(e) => issues.push(format!("{} · {e}", p.part_id)),
        }
    }
    (results, issues)
}
